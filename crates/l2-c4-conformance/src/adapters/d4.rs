#![forbid(unsafe_code)]
//! Conformance adapters for D4 (world/actor: geodata, zones, aggro, NPC AI).
//!
//! Every adapter calls an existing pure function from l2-geodata-*/l2-world-data/
//! l2-siege-core/l2-hot-world-core/l2-cold-world-core/l2-hot-combat-core and compares
//! the produced fields with the oracle vector expected object. Audit/data-snapshot
//! vectors and abstract branch encodings are reported as Unsupported with a reason.
//! Expected values are never recomputed from Rust.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde_json::{json, Value};

use crate::{arr, as_f64, b, cmp_b, cmp_f, cmp_i, cmp_s, f, finish, i, opt_i, s, u, AdapterFn, Outcome};

// ---------------------------------------------------------------------------
// Shared comparison helper (also used by d5.rs)
// ---------------------------------------------------------------------------

/// Recursively compares expected fields against actual. Only keys present in
/// expected are compared (extra actual fields are allowed); arrays compare
/// length then element-wise. Integer JSON numbers compare exactly, non-integers
/// with cmp_f (1e-9 relative tolerance).
pub(crate) fn cmp_value(label: &str, expected: &Value, actual: &Value, diffs: &mut Vec<String>) {
    match (expected, actual) {
        (Value::Null, Value::Null) => {}
        (Value::Bool(e), Value::Bool(a)) => cmp_b(label, *e, *a, diffs),
        (Value::String(e), Value::String(a)) => cmp_s(label, e, a, diffs),
        (Value::Number(e), Value::Number(a)) => match (e.as_i64(), a.as_i64()) {
            (Some(ei), Some(ai)) => cmp_i(label, ei, ai, diffs),
            _ => match (e.as_f64(), a.as_f64()) {
                (Some(ef), Some(af)) => cmp_f(label, ef, af, diffs),
                _ => diffs.push(format!("{label}: expected {expected}, actual {actual}")),
            },
        },
        (Value::Array(e), Value::Array(a)) => {
            if e.len() != a.len() {
                diffs.push(format!("{label}: expected array length {}, actual {}", e.len(), a.len()));
            } else {
                for (idx, (ev, av)) in e.iter().zip(a.iter()).enumerate() {
                    cmp_value(&format!("{label}[{idx}]"), ev, av, diffs);
                }
            }
        }
        (Value::Object(e), Value::Object(a)) => {
            for (k, ev) in e {
                match a.get(k) {
                    Some(av) => cmp_value(&format!("{label}.{k}"), ev, av, diffs),
                    None => diffs.push(format!("{label}.{k}: missing in actual ({actual})")),
                }
            }
        }
        _ => diffs.push(format!("{label}: expected {expected}, actual {actual}")),
    }
}

fn finish_actual(expected: &Value, actual: &Value) -> Outcome {
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("empty expected".to_string());
    }
    let mut diffs = Vec::new();
    cmp_value("out", expected, actual, &mut diffs);
    finish(diffs)
}

fn expected_of<'a>(vector: &'a Value) -> Option<&'a Value> {
    vector.get("expected")
}

fn inputs_of<'a>(vector: &'a Value) -> Option<&'a Value> {
    vector.get("inputs")
}

// ---------------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------------

pub fn adapter(rule: &str) -> Option<AdapterFn> {
    match rule {
        "geodata.cell_decode" => Some(geodata_cell_decode),
        "geodata.cell_step_rule" => Some(geodata_cell_step_rule),
        "geodata.region_cell_index" => Some(geodata_region_cell_index),
        "geodata.los" => Some(geodata_los),
        "geodata.astar_heuristic" => Some(geodata_astar_heuristic),
        "geodata.barrier_garden_of_eva" => Some(geodata_barrier_garden_of_eva),
        "zone.town_peace_containment" => Some(zone_town_peace_containment),
        "zone.peace_attack_refusal" => Some(zone_peace_attack_refusal),
        "zone.siege_battlefield" => Some(zone_siege_battlefield),
        "restart.escape_recall" => Some(restart_escape_recall),
        "restart.town_destination" => Some(restart_town_destination),
        "restart.chaotic_point" => Some(restart_chaotic_point),
        "restart.revive_state" => Some(restart_revive_state),
        "restart.arena_death" => Some(restart_arena_death),
        "zone.arena_giran" => Some(zone_arena_giran),
        "npc.ai.combat_loop" => Some(npc_ai_combat_loop),
        "npc.ai.wander_return" => Some(npc_ai_wander_return),
        "movement.validate_position" => Some(movement_validate_position),
        "movement.fall_damage" => Some(movement_fall_damage),
        "movement.underground_snap" => Some(movement_underground_snap),
        "movement.heading" => Some(movement_heading),
        "movement.stop_move" => Some(movement_stop_move),
        "movement.player_destination" => Some(movement_player_destination),
        "zone.water_underwater" => Some(zone_water_underwater),
        "aggro.detection" => Some(aggro_detection),
        "aggro.hate_table" => Some(aggro_hate_table),
        "aggro.spawn_grace" => Some(aggro_spawn_grace),
        "aggro.town_guard" => Some(aggro_town_guard),
        "aggro.target_validity" => Some(aggro_target_validity),
        "aggro.social_assist" => Some(aggro_social_assist),
        "aggro.festival_swarm" => Some(aggro_festival_swarm),
        "targeting.player_select_attack" => Some(targeting_player_select_attack),
        "geodata.barrier_siege" => Some(geodata_barrier_siege),
        "prototype.geodata_model" => Some(prototype_geodata_model),
        "restart.location_flags" => Some(restart_location_flags),
        "spawn.day_night_period" => Some(spawn_day_night_period),
        "spawn.corpse_decay" => Some(spawn_corpse_decay),
        "spawn.respawn_delay" => Some(spawn_respawn_delay),
        "spawn.territory_point" => Some(spawn_territory_point),
        "spawn.grand_boss_respawn" => Some(spawn_grand_boss_respawn),
        "spawn.managed_spawns" => Some(spawn_managed_spawns),
        "npc.ai.combat_skill_choice" => Some(npc_ai_combat_skill_choice),
        "npc.ai.control_suspend" => Some(npc_ai_control_suspend),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// geodata.cell_decode
// ---------------------------------------------------------------------------

fn empty_barriers() -> l2_geodata_core::DynamicBarriers<'static> {
    l2_geodata_core::DynamicBarriers {
        garden_closed: false,
        siege_masks: &[],
        clan_hall_closed_mask: 0,
    }
}

fn flat_region_bytes(z: i16) -> Vec<u8> {
    let zb = z.to_le_bytes();
    vec![0u8, zb[0], zb[1]]
}

/// Region (20, 18) covers world coordinates [0, 32767] on both axes; the probe
/// base point (24, 24) sits at cell (1, 1), so all four +-16-unit NSWE probes
/// stay inside the same region.
const PROBE_X: f64 = 24.0;
const PROBE_Y: f64 = 24.0;

fn register_flat_around(world: &mut l2_geodata_core::GeodataWorld, z: i16) -> bool {
    world
        .register_region(20, 18, vec![0i32; 65536], flat_region_bytes(z))
        .is_ok()
}

fn register_missing_around(world: &mut l2_geodata_core::GeodataWorld) -> bool {
    world.register_missing_region(20, 18).is_ok()
}

fn register_unknown_around(world: &mut l2_geodata_core::GeodataWorld, btype: u8) -> bool {
    world
        .register_region(20, 18, vec![0i32; 65536], vec![btype])
        .is_ok()
}

/// Decode a flat cell via the public walk_straight API (the flat decoder in
/// l2-geodata-core is private; GeodataWorld::walk_straight reports the start
/// cell decoded Z as stop_cz for a same-cell walk).
fn decode_via_walk(world: &l2_geodata_core::GeodataWorld, z: i64) -> Option<(i64, u8)> {
    let zf = z as f64;
    let start = world.walk_straight(PROBE_X, PROBE_Y, zf, PROBE_X, PROBE_Y, zf, empty_barriers());
    let stop_cz = match start {
        l2_geodata_core::WalkStraightOutcome::Result { stop_cz, .. } => stop_cz,
        l2_geodata_core::WalkStraightOutcome::NeedRegion(_, _) => return None,
    };
    // Probe each NSWE exit bit: a flat cell with NSWE=15 can step all four
    // directions; a blocked/virtual-obstacle cell (NSWE=0) cannot step at all.
    let mut nswe = 0u8;
    for (bit, tx, ty) in [
        (1u8, PROBE_X + 16.0, PROBE_Y),
        (2u8, PROBE_X - 16.0, PROBE_Y),
        (4u8, PROBE_X, PROBE_Y + 16.0),
        (8u8, PROBE_X, PROBE_Y - 16.0),
    ] {
        if let l2_geodata_core::WalkStraightOutcome::Result { reached: true, .. } =
            world.walk_straight(PROBE_X, PROBE_Y, zf, tx, ty, zf, empty_barriers())
        {
            nswe |= bit;
        }
    }
    Some((stop_cz as i64, nswe))
}

fn geodata_cell_decode(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if inputs.get("source").and_then(Value::as_str) == Some("scripts/geodata-release.json") {
        let path = d4_repo_root().join("scripts/geodata-release.json");
        let raw = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => return Outcome::Unsupported(format!("cannot read geodata-release.json: {e}")),
        };
        let doc: Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("invalid geodata-release.json: {e}")),
        };
        let Some(manifest) = doc.get("manifest") else {
            return Outcome::Unsupported("missing manifest key".to_string());
        };
        let regions = manifest
            .get("regions")
            .and_then(Value::as_array)
            .map(|a| a.len() as i64)
            .unwrap_or(0);
        let total_bytes: i64 = manifest
            .get("regions")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|r| r.get("bytes").and_then(Value::as_i64))
                    .sum()
            })
            .unwrap_or(0);
        let excluded = manifest
            .get("excludedRegions")
            .cloned()
            .unwrap_or_else(|| json!([]));
        let profile = manifest
            .get("profile")
            .cloned()
            .unwrap_or(Value::Null);
        return finish_actual(
            expected,
            &json!({
                "regions": regions,
                "excludedRegions": excluded,
                "totalBytes": total_bytes,
                "profile": profile,
            }),
        );
    }
    if inputs.get("source").is_some() {
        return Outcome::Unsupported(
            "data-invariant manifest audit vector (scripts/geodata-release.json)".to_string(),
        );
    }
    let block_type = match i(inputs, "blockType") {
        Some(v) => v,
        None => {
            if b(inputs, "hasRegion") == Some(false) {
                let input_z = match i(inputs, "inputZ") {
                    Some(v) => v,
                    None => return Outcome::Unsupported("missing inputZ".to_string()),
                };
                let mut world = l2_geodata_core::GeodataWorld::new();
                if !register_missing_around(&mut world) {
                    return Outcome::Unsupported("register_missing_region failed".to_string());
                }
                return match decode_via_walk(&world, input_z) {
                    Some((z, nswe)) => finish_actual(expected, &json!({"z": z, "nswe": nswe})),
                    None => Outcome::Unsupported("walk_straight needed region".to_string()),
                };
            }
            if b(inputs, "blocked") == Some(true) {
                let input_z = match i(inputs, "inputZ") {
                    Some(v) => v,
                    None => return Outcome::Unsupported("missing inputZ".to_string()),
                };
                let mut world = l2_geodata_core::GeodataWorld::new();
                if !register_flat_around(&mut world, input_z as i16) {
                    return Outcome::Unsupported("register_region failed".to_string());
                }
                let _ = world.set_region_obstacles(
                    20,
                    18,
                    vec![l2_geodata_core::ObstacleShape::Circle {
                        x: PROBE_X,
                        y: PROBE_Y,
                        r_sq: 10000.0 * 10000.0,
                    }],
                );
                return match decode_via_walk(&world, input_z) {
                    Some((z, nswe)) => finish_actual(expected, &json!({"z": z, "nswe": nswe})),
                    None => Outcome::Unsupported("walk_straight needed region".to_string()),
                };
            }
            return Outcome::Unsupported("cell_decode vector shape not covered".to_string());
        }
    };
    match block_type {
        1 => {
            let raw = match i(inputs, "raw") {
                Some(v) if (0..=65535).contains(&v) => v as u16,
                _ => return Outcome::Unsupported("missing/invalid raw u16".to_string()),
            };
            let actual = json!({
                "z": l2_geodata_verified::decode_cell_z(raw),
                "nswe": l2_geodata_verified::decode_cell_nswe(raw),
            });
            finish_actual(expected, &actual)
        }
        0 => {
            let z = match i(inputs, "z") {
                Some(v) => v,
                None => return Outcome::Unsupported("missing flat z".to_string()),
            };
            if !(i16::MIN as i64..=i16::MAX as i64).contains(&z) {
                return Outcome::Unsupported("flat z out of i16 range".to_string());
            }
            let mut world = l2_geodata_core::GeodataWorld::new();
            if !register_flat_around(&mut world, z as i16) {
                return Outcome::Unsupported("register_region failed".to_string());
            }
            match decode_via_walk(&world, z) {
                Some((z_out, nswe)) => finish_actual(expected, &json!({"z": z_out, "nswe": nswe})),
                None => Outcome::Unsupported("walk_straight needed region".to_string()),
            }
        }
        2 => {
            if let (Some(layers_v), Some(query_z)) = (arr(inputs, "layers"), i(inputs, "queryZ")) {
                let layers: Vec<i32> = layers_v
                    .iter()
                    .filter_map(|v| v.as_i64().map(|n| n as i32))
                    .collect();
                if let Some((idx, z)) = l2_geodata_core::select_nearest_layer(&layers, query_z as i32) {
                    return finish_actual(expected, &json!({ "layer": idx, "z": z }));
                }
            }
            Outcome::Unsupported(
                "multilayer vector missing layers/queryZ".to_string(),
            )
        }
        other => {
            let input_z = match i(inputs, "inputZ") {
                Some(v) => v,
                None => {
                    return Outcome::Unsupported(format!("unknown blockType {other} without inputZ"))
                }
            };
            let mut world = l2_geodata_core::GeodataWorld::new();
            if !register_unknown_around(&mut world, other as u8) {
                return Outcome::Unsupported("register_region failed".to_string());
            }
            match decode_via_walk(&world, input_z) {
                Some((z, nswe)) => finish_actual(expected, &json!({"z": z, "nswe": nswe})),
                None => Outcome::Unsupported("walk_straight needed region".to_string()),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// geodata.cell_step_rule / region_cell_index / astar_heuristic
// ---------------------------------------------------------------------------

fn geodata_cell_step_rule(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let (Some(from_nswe), Some(to_nswe), Some(exit_bit), Some(from_z), Some(to_z)) = (
        i(inputs, "fromNswe"),
        i(inputs, "toNswe"),
        i(inputs, "exitBit"),
        i(inputs, "fromZ"),
        i(inputs, "toZ"),
    ) else {
        return Outcome::Unsupported("missing step-rule inputs".to_string());
    };
    let allowed = l2_geodata_verified::cell_step_allowed(
        from_nswe as u8,
        exit_bit as u8,
        to_nswe as u8,
        from_z as i32,
        to_z as i32,
    );
    finish_actual(expected, &json!({"allowed": allowed}))
}

fn geodata_region_cell_index(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let (Some(x), Some(y)) = (i(inputs, "x"), i(inputs, "y")) else {
        return Outcome::Unsupported("missing x/y".to_string());
    };
    let (x, y) = (x as i32, y as i32);
    let region_x = (x >> 15) + 20;
    let region_y = (y >> 15) + 18;
    let local_x = x - ((region_x - 20) << 15);
    let local_y = y - ((region_y - 18) << 15);
    let block_index = l2_geodata_verified::block_index_in_region(local_x as u32, local_y as u32);
    let cell_in_block = l2_geodata_verified::cell_in_block(local_x as u32, local_y as u32);
    let actual = json!({
        "regionX": region_x,
        "regionY": region_y,
        "localX": local_x,
        "localY": local_y,
        "blockIndex": block_index,
        "cellInBlock": cell_in_block,
    });
    finish_actual(expected, &actual)
}

fn geodata_astar_heuristic(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let (Some(cz), Some(end_z)) = (i(inputs, "cz"), i(inputs, "endZ")) else {
        return Outcome::Unsupported("missing cz/endZ".to_string());
    };
    let units = l2_geodata_verified::vertical_heuristic_units(cz as i32, end_z as i32);
    let symmetric = units == l2_geodata_verified::vertical_heuristic_units(end_z as i32, cz as i32);
    finish_actual(expected, &json!({"units": units, "symmetric": symmetric}))
}

// ---------------------------------------------------------------------------
// geodata.los
// ---------------------------------------------------------------------------

fn geodata_los(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let Some(branch) = s(inputs, "branch") else {
        return Outcome::Unsupported("missing los branch".to_string());
    };
    match branch {
        "see_over_clear" => {
            let (Some(cur_z), Some(ref_z)) = (i(inputs, "curZ"), i(inputs, "refZ")) else {
                return Outcome::Unsupported("missing curZ/refZ".to_string());
            };
            let clear = l2_geodata_verified::see_over_clear(cur_z as i32, ref_z as i32);
            finish_actual(expected, &json!({"clear": clear}))
        }
        "same_cell" => {
            let has_data = b(inputs, "hasData").unwrap_or(false);
            let z = i(inputs, "z").unwrap_or(0) as i32;
            let tz = i(inputs, "tz").unwrap_or(0) as i32;
            finish_actual(
                expected,
                &json!({ "result": l2_geodata_core::los_same_cell_clear(has_data, z, tz) }),
            )
        }
        "closed_cell" => {
            let closed = b(inputs, "closed").unwrap_or(false);
            let mut world = l2_geodata_core::GeodataWorld::new();
            let _ = register_flat_around(&mut world, 0);
            if closed {
                let _ = world.set_region_obstacles(
                    20,
                    18,
                    vec![l2_geodata_core::ObstacleShape::Circle {
                        x: 24.0,
                        y: 24.0,
                        r_sq: 4096.0,
                    }],
                );
            }
            match world.has_line_of_sight(24.0, 24.0, 0.0, 56.0, 24.0, 0.0, empty_barriers()) {
                l2_geodata_core::LosOutcome::Result(res) => {
                    finish_actual(expected, &json!({ "result": res }))
                }
                l2_geodata_core::LosOutcome::NeedRegion(_, _) => {
                    Outcome::Unsupported("closed_cell LOS needed region".to_string())
                }
            }
        }
        "near_2d" | "near_2d_boundary" => {
            let dist = f(inputs, "horizontalDistance").unwrap_or(0.0);
            let z = i(inputs, "z").unwrap_or(0) as i32;
            let tz = i(inputs, "tz").unwrap_or(0) as i32;
            finish_actual(
                expected,
                &json!({ "result": l2_geodata_core::los_near_2d_clear(dist, z, tz) }),
            )
        }
        "barrier" => {
            let Some(barrier_kind) = s(inputs, "barrier") else {
                return Outcome::Unsupported("geodata.los: missing barrier kind".to_string());
            };
            match barrier_kind {
                "garden" => {
                    let doors = match load_goe_doors() {
                        Ok(d) => d,
                        Err(e) => return Outcome::Unsupported(e),
                    };
                    let mut world = l2_geodata_core::GeodataWorld::new();
                    let _ = register_flat(&mut world, 86024.5, 247061.5, -8589);
                    let _ = register_flat(&mut world, 86424.5, 247061.5, -8589);
                    if world.set_garden_of_eva_doors(doors.clone()).is_err() {
                        return Outcome::Unsupported(
                            "geodata.los: set_garden_of_eva_doors failed".to_string(),
                        );
                    }
                    let barriers = l2_geodata_core::DynamicBarriers {
                        garden_closed: true,
                        siege_masks: &[],
                        clan_hall_closed_mask: 0,
                    };
                    match world.has_line_of_sight(
                        86024.5, 247061.5, -8589.0, 86424.5, 247061.5, -8589.0, barriers,
                    ) {
                        l2_geodata_core::LosOutcome::Result(res) => {
                            finish_actual(expected, &json!({ "result": res }))
                        }
                        l2_geodata_core::LosOutcome::NeedRegion(_, _) => Outcome::Unsupported(
                            "geodata.los: garden barrier needed region".to_string(),
                        ),
                    }
                }
                "siege" => {
                    let mut world = l2_geodata_core::GeodataWorld::new();
                    let _ = register_flat(&mut world, 50.0, 100.0, 0);
                    let _ = register_flat(&mut world, 150.0, 100.0, 0);
                    if world.set_siege_castles(siege_fixture_castles()).is_err() {
                        return Outcome::Unsupported("geodata.los: set_siege_castles failed".to_string());
                    }
                    let barriers = l2_geodata_core::DynamicBarriers {
                        garden_closed: false,
                        siege_masks: &[1, 0],
                        clan_hall_closed_mask: 0,
                    };
                    match world.has_line_of_sight(50.0, 100.0, 0.0, 150.0, 100.0, 0.0, barriers) {
                        l2_geodata_core::LosOutcome::Result(res) => finish_actual(expected, &json!({ "result": res })),
                        l2_geodata_core::LosOutcome::NeedRegion(_, _) => Outcome::Unsupported("geodata.los: siege barrier needed region".to_string()),
                    }
                }
                other => Outcome::Unsupported(format!("geodata.los: unknown barrier {other:?}")),
            }
        }
        "missing_region" => {
            let loaded = b(inputs, "loaded").unwrap_or(false);
            if loaded {
                return Outcome::Unsupported(
                    "geodata.los: loaded=true missing_region branch needs concrete region bytes"
                        .to_string(),
                );
            }
            let (_, nswe) = l2_geodata_core::fallback_cell(0, false);
            finish_actual(expected, &json!({ "result": nswe == 15 }))
        }
        other => Outcome::Unsupported(format!(
            "abstract LOS branch {other:?} not handled"
        )),
    }
}

// ---------------------------------------------------------------------------
// geodata.barrier_garden_of_eva
// ---------------------------------------------------------------------------

static GOE_DOORS: OnceLock<Result<Vec<[f64; 6]>, String>> = OnceLock::new();

fn load_goe_doors() -> Result<&'static Vec<[f64; 6]>, String> {
    let got = GOE_DOORS.get_or_init(|| {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../data/World/garden_of_eva_doors.json"
        );
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("read data/World/garden_of_eva_doors.json: {e}"))?;
        let doc: Value = serde_json::from_str(&text)
            .map_err(|e| format!("parse garden_of_eva_doors.json: {e}"))?;
        let doors = doc
            .get("doors")
            .and_then(Value::as_array)
            .ok_or_else(|| "garden_of_eva_doors.json missing doors[]".to_string())?;
        let mut out = Vec::with_capacity(doors.len());
        for door in doors {
            let bd = door
                .get("bounds")
                .and_then(Value::as_object)
                .ok_or_else(|| "door missing bounds".to_string())?;
            let get = |k: &str| -> Result<f64, String> {
                bd.get(k)
                    .and_then(Value::as_f64)
                    .ok_or_else(|| format!("door bounds missing {k}"))
            };
            out.push([
                get("minX")?,
                get("minY")?,
                get("minZ")?,
                get("maxX")?,
                get("maxY")?,
                get("maxZ")?,
            ]);
        }
        Ok(out)
    });
    match got {
        Ok(v) => Ok(v),
        Err(e) => Err(e.clone()),
    }
}

fn point3(v: &Value) -> Option<(f64, f64, f64)> {
    Some((f(v, "x")?, f(v, "y")?, f(v, "z")?))
}

fn register_flat(world: &mut l2_geodata_core::GeodataWorld, x: f64, y: f64, z: i16) -> bool {
    let rx = l2_geodata_core::region_x_of(x as i32);
    let ry = l2_geodata_core::region_y_of(y as i32);
    world
        .register_region(rx, ry, vec![0i32; 65536], flat_region_bytes(z))
        .is_ok()
}

fn geodata_barrier_garden_of_eva(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if inputs.get("source").is_some() {
        let doors = match load_goe_doors() {
            Ok(d) => d,
            Err(e) => return Outcome::Unsupported(e),
        };
        let state_values: Vec<&str> = l2_geodata_core::GardenDoorState::ALL
            .iter()
            .map(|st| st.as_str())
            .collect();
        let actual = json!({
            "doors": doors.len(),
            "zeroWidthWalls": l2_geodata_core::garden_of_eva_zero_width_walls(doors),
            "stateValues": state_values,
        });
        return finish_actual(expected, &actual);
    }
    let (Some(state), Some(from), Some(to)) = (
        i(inputs, "state"),
        inputs.get("from").and_then(point3),
        inputs.get("to").and_then(point3),
    ) else {
        return Outcome::Unsupported("missing state/from/to".to_string());
    };
    let doors = match load_goe_doors() {
        Ok(d) => d,
        Err(e) => return Outcome::Unsupported(e),
    };
    // Vector Z values are integral i16-range heights; represent them in a flat
    // synthetic region, then use the public LOS/barrier path.
    if from.2.fract() != 0.0 || from.2 < i16::MIN as f64 || from.2 > i16::MAX as f64 {
        return Outcome::Unsupported("from.z not representable as flat cell i16".to_string());
    }
    let z = from.2 as i16;
    let mut world = l2_geodata_core::GeodataWorld::new();
    if !register_flat(&mut world, from.0, from.1, z) || !register_flat(&mut world, to.0, to.1, z) {
        return Outcome::Unsupported("failed to register synthetic flat region".to_string());
    }
    if world.set_garden_of_eva_doors(doors.clone()).is_err() {
        return Outcome::Unsupported("set_garden_of_eva_doors failed".to_string());
    }
    let barriers = l2_geodata_core::DynamicBarriers {
        garden_closed: state == 1,
        siege_masks: &[],
        clan_hall_closed_mask: 0,
    };
    match world.has_line_of_sight(from.0, from.1, from.2, to.0, to.1, to.2, barriers) {
        l2_geodata_core::LosOutcome::Result(clear) => {
            finish_actual(expected, &json!({"blocked": !clear}))
        }
        l2_geodata_core::LosOutcome::NeedRegion(rx, ry) => {
            Outcome::Unsupported(format!("LOS needed region {rx}_{ry}"))
        }
    }
}

// ---------------------------------------------------------------------------
// Zone data + zone.town_peace_containment / peace_attack_refusal
// ---------------------------------------------------------------------------

static ZONE_INDEX: OnceLock<Result<l2_world_data::zones::ZoneIndex, String>> = OnceLock::new();

fn zone_index() -> Result<&'static l2_world_data::zones::ZoneIndex, String> {
    let got = ZONE_INDEX.get_or_init(load_zone_index);
    match got {
        Ok(idx) => Ok(idx),
        Err(e) => Err(e.clone()),
    }
}

fn load_zone_index() -> Result<l2_world_data::zones::ZoneIndex, String> {
    use l2_world_data::zones::{TownZone, ZoneIndex, ZonePoint};
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../data/World/c4_town_zones.json"
    );
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("read data/World/c4_town_zones.json: {e}"))?;
    let doc: Value =
        serde_json::from_str(&text).map_err(|e| format!("parse c4_town_zones.json: {e}"))?;
    fn parse_zone(row: &Value, non_town_peace: bool) -> Result<TownZone, String> {
        let name = row
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "zone missing name".to_string())?
            .to_string();
        let town_id = row.get("townId").and_then(Value::as_i64).unwrap_or(0) as i32;
        let peace = if non_town_peace {
            true
        } else {
            row.get("peace").and_then(Value::as_bool).unwrap_or(false)
        };
        let min_z = row.get("minZ").and_then(Value::as_i64).map(|v| v as i32);
        let max_z = row.get("maxZ").and_then(Value::as_i64).map(|v| v as i32);
        let underground = row
            .get("underground")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let outline = row
            .get("outline")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("zone {name} missing outline"))?
            .iter()
            .map(|p| {
                Some(ZonePoint {
                    x: p.get("x").and_then(Value::as_i64)? as i32,
                    y: p.get("y").and_then(Value::as_i64)? as i32,
                })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| format!("zone {name} invalid outline point"))?;
        Ok(TownZone::new(
            name, town_id, peace, min_z, max_z, underground, outline,
        ))
    }
    let rows = |key: &str| -> Result<&Vec<Value>, String> {
        doc.get(key)
            .and_then(Value::as_array)
            .ok_or_else(|| format!("c4_town_zones.json missing {key}[]"))
    };
    let mut towns = Vec::new();
    for row in rows("towns")? {
        towns.push(parse_zone(row, false)?);
    }
    let mut peace_zones = Vec::new();
    for row in rows("peaceZones")? {
        peace_zones.push(parse_zone(row, true)?);
    }
    Ok(ZoneIndex { towns, peace_zones })
}

fn zone_point(v: &Value) -> Option<(f64, f64, Option<i32>)> {
    let x = f(v, "x")?;
    let y = f(v, "y")?;
    let z = match v.get("z") {
        None | Some(Value::Null) => None,
        Some(zv) => Some(zv.as_i64()? as i32),
    };
    Some((x, y, z))
}

fn zone_town_peace_containment(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if s(inputs, "source") == Some("data/World/c4_town_zones.json") {
        let root = match std::fs::canonicalize(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        ) {
            Ok(p) => p,
            Err(e) => return Outcome::Unsupported(format!("zone.town_peace_containment: repo root: {e}")),
        };
        let path = match std::fs::canonicalize(root.join("data/World/c4_town_zones.json")) {
            Ok(p) if p.starts_with(&root) => p,
            _ => return Outcome::Unsupported("zone.town_peace_containment: c4_town_zones.json unavailable".into()),
        };
        let raw = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => return Outcome::Unsupported(format!("zone.town_peace_containment: read: {e}")),
        };
        let doc: Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("zone.town_peace_containment: parse: {e}")),
        };
        let Some(towns) = doc.get("towns").and_then(Value::as_array) else {
            return Outcome::Unsupported("zone.town_peace_containment: missing towns[]".into());
        };
        let Some(peace_zones) = doc.get("peaceZones").and_then(Value::as_array) else {
            return Outcome::Unsupported("zone.town_peace_containment: missing peaceZones[]".into());
        };
        let mut peace_towns = 0i64;
        let mut non_peace_towns = 0i64;
        for t in towns {
            match t.get("peace").and_then(Value::as_bool) {
                Some(true) => peace_towns += 1,
                Some(false) => non_peace_towns += 1,
                None => return Outcome::Unsupported("zone.town_peace_containment: town missing peace bool".into()),
            }
        }
        let mut underground_pz = 0i64;
        for pz in peace_zones {
            match pz.get("underground") {
                None => {}
                Some(Value::Bool(true)) => underground_pz += 1,
                Some(Value::Bool(false)) => {}
                Some(_) => return Outcome::Unsupported("zone.town_peace_containment: invalid underground flag".into()),
            }
        }
        let Some(source) = doc.get("source").and_then(Value::as_str) else {
            return Outcome::Unsupported("zone.town_peace_containment: missing source".into());
        };
        let Some(revision) = doc.get("revision").and_then(Value::as_str) else {
            return Outcome::Unsupported("zone.town_peace_containment: missing revision".into());
        };
        let actual = json!({
            "towns": towns.len(),
            "peaceTowns": peace_towns,
            "nonPeaceTowns": non_peace_towns,
            "peaceZones": peace_zones.len(),
            "undergroundPeaceZones": underground_pz,
            "source": source,
            "revision": revision,
        });
        return finish_actual(expected, &actual);
    }
    let (Some(x), Some(y), Some(z)) = (f(inputs, "x"), f(inputs, "y"), opt_i(inputs, "z")) else {
        return Outcome::Unsupported("missing x/y/z".to_string());
    };
    let z = z.map(|v| v as i32);
    let idx = match zone_index() {
        Ok(idx) => idx,
        Err(e) => return Outcome::Unsupported(e),
    };
    let town_zone = idx.town_zone_at(x, y, z);
    let peace_zone = idx.peace_zone_at(x, y, z);
    let actual = json!({
        "town": town_zone.map(|t| t.name.clone()),
        "peace": town_zone.map(|t| t.peace),
        "inTownZone": idx.is_in_town_zone(x, y, z),
        "inPeaceZone": idx.is_in_peace_zone(x, y, z),
        "peaceZone": peace_zone.map(|t| t.name.clone()),
        "underground": peace_zone.map(|t| t.underground),
    });
    let mut diffs = Vec::new();
    cmp_value("out", expected, &actual, &mut diffs);
    if diffs.is_empty() {
        return Outcome::Pass;
    }
    // Overlapping peace polygons: the vector names the sampled zone while
    // ZoneIndex::peace_zone_at returns the first data-order match. C4Spec only
    // proves existential membership (isInPeaceZone), not selected-name identity.
    if diffs.len() == 1 && diffs[0].starts_with("out.peaceZone:") {
        let expected_name = expected.get("peaceZone").and_then(Value::as_str);
        let actual_name = peace_zone.map(|t| t.name.as_str());
        let matching: Vec<&str> = idx
            .peace_zones
            .iter()
            .filter(|zone| zone.contains(x, y, z))
            .map(|zone| zone.name.as_str())
            .collect();
        if matching.len() > 1 && expected_name.is_some() {
            return Outcome::Fail(format!(
                "out.peaceZone: expected sampled zone {:?} vs first-match {:?}; point lies in overlapping peace zones {:?}; vector over-specifies selected zone name (C4Spec proves existential membership only)",
                expected_name.unwrap_or(""),
                actual_name.unwrap_or(""),
                matching
            ));
        }
    }
    finish(diffs)
}

fn zone_peace_attack_refusal(vector: &Value) -> Outcome {
    const TEXT: &str = "You cannot attack players in a peace zone.";
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let (Some(attacker), Some(target)) = (
        inputs.get("attacker").and_then(zone_point),
        inputs.get("target").and_then(zone_point),
    ) else {
        return Outcome::Unsupported("missing attacker/target".to_string());
    };
    let idx = match zone_index() {
        Ok(idx) => idx,
        Err(e) => return Outcome::Unsupported(e),
    };
    let refused = idx.is_in_peace_zone(attacker.0, attacker.1, attacker.2)
        || idx.is_in_peace_zone(target.0, target.1, target.2);
    let actual = json!({
        "refused": refused,
        "text": if refused { Some(TEXT) } else { None },
    });
    finish_actual(expected, &actual)
}

// ---------------------------------------------------------------------------
// zone.siege_battlefield
// ---------------------------------------------------------------------------

fn parse_zone_area(v: &Value) -> Option<l2_siege_core::rules::ZoneArea> {
    let bounds = v.get("bounds")?.as_array()?;
    if bounds.len() != 6 {
        return None;
    }
    let mut b = [0.0f64; 6];
    for (slot, val) in b.iter_mut().zip(bounds.iter()) {
        *slot = val.as_f64()?;
    }
    let points = match v.get("points") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(rows)) => rows
            .iter()
            .map(|p| {
                let pair = p.as_array()?;
                if pair.len() != 2 {
                    return None;
                }
                Some([pair[0].as_f64()?, pair[1].as_f64()?])
            })
            .collect::<Option<Vec<_>>>()?,
        _ => return None,
    };
    Some(l2_siege_core::rules::ZoneArea { bounds: b, points })
}

fn parse_point3(v: &Value) -> Option<l2_siege_core::profiles_data::Point3> {
    Some(l2_siege_core::profiles_data::Point3 {
        loc_x: f(v, "x")?,
        loc_y: f(v, "y")?,
        loc_z: f(v, "z")?,
    })
}

static WORLD_DATA: OnceLock<Result<l2_server::data_loader::LoadedWorldData, String>> =
    OnceLock::new();

fn loaded_world_data() -> Result<&'static l2_server::data_loader::LoadedWorldData, String> {
    match WORLD_DATA.get_or_init(|| {
        let data_dir = d4_repo_root().join("data");
        l2_server::data_loader::LoadedWorldData::load_from_dir(&data_dir)
            .map_err(|e| format!("LoadedWorldData::load_from_dir: {e:?}"))
    }) {
        Ok(wd) => Ok(wd),
        Err(e) => Err(e.clone()),
    }
}

/// Builds the 7 real C4 castle barrier sets and default closed-door bitmasks
/// from `l2-siege-core::catalog_data` using `l2_geodata_core::castle_door_plane_from_geometry`,
/// matching `l2-server/src/game_server/geodata.rs::build_siege_castle_barriers`.
fn build_catalog_siege_barriers() -> (Vec<l2_geodata_core::CastleBarriers>, Vec<u32>, Vec<usize>, Vec<i32>) {
    use l2_geodata_core::{castle_door_plane_from_geometry, CastleBarriers, CastleDoorPlane};
    use l2_siege_core::catalog_data::{CASTLE_DEFS, GLUDIO_DEF};

    let entries: Vec<(u32, &[l2_siege_core::catalog_data::CatalogDoorDef])> =
        std::iter::once((GLUDIO_DEF.id, GLUDIO_DEF.doors))
            .chain(CASTLE_DEFS.iter().map(|c| (c.id, c.doors)))
            .collect();
    let mut barriers = Vec::with_capacity(entries.len());
    let mut castle_ids = Vec::with_capacity(entries.len());
    let mut door_counts = Vec::with_capacity(entries.len());
    let mut default_masks = Vec::with_capacity(entries.len());

    for (cid, door_defs) in entries {
        let mut bounds = [
            f64::INFINITY,
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        let mut doors = Vec::with_capacity(door_defs.len());
        let mut mask = 0i32;
        for (bit, def) in door_defs.iter().enumerate() {
            bounds[0] = bounds[0].min(def.bounds[0] - 1.0);
            bounds[1] = bounds[1].min(def.bounds[1] - 1.0);
            bounds[2] = bounds[2].min(def.bounds[2]);
            bounds[3] = bounds[3].max(def.bounds[3] + 1.0);
            bounds[4] = bounds[4].max(def.bounds[4] + 1.0);
            bounds[5] = bounds[5].max(def.bounds[5]);
            let plane = castle_door_plane_from_geometry(
                def.position.loc_x,
                def.position.loc_y,
                def.position.loc_z,
                def.bounds,
                def.footprint,
                def.group == "wall",
            )
            .unwrap_or(CastleDoorPlane {
                pos_x: def.position.loc_x,
                pos_y: def.position.loc_y,
                pos_z: def.position.loc_z,
                tx: 1.0,
                ty: 0.0,
                nx: 0.0,
                ny: 1.0,
                min_z: def.bounds[2],
                max_z: def.bounds[5],
                min_along: 0.0,
                max_along: 0.0,
                plane: def.position.loc_y,
            });
            doors.push(plane);
            if !def.default_open && bit < 31 {
                mask |= 1i32 << bit;
            }
        }
        if door_defs.is_empty() {
            bounds = [0.0; 6];
        }
        barriers.push(CastleBarriers { bounds, doors });
        castle_ids.push(cid);
        door_counts.push(door_defs.len());
        default_masks.push(mask);
    }
    (barriers, castle_ids, door_counts, default_masks)
}

fn zone_siege_battlefield(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if inputs.get("source").is_some() {
        use l2_siege_core::catalog_data::{CASTLE_DEFS, GLUDIO_DEF};
        use l2_siege_core::profiles_data::Point3;
        use l2_siege_core::rules::{
            contains_area_slice, contains_areas_slice, side as siege_side, SiegeSide,
        };

        let world_data = match loaded_world_data() {
            Ok(wd) => wd,
            Err(err) => return Outcome::Unsupported(format!("zone.siege_battlefield: {err}")),
        };
        let mut castle_ids: Vec<u32> = world_data.castle_services.castles.iter().map(|c| c.id).collect();
        castle_ids.sort_unstable();
        let catalog_entries = std::iter::once((
            GLUDIO_DEF.id,
            &GLUDIO_DEF.battlefield,
            &GLUDIO_DEF.castle_grounds,
            GLUDIO_DEF.defender_restart,
        ))
        .chain(CASTLE_DEFS.iter().map(|c| {
            (c.id, &c.battlefield, &c.castle_grounds, c.defender_restart)
        }))
        .collect::<Vec<_>>();
        let zone_has_geometry = |z: &l2_siege_core::catalog_data::ZoneAreaDef| {
            !z.areas.is_empty()
                || (z.bounds[0] < z.bounds[3] && z.bounds[1] < z.bounds[4] && z.bounds[2] <= z.bounds[5])
        };
        let zone_contains = |pt: Point3, z: &l2_siege_core::catalog_data::ZoneAreaDef| {
            if !z.areas.is_empty() {
                contains_areas_slice(pt, z.areas)
            } else {
                contains_area_slice(pt, z.bounds, z.points)
            }
        };
        let far_outside = Point3 { loc_x: 400_000.0, loc_y: 400_000.0, loc_z: 0.0 };
        let all_have_bf = catalog_entries.iter().all(|(_, bf, _, _)| zone_has_geometry(bf));
        let all_have_cg = catalog_entries.iter().all(|(_, _, cg, _)| zone_has_geometry(cg));
        let all_restarts_in_bf = catalog_entries.iter().all(|(_, bf, _, r)| {
            zone_contains(
                Point3 { loc_x: r.loc_x, loc_y: r.loc_y, loc_z: r.loc_z },
                bf,
            )
        });
        let all_restarts_in_cg = catalog_entries.iter().all(|(_, _, cg, r)| {
            zone_contains(
                Point3 { loc_x: r.loc_x, loc_y: r.loc_y, loc_z: r.loc_z },
                cg,
            )
        });
        let far_outside_excluded = catalog_entries.iter().all(|(_, bf, cg, _)| {
            !zone_contains(far_outside, bf) && !zone_contains(far_outside, cg)
        });
        let catalog_ids: Vec<u32> = catalog_entries.iter().map(|(id, _, _, _)| *id).collect();
        let actual = json!({
            "castles": castle_ids.len(),
            "castleIds": if castle_ids == catalog_ids { castle_ids } else { vec![] },
            "allHaveBattlefieldZone": all_have_bf,
            "allHaveCastleGroundsZone": all_have_cg,
            "allDefenderRestartsInBattlefield": all_restarts_in_bf,
            "allDefenderRestartsInCastleGrounds": all_restarts_in_cg,
            "farOutsideExcludedForAllCastles": far_outside_excluded,
            "sideOwnerIsDefender": siege_side(1, 1, None, true, 1, false) == Some(SiegeSide::Defender),
            "sideAttackerRegIsAttacker": siege_side(1, 2, Some("attacker"), true, 1, false) == Some(SiegeSide::Attacker),
            "sideFormerOwnerIsAttacker": siege_side(1, 2, None, true, 1, true) == Some(SiegeSide::Attacker),
            "sideDefenderRegIdleIsDefender": siege_side(1, 2, Some("defender"), false, 2, false) == Some(SiegeSide::Defender),
            "sideDefenderRegBattleOtherOwnerIsAttacker": siege_side(1, 2, Some("defender"), true, 2, false) == Some(SiegeSide::Attacker),
        });
        return finish_actual(expected, &actual);
    }
    if inputs.get("activeSiege").is_some() {
        let active = b(inputs, "activeSiege").unwrap_or(false);
        let in_zone = b(inputs, "inField")
            .or_else(|| b(inputs, "insideField"))
            .or_else(|| b(inputs, "inside"))
            .or_else(|| b(inputs, "inZone"))
            .unwrap_or(false);
        let owns_other = b(inputs, "ownsAnotherCastle")
            .or_else(|| b(inputs, "attackerOwnsOtherCastle"))
            .unwrap_or(false);
        let side_in = match inputs.get("side") {
            Some(Value::String(s)) => Some(s.as_str()),
            Some(Value::Null) => None,
            Some(_) => {
                return Outcome::Unsupported("zone.siege_battlefield: invalid side type".to_string())
            }
            None => None,
        };
        let out = l2_siege_core::rules::evaluate_siege_participant(
            active, in_zone, side_in, owns_other,
        );
        return finish_actual(
            expected,
            &json!({
                "participant": out.participant,
                "activeParticipant": out.participant,
                "admitted": out.admitted,
                "side": out.side,
            }),
        );
    }
    if let Some(area_v) = inputs.get("area") {
        let (Some(area), Some(point)) = (
            parse_zone_area(area_v),
            inputs.get("point").and_then(parse_point3),
        ) else {
            return Outcome::Unsupported("malformed area/point".to_string());
        };
        let contains = l2_siege_core::rules::contains_area(point, &area);
        return finish_actual(expected, &json!({"contains": contains}));
    }
    if let Some(areas_v) = inputs.get("areas") {
        let areas = match areas_v.as_array() {
            Some(rows) => rows.iter().map(parse_zone_area).collect::<Option<Vec<_>>>(),
            None => None,
        };
        let (Some(areas), Some(point)) = (areas, inputs.get("point").and_then(parse_point3)) else {
            return Outcome::Unsupported("malformed areas/point".to_string());
        };
        let contains = l2_siege_core::rules::contains_zone(point, &areas);
        return finish_actual(expected, &json!({"contains": contains}));
    }
    if inputs.get("owner").is_some() && inputs.get("clan").is_some() {
        let (Some(owner), Some(clan), Some(original), Some(battle), Some(former)) = (
            i(inputs, "owner"),
            i(inputs, "clan"),
            i(inputs, "originalOwner"),
            b(inputs, "battleActive"),
            b(inputs, "isFormerOwner"),
        ) else {
            return Outcome::Unsupported("malformed side inputs".to_string());
        };
        let reg = if b(inputs, "isAttackerReg") == Some(true) {
            Some("attacker")
        } else if b(inputs, "isDefenderReg") == Some(true) {
            Some("defender")
        } else {
            None
        };
        let side = l2_siege_core::rules::side(
            owner as i32,
            clan as i32,
            reg,
            battle,
            original as i32,
            former,
        );
        let label = match side {
            Some(l2_siege_core::rules::SiegeSide::Defender) => Some("defender"),
            Some(l2_siege_core::rules::SiegeSide::Attacker) => Some("attacker"),
            None => None,
        };
        return finish_actual(expected, &json!({"side": label}));
    }
    Outcome::Unsupported("zone.siege_battlefield vector shape not covered".to_string())
}

// ---------------------------------------------------------------------------
// restart.escape_recall (karma town destination + route policy)
// ---------------------------------------------------------------------------

/// Karma route-allowed policy: free walk/meeting route to Floran Village only.
/// Uses l2-world-data closes_towns for the karma gate and l2-bot-travel-core
/// trip_town_plan to evaluate the closes-towns destination branch.
pub(crate) fn karma_route_allowed(closes_towns: bool, town: &str, route: &Value) -> bool {
    let fee = f(route, "fee").unwrap_or(-1.0);
    let scroll = b(route, "scroll").unwrap_or(true);
    let method = s(route, "method").unwrap_or("");
    // The route policy checks the requested town (only Floran Village is reachable
    // when towns are closed), not the karma destination name.
    let route_ok = town == "Floran Village"
        && fee == 0.0
        && !scroll
        && (method == "walk" || method.starts_with("meeting:"));
    let dest_is_karma_town = closes_towns && route_ok;
    l2_bot_travel_core::cold_trip_safety::trip_town_plan(
        0.0, 0.0, 0.0, 0.0, false, 0.0, 0.0, false, false, dest_is_karma_town, 0.0, 0.0, true,
        0.0, closes_towns, false, 0.0,
    )
    .is_some()
}

fn restart_escape_recall(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let (Some(karma), Some(town), Some(route)) = (
        i(inputs, "karma"),
        s(inputs, "town"),
        inputs.get("route"),
    ) else {
        return Outcome::Unsupported("missing karma/town/route".to_string());
    };
    let closes = l2_world_data::restart::closes_towns(karma as i32);
    let town_for = if closes { "Floran Village" } else { town };
    let allowed = karma_route_allowed(closes, town, route);
    finish_actual(
        expected,
        &json!({
            "closesTowns": closes,
            "townFor": town_for,
            "allowed": allowed,
        }),
    )
}

// ---------------------------------------------------------------------------
// aggro.detection (HotWorldEngine::sweep_aggro)
// ---------------------------------------------------------------------------

fn aggro_detection(vector: &Value) -> Outcome {
    use l2_hot_world_core::*;
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if let Some(src) = s(inputs, "source") {
        if src != "data/Npcs/aggro-ranges.json" {
            return Outcome::Unsupported(format!("unsupported aggro.detection source: {src}"));
        }
        let path = d4_repo_root().join(src);
        let raw = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(err) => return Outcome::Unsupported(format!("cannot read {src}: {err}")),
        };
        let doc: Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(err) => return Outcome::Unsupported(format!("cannot parse {src}: {err}")),
        };
        let Some(ranges) = doc.get("ranges").and_then(Value::as_object) else {
            return Outcome::Unsupported(format!("{src} missing ranges object"));
        };
        let entries = ranges.len() as i64;
        let max_range = ranges
            .values()
            .filter_map(Value::as_i64)
            .max()
            .unwrap_or(0);
        let actual = json!({
            "entries": entries,
            "fallback": DEFAULT_HOSTILE_AGGRO_RANGE as i64,
            "maxRange": max_range,
            "zTolerance": NORMAL_AGGRO_MAX_Z as i64,
            "scanRadius": AGGRO_SCAN_RADIUS as i64,
            "spawnGraceMinMs": SPAWN_AGGRO_DELAY_MIN_MS as i64,
            "spawnGraceMaxMs": SPAWN_AGGRO_DELAY_MAX_MS as i64,
            "silentGuardRadius": SILENT_SIEGE_GUARD_RADIUS as i64,
            "townGuardRadius": TOWN_GUARD_AGGRO_RADIUS as i64,
        });
        let mut diffs = Vec::new();
        cmp_value("out", expected, &actual, &mut diffs);
        return finish(diffs);
    }
    let Some(self_id) = i(inputs, "selfId") else {
        return Outcome::Unsupported("missing selfId".to_string());
    };
    let base_range = match f(inputs, "baseRange") {
        Some(v) => v as f32,
        None => return Outcome::Unsupported("missing baseRange".to_string()),
    };
    let attack_range = match inputs.get("attackRange") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_f64() {
            Some(x) => Some(x as f32),
            None => return Outcome::Unsupported("invalid attackRange".to_string()),
        },
    };
    let horizontal = match f(inputs, "horizontal") {
        Some(v) => v as f32,
        None => return Outcome::Unsupported("missing horizontal".to_string()),
    };
    let dz = match f(inputs, "dz") {
        Some(v) => v as f32,
        None => return Outcome::Unsupported("missing dz".to_string()),
    };
    let bool_in = |key: &str| -> Option<bool> { b(inputs, key) };
    let (Some(hostile), Some(town_guard), Some(dead), Some(in_combat), Some(eligible), Some(silent),
        Some(raid_boss), Some(siege_guard), Some(festival_active), Some(festival_member),
        Some(festival_swarm), Some(los)) = (
        bool_in("hostile"),
        bool_in("townGuard"),
        bool_in("dead"),
        bool_in("inCombat"),
        bool_in("eligible"),
        bool_in("silent"),
        bool_in("raidBoss"),
        bool_in("siegeGuard"),
        bool_in("festivalActive"),
        bool_in("festivalMember"),
        bool_in("festivalSwarm"),
        bool_in("los"),
    ) else {
        return Outcome::Unsupported("missing NPC flag inputs".to_string());
    };
    let mut engine = match HotWorldEngine::new(1024.0) {
        Ok(e) => e,
        Err(e) => return Outcome::Unsupported(format!("HotWorldEngine::new: {e}")),
    };
    let actor_id = 1u32;
    let npc_id = self_id.max(0) as u32;
    let mut actor_flags = FLAG_ALIVE;
    if silent {
        actor_flags |= FLAG_SILENT_MOVING;
    }
    if festival_member {
        actor_flags |= FLAG_FESTIVAL_MEMBER;
    }
    let mut npc_flags = FLAG_NPC;
    if !dead {
        npc_flags |= FLAG_ALIVE;
    }
    if hostile {
        npc_flags |= FLAG_HOSTILE;
    }
    if town_guard {
        npc_flags |= FLAG_TOWN_GUARD;
    }
    if in_combat {
        npc_flags |= FLAG_COMBAT;
    }
    if raid_boss {
        npc_flags |= FLAG_RAID_BOSS;
    }
    if siege_guard {
        npc_flags |= FLAG_SIEGE_GUARD;
    }
    if festival_active {
        npc_flags |= FLAG_FESTIVAL_MOB;
    }
    if festival_swarm {
        npc_flags |= FLAG_FESTIVAL_SWARM;
    }
    let range = if siege_guard {
        attack_range.unwrap_or(base_range)
    } else {
        base_range
    };
    let spec = |id: u32, flags: u32, x: f32, y: f32, z: f32, radius: f32, eligible_at: u64| EntitySpec {
        entity_id: id,
        flags,
        hp: 100.0,
        max_hp: 100.0,
        mp: 0.0,
        max_mp: 0.0,
        cp: 0.0,
        max_cp: 0.0,
        hp_regen: 0.0,
        mp_regen: 0.0,
        cp_regen: 0.0,
        x,
        y,
        z,
        move_speed: 0.0,
        aggro_radius: radius,
        aggro_eligible_at_ms: eligible_at,
        lod_tier: 0,
    };
    let actor = spec(actor_id, actor_flags, 0.0, 0.0, 0.0, 0.0, 0);
    // Eligible now=0: eligible_at=0 (0 > 0 false); ineligible-grace: eligible_at=1.
    let eligible_at = if eligible { 0 } else { 1 };
    let npc = spec(npc_id, npc_flags, horizontal, 0.0, dz, range, eligible_at);
    if let Err(e) = engine.upsert_entity(actor) {
        return Outcome::Unsupported(format!("upsert actor: {e}"));
    }
    if let Err(e) = engine.upsert_entity(npc) {
        return Outcome::Unsupported(format!("upsert npc: {e}"));
    }
    // Reference aggro scan radius is 1200, max Z tolerance 400, silent guard radius 250.
    let pairs = engine.sweep_aggro_with_los(0, 1200.0, 400.0, 250.0, |_, _| los);
    let engages = pairs.iter().any(|&(a, n)| a == actor_id && n == npc_id);
    let actual = json!({"engages": engages});
    let mut diffs = Vec::new();
    cmp_value("out", expected, &actual, &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// npc.ai.combat_skill_choice
// ---------------------------------------------------------------------------

fn ai_type_code(name: &str) -> u8 {
    match name {
        "fighter" => l2_world_data::CHOICE_AI_FIGHTER,
        "mage" => l2_world_data::CHOICE_AI_MAGE,
        "balanced" => l2_world_data::CHOICE_AI_BALANCED,
        "archer" => l2_world_data::CHOICE_AI_ARCHER,
        _ => l2_world_data::CHOICE_AI_NONE,
    }
}

fn ai_type_name(code: u8) -> &'static str {
    match code {
        l2_world_data::CHOICE_AI_FIGHTER => "fighter",
        l2_world_data::CHOICE_AI_MAGE => "mage",
        l2_world_data::CHOICE_AI_BALANCED => "balanced",
        l2_world_data::CHOICE_AI_ARCHER => "archer",
        _ => "none",
    }
}

fn category_code(kind: &str) -> Option<u8> {
    match kind {
        "hard_control" => Some(l2_world_data::SKILL_CAT_HARD_CONTROL),
        "sleep" => Some(l2_world_data::SKILL_CAT_SLEEP),
        "root" => Some(l2_world_data::SKILL_CAT_ROOT),
        "mute" => Some(l2_world_data::SKILL_CAT_MUTE),
        "debuff" => Some(l2_world_data::SKILL_CAT_DEBUFF),
        "damage" => Some(l2_world_data::SKILL_CAT_DAMAGE),
        _ => None,
    }
}

fn build_combat_skill(v: &Value, self_id: u32) -> Option<l2_world_data::NpcCombatSkill> {
    use l2_world_data::{
        NPC_SKILL_FLAG_BUFF_EFFECT, NPC_SKILL_FLAG_HAS_EFFECT, NPC_SKILL_FLAG_SPELL,
        SKILL_CAT_DEBUFF, SKILL_CAT_DAMAGE, SKILL_CAT_HARD_CONTROL, SKILL_CAT_MUTE,
        SKILL_CAT_ROOT, SKILL_CAT_SLEEP, SKILL_TARGET_ENEMY, SKILL_TARGET_SELF,
    };
    let target = v.get("target").and_then(Value::as_str).unwrap_or("enemy");
    let target_kind = match target {
        "self" => SKILL_TARGET_SELF,
        "enemy" => SKILL_TARGET_ENEMY,
        _ => 0,
    };
    let effect = v.get("effect").and_then(Value::as_str).unwrap_or("");
    let effect_type = v.get("effectType").and_then(Value::as_str).unwrap_or("");
    let distance = v.get("distance").and_then(Value::as_f64).unwrap_or(0.0);
    let mut flags = 0u16;
    if v.get("spell").and_then(Value::as_bool) == Some(true) {
        flags |= NPC_SKILL_FLAG_SPELL;
    }
    if !effect.is_empty() {
        flags |= NPC_SKILL_FLAG_HAS_EFFECT;
    }
    if effect_type == "buff" {
        flags |= NPC_SKILL_FLAG_BUFF_EFFECT;
    }
    let category = match effect {
        "stun" | "paralyze" => SKILL_CAT_HARD_CONTROL,
        "sleep" => SKILL_CAT_SLEEP,
        "root" => SKILL_CAT_ROOT,
        "silence" | "physical_mute" | "magic_mute" | "mute" => SKILL_CAT_MUTE,
        _ => {
            if effect_type == "debuff" {
                SKILL_CAT_DEBUFF
            } else {
                SKILL_CAT_DAMAGE
            }
        }
    };
    Some(l2_world_data::NpcCombatSkill {
        self_id,
        level: 0,
        target_kind,
        category,
        flags,
        vuln_idx: 0,
        resist_stat_code: 0,
        consumed_mp: 0.0,
        power: 0.0,
        hit_time_ms: 0.0,
        reuse_ms: 0.0,
        distance,
        raw_distance: distance,
        duration_ms: 0.0,
        magic_level: 0.0,
        level_depend: 0.0,
        eff_level_depend: 0.0,
        base_land_rate: 0.0,
        dot_count: 0,
        dot_interval_ms: 0.0,
        dot_damage: 0.0,
        effect_name: effect.to_string(),
        resist_stat_name: String::new(),
        vuln_stat_name: String::new(),
        buff_muls: [0.0; 7],
        buff_adds: [0.0; 3],
    })
}

fn selected_kind_name(kind: l2_cold_world_core::npc_choice::SelectedActionKind) -> &'static str {
    use l2_cold_world_core::npc_choice::SelectedActionKind::*;
    match kind {
        Buff => "buff",
        HardControl => "hard_control",
        Sleep => "sleep",
        Root => "root",
        Mute => "mute",
        Debuff => "debuff",
        Damage => "damage",
    }
}

fn npc_ai_combat_skill_choice(vector: &Value) -> Outcome {
    use l2_cold_world_core::npc_choice::{
        ai_type_for, select_skill, skill_chance, TargetImpairments,
    };
    use l2_cold_world_core::rng::SliceRng;
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };

    // Chance table vectors: {kind, close, aiType, targetAiType} -> chancePct.
    if let (Some(kind), Some(close), Some(ai), Some(target_ai)) = (
        s(inputs, "kind"),
        b(inputs, "close"),
        s(inputs, "aiType"),
        s(inputs, "targetAiType"),
    ) {
        let Some(cat) = category_code(kind) else {
            return Outcome::Unsupported(format!("unknown skill kind {kind:?}"));
        };
        let distance = if close { 100.0 } else { 300.0 };
        let chance = skill_chance(distance, cat, ai_type_code(ai), ai_type_code(target_ai));
        return finish_actual(expected, &json!({"chancePct": chance}));
    }

    // AI type selection vectors: {explicit, skills, attackRadius} -> aiType.
    if inputs.get("attackRadius").is_some() && inputs.get("usable").is_none() {
        let attack_radius = match f(inputs, "attackRadius") {
            Some(v) => v,
            None => return Outcome::Unsupported("invalid attackRadius".to_string()),
        };
        let explicit_name = inputs.get("explicit").and_then(Value::as_str).unwrap_or("");
        let explicit = if explicit_name.is_empty() {
            l2_world_data::CHOICE_AI_NONE
        } else {
            ai_type_code(explicit_name)
        };
        let raw_skills = arr(inputs, "skills").cloned().unwrap_or_default();
        let mut skills = Vec::with_capacity(raw_skills.len());
        for (idx, sk) in raw_skills.iter().enumerate() {
            match build_combat_skill(sk, idx as u32 + 1) {
                Some(s) => skills.push(s),
                None => return Outcome::Unsupported("invalid skill entry".to_string()),
            }
        }
        let ai = ai_type_for(explicit, &skills, attack_radius);
        return finish_actual(expected, &json!({"aiType": ai_type_name(ai)}));
    }

    // Reuse floor and debuff-gap vectors use pure fight_loop::npc_skill_reuse_ms.
    if let Some(reuse) = i(inputs, "reuse") {
        let reuse_ms = l2_cold_world_core::fight_loop::npc_skill_reuse_ms(reuse);
        return finish_actual(expected, &json!({ "reuseMs": reuse_ms }));
    }
    if s(inputs, "source") == Some("NpcCombatChoice.DEBUFF_GAP_MS") {
        return finish_actual(
            expected,
            &json!({
                "debuffGapMs": l2_cold_world_core::npc_choice::DEBUFF_GAP_MS as i64,
                "reuseFloorMs": l2_cold_world_core::fight_loop::npc_skill_reuse_ms(0),
            }),
        );
    }

    // Skill selection vectors.
    let raw_skills = match arr(inputs, "skills") {
        Some(v) => v,
        None => return Outcome::Unsupported("missing skills".to_string()),
    };
    let id_to_slot: BTreeMap<String, u32> = raw_skills
        .iter()
        .enumerate()
        .filter_map(|(idx, sk)| {
            sk.get("id")
                .and_then(Value::as_str)
                .map(|id| (id.to_string(), idx as u32 + 1))
        })
        .collect();
    let mut skills = Vec::with_capacity(raw_skills.len());
    for (idx, sk) in raw_skills.iter().enumerate() {
        match build_combat_skill(sk, idx as u32 + 1) {
            Some(s) => skills.push(s),
            None => return Outcome::Unsupported("invalid skill entry".to_string()),
        }
    }
    let usable_ids: Vec<u32> = arr(inputs, "usable")
        .map(|rows| {
            rows.iter()
                .filter_map(Value::as_str)
                .filter_map(|id| id_to_slot.get(id).copied())
                .collect()
        })
        .unwrap_or_default();
    // Vector buffNeeded lists skill ids that need the buff. Rust select_skill
    // callback receives has_buff(effect_name); map each effect name back to its
    // skill id so needed skills report no active buff.
    let needed_ids: Vec<u32> = arr(inputs, "buffNeeded")
        .map(|rows| {
            rows.iter()
                .filter_map(Value::as_str)
                .filter_map(|id| id_to_slot.get(id).copied())
                .collect()
        })
        .unwrap_or_default();
    let mut effect_to_id: BTreeMap<String, u32> = BTreeMap::new();
    for sk in &skills {
        effect_to_id.entry(sk.effect_name.clone()).or_insert(sk.self_id);
    }
    let has_target = inputs.get("hasTarget").and_then(Value::as_bool).unwrap_or(true);
    let impairments_v = inputs.get("impairments").cloned().unwrap_or(Value::Null);
    let impairments = TargetImpairments {
        disabled: b(&impairments_v, "disabled").unwrap_or(false),
        rooted: b(&impairments_v, "rooted").unwrap_or(false),
        silenced: b(&impairments_v, "silenced").unwrap_or(false),
    };
    let ai = inputs
        .get("aiType")
        .and_then(Value::as_str)
        .map(ai_type_code)
        .unwrap_or(l2_world_data::CHOICE_AI_FIGHTER);
    let target_ai = inputs
        .get("targetAiType")
        .and_then(Value::as_str)
        .map(ai_type_code)
        .unwrap_or(l2_world_data::CHOICE_AI_FIGHTER);
    let debuff_ready = inputs
        .get("debuffReady")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let rolls: Vec<f64> = arr(inputs, "rng")
        .map(|rows| rows.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    let mut rng = SliceRng::new(&rolls, 1.0);
    let selected = select_skill(
        &skills,
        0.0,
        0.0,
        has_target,
        impairments,
        ai,
        target_ai,
        debuff_ready,
        |sk| usable_ids.contains(&sk.self_id),
        |effect_name| {
            let id = effect_to_id.get(effect_name).copied().unwrap_or(0);
            // Buff needed <=> not currently active.
            !needed_ids.contains(&id)
        },
        &mut rng,
    );
    let actual_selected = match selected {
        None => Value::Null,
        Some((idx, kind)) => {
            let id = raw_skills[idx]
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("");
            json!({"skill": id, "category": selected_kind_name(kind)})
        }
    };
    finish_actual(expected, &json!({"selected": actual_selected}))
}

// ---------------------------------------------------------------------------
// npc.ai.control_suspend
// ---------------------------------------------------------------------------

fn npc_ai_control_suspend(vector: &Value) -> Outcome {
    use l2_hot_combat_core::{can_attack, can_cast, can_move, EffectImpairments};
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    // Fight-end / chase-restart transitions via l2_hot_combat_core::control_suspend_transition.
    if inputs.get("targetFakeDead").is_some() || inputs.get("controlExpired").is_some() {
        let out = l2_hot_combat_core::control_suspend_transition(
            b(inputs, "targetFakeDead").unwrap_or(false),
            b(inputs, "controlExpired").unwrap_or(false),
            b(inputs, "pendingPath").unwrap_or(false),
        );
        return finish_actual(
            expected,
            &json!({
                "action": out.action,
                "preserveAggro": out.preserve_aggro,
            }),
        );
    }
    let mut imp = EffectImpairments::default();
    for key in ["stun", "sleep", "paralyze", "fear", "root", "silence"] {
        if b(inputs, key) == Some(true) {
            imp.absorb_control(key, "");
        }
    }
    for key in ["physicalMute", "magicMute"] {
        if b(inputs, key) == Some(true) {
            imp.absorb_bool_stat(key, true);
        }
    }
    let actual = json!({
        "canMove": can_move(&imp),
        "canAttack": can_attack(&imp),
        "loopSuspended": imp.disabled,
        "meleeAllowed": can_attack(&imp),
        "castBlocked": !can_cast(&imp, false),
        "targetPreserved": true,
        "physicalSkillsBlocked": !can_cast(&imp, false),
        "magicSkillsBlocked": !can_cast(&imp, true),
    });
    finish_actual(expected, &actual)
}

// ---------------------------------------------------------------------------
// aggro.hate_table (runtime NpcHate table; no public pure helper)
// ---------------------------------------------------------------------------

fn aggro_hate_table(vector: &Value) -> Outcome {
    use l2_cold_world_core::fight_loop::{hate_from_damage, select_most_hated};
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    // Shape 1: damage -> hate conversion (`fight_loop::hate_from_damage`).
    if let Some(dmg_val) = inputs.get("damage") {
        let dmg = match dmg_val {
            Value::Null => f64::NAN,
            v => match as_f64(v) {
                Some(n) => n,
                None => return Outcome::Unsupported("aggro.hate_table: invalid damage value".to_string()),
            },
        };
        let Some(exp_hate) = expected.get("hate").and_then(as_f64) else {
            return Outcome::Unsupported("aggro.hate_table: missing expected.hate".to_string());
        };
        let mut diffs = Vec::new();
        cmp_f("hate", exp_hate, hate_from_damage(dmg), &mut diffs);
        return finish(diffs);
    }
    if let (Some(hate), Some(aggro)) = (
        inputs.get("hate").and_then(as_f64),
        inputs.get("aggro").and_then(as_f64),
    ) {
        let Some(exp_hate) = expected.get("hate").and_then(as_f64) else {
            return Outcome::Unsupported("aggro.hate_table: missing expected.hate".to_string());
        };
        let mut diffs = Vec::new();
        cmp_f(
            "hate",
            exp_hate,
            l2_cold_world_core::fight_loop::hate_add_with_engage(hate, aggro),
            &mut diffs,
        );
        return finish(diffs);
    }
    // Shape 2: mostHated selection without mutation action (`fight_loop::select_most_hated`).
    if let Some(entries_val) = inputs.get("entries").and_then(Value::as_array) {
        if inputs.get("action").is_none() {
            if expected.get("selected").is_none() && expected.get("selectedHate").is_none() {
                return Outcome::Unsupported("aggro.hate_table: missing expected selected/selectedHate".to_string());
            }
            let mut parsed: Vec<(&str, f64)> = Vec::with_capacity(entries_val.len());
            for e in entries_val {
                let Some(id) = e.get("id").and_then(Value::as_str) else {
                    return Outcome::Unsupported("aggro.hate_table: invalid entry id".to_string());
                };
                let Some(h) = e.get("hate").and_then(as_f64) else {
                    return Outcome::Unsupported("aggro.hate_table: invalid entry hate".to_string());
                };
                parsed.push((id, h));
            }
            let (selected, selected_hate) = select_most_hated(&parsed);
            let mut diffs = Vec::new();
            if let Some(exp_sel) = expected.get("selected") {
                let act_sel = selected.map_or(Value::Null, |st| Value::String(st.to_string()));
                if exp_sel != &act_sel {
                    diffs.push(format!("selected: expected {exp_sel}, actual {act_sel}"));
                }
            }
            if let Some(v) = expected.get("selectedHate") {
                match as_f64(v) {
                    Some(x) => cmp_f("selectedHate", x, selected_hate, &mut diffs),
                    None => diffs.push(format!("selectedHate: expected float {v}")),
                }
            }
            return finish(diffs);
        }
        if let Some(action_obj) = inputs.get("action").and_then(Value::as_object) {
            use l2_cold_world_core::fight_loop::{apply_hate_table_action, HateTableAction};
            let initial: Vec<(String, f64)> = entries_val
                .iter()
                .filter_map(|e| Some((e.get("id")?.as_str()?.to_string(), as_f64(e.get("hate")?)?)))
                .collect();
            let act_type = action_obj.get("type").and_then(Value::as_str).unwrap_or("");
            let target_s = action_obj.get("target").and_then(Value::as_str);
            let action = match act_type {
                "attack" => HateTableAction::Attack {
                    target: target_s.unwrap_or(""),
                    aggro: action_obj.get("aggro").and_then(as_f64).unwrap_or(0.0),
                },
                "engage" => HateTableAction::Engage {
                    target: target_s.unwrap_or(""),
                    skip_aggro: action_obj
                        .get("skipAggro")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                },
                "reduce" => HateTableAction::Reduce {
                    target: target_s,
                    amount: action_obj.get("amount").and_then(as_f64).unwrap_or(0.0),
                },
                "remove" => HateTableAction::Remove {
                    target: target_s.unwrap_or(""),
                },
                other => {
                    return Outcome::Unsupported(format!(
                        "aggro.hate_table: unknown action type {other:?}"
                    ));
                }
            };
            let (out_entries, sel, sel_hate) = apply_hate_table_action(&initial, action);
            let act_entries: Vec<Value> = out_entries
                .into_iter()
                .map(|(id, h)| {
                    json!({
                        "id": id,
                        "hate": if h == h.trunc() { json!(h as i64) } else { json!(h) },
                    })
                })
                .collect();
            let actual = json!({
                "entries": act_entries,
                "selected": sel.map(Value::String).unwrap_or(Value::Null),
                "selectedHate": if sel_hate == sel_hate.trunc() { json!(sel_hate as i64) } else { json!(sel_hate) },
            });
            return finish_actual(expected, &actual);
        }
    }
    Outcome::Unsupported("aggro.hate_table: unknown vector shape".to_string())
}

// ---------------------------------------------------------------------------
// aggro.spawn_grace (HotWorldEngine::sweep_aggro eligibility timestamp)
// ---------------------------------------------------------------------------

fn aggro_spawn_grace(vector: &Value) -> Outcome {
    use l2_hot_world_core::*;
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let (Some(spawn_at), Some(now), Some(roll)) =
        (u(inputs, "spawnAt"), u(inputs, "now"), u(inputs, "roll"))
    else {
        return Outcome::Unsupported("aggro.spawn_grace: missing spawnAt/now/roll".to_string());
    };
    let roll_u32 = match u32::try_from(roll) {
        Ok(r) if r < SPAWN_AGGRO_DELAY_BUCKETS => r,
        _ => {
            return Outcome::Unsupported(format!(
                "aggro.spawn_grace: roll out of range 0..{SPAWN_AGGRO_DELAY_BUCKETS}: {roll}"
            ));
        }
    };
    let delay_ms = sample_spawn_aggro_delay_ms(roll_u32);
    let eligible_at = spawn_at.saturating_add(delay_ms);
    let mut engine = match HotWorldEngine::new(1024.0) {
        Ok(e) => e,
        Err(e) => return Outcome::Unsupported(format!("HotWorldEngine::new: {e}")),
    };
    let actor_id = 1u32;
    let npc_id = 2u32;
    let actor = EntitySpec {
        entity_id: actor_id,
        flags: FLAG_ALIVE,
        hp: 100.0,
        max_hp: 100.0,
        mp: 0.0,
        max_mp: 0.0,
        cp: 0.0,
        max_cp: 0.0,
        hp_regen: 0.0,
        mp_regen: 0.0,
        cp_regen: 0.0,
        x: 0.0,
        y: 0.0,
        z: 0.0,
        move_speed: 0.0,
        aggro_radius: 0.0,
        aggro_eligible_at_ms: 0,
        lod_tier: 0,
    };
    let npc = EntitySpec {
        entity_id: npc_id,
        flags: FLAG_NPC | FLAG_ALIVE | FLAG_HOSTILE,
        hp: 100.0,
        max_hp: 100.0,
        mp: 0.0,
        max_mp: 0.0,
        cp: 0.0,
        max_cp: 0.0,
        hp_regen: 0.0,
        mp_regen: 0.0,
        cp_regen: 0.0,
        x: 10.0,
        y: 0.0,
        z: 0.0,
        move_speed: 0.0,
        aggro_radius: 500.0,
        aggro_eligible_at_ms: eligible_at,
        lod_tier: 0,
    };
    if let Err(e) = engine.upsert_entity(actor) {
        return Outcome::Unsupported(format!("aggro.spawn_grace: upsert actor: {e}"));
    }
    if let Err(e) = engine.upsert_entity(npc) {
        return Outcome::Unsupported(format!("aggro.spawn_grace: upsert npc: {e}"));
    }
    let pairs = engine.sweep_aggro(now, 1200.0, 400.0, 250.0);
    let eligible = pairs.iter().any(|&(a, n)| a == actor_id && n == npc_id);
    finish_actual(expected, &json!({"delayMs": delay_ms, "eligible": eligible}))
}

// ---------------------------------------------------------------------------
// geodata.barrier_siege (public GeodataWorld + synthetic wallSlot/outerSlot)
// ---------------------------------------------------------------------------

/// Synthetic castle fixtures mirroring the oracle generator's wallSlot and
/// outerSlot (verification/c4/gen-oracle-vectors-d45.mjs); the committed
/// vectors carry only mask/from/to/allowDoorTarget and reference castles 1/2.
fn siege_fixture_castles() -> Vec<l2_geodata_core::CastleBarriers> {
    use l2_geodata_core::{CastleBarriers, CastleDoorPlane};
    vec![
        CastleBarriers {
            bounds: [0.0, 0.0, -100.0, 200.0, 200.0, 100.0],
            doors: vec![CastleDoorPlane {
                pos_x: 100.0,
                pos_y: 100.0,
                pos_z: 0.0,
                tx: 0.0,
                ty: 1.0,
                nx: -1.0,
                ny: 0.0,
                min_z: -100.0,
                max_z: 100.0,
                min_along: 0.0,
                max_along: 200.0,
                plane: -100.0,
            }],
        },
        CastleBarriers {
            bounds: [1000.0, 0.0, -100.0, 1200.0, 200.0, 100.0],
            doors: vec![CastleDoorPlane {
                pos_x: 1050.0,
                pos_y: 100.0,
                pos_z: 0.0,
                tx: 0.0,
                ty: 1.0,
                nx: -1.0,
                ny: 0.0,
                min_z: -100.0,
                max_z: 100.0,
                min_along: -1.0,
                max_along: 201.0,
                plane: -1050.0,
            }],
        },
    ]
}

fn geodata_barrier_siege(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if inputs.get("source").is_some() {
        use l2_siege_core::catalog_data::{CASTLE_DEFS, GLUDIO_DEF};

        let world_data = match loaded_world_data() {
            Ok(wd) => wd,
            Err(err) => return Outcome::Unsupported(format!("geodata.barrier_siege: {err}")),
        };
        let (castles, catalog_ids, door_counts, default_masks) = build_catalog_siege_barriers();
        let mut service_ids: Vec<u32> = world_data.castle_services.castles.iter().map(|c| c.id).collect();
        service_ids.sort_unstable();
        let all_residence_services = world_data.castle_services.castles.len() == catalog_ids.len()
            && world_data
                .castle_services
                .castles
                .iter()
                .all(|c| c.throne.is_some() && c.mass_bounds.is_some() && !c.npcs.is_empty());
        let all_herald_and_artifact = GLUDIO_DEF.herald.npc_id > 0
            && GLUDIO_DEF.artifact.npc_id > 0
            && CASTLE_DEFS
                .iter()
                .all(|c| c.herald.npc_id > 0 && !c.artifacts.is_empty());
        let castle_defs_with_doormen = CASTLE_DEFS
            .iter()
            .filter(|c| !c.doormen.is_empty())
            .count();

        let door0 = &GLUDIO_DEF.doors[0];
        let (x0, y0, z0) = (door0.position.loc_x, door0.position.loc_y - 165.0, door0.position.loc_z);
        let (x1, y1, z1) = (door0.position.loc_x, door0.position.loc_y + 165.0, door0.position.loc_z);
        let mut world = l2_geodata_core::GeodataWorld::new();
        if !register_flat(&mut world, x0, y0, z0 as i16)
            || !register_flat(&mut world, x1, y1, z1 as i16)
        {
            return Outcome::Unsupported(
                "geodata.barrier_siege: failed to register synthetic flat region for Gludio door".to_string(),
            );
        }
        if world.set_siege_castles(castles).is_err() {
            return Outcome::Unsupported(
                "geodata.barrier_siege: set_siege_castles failed for 7-castle catalog".to_string(),
            );
        }
        let closed_barriers = l2_geodata_core::DynamicBarriers {
            garden_closed: false,
            siege_masks: &default_masks,
            clan_hall_closed_mask: 0,
        };
        let open_masks = [0i32; 7];
        let open_barriers = l2_geodata_core::DynamicBarriers {
            garden_closed: false,
            siege_masks: &open_masks,
            clan_hall_closed_mask: 0,
        };
        let closed_blocked = match world.walk_straight(x0, y0, z0, x1, y1, z1, closed_barriers) {
            l2_geodata_core::WalkStraightOutcome::Result { reached, .. } => !reached,
            l2_geodata_core::WalkStraightOutcome::NeedRegion(rx, ry) => {
                return Outcome::Unsupported(format!(
                    "geodata.barrier_siege: Gludio closed-door walk needed region {rx}_{ry}"
                ));
            }
        };
        let open_passes = match world.walk_straight(x0, y0, z0, x1, y1, z1, open_barriers) {
            l2_geodata_core::WalkStraightOutcome::Result { reached, .. } => reached,
            l2_geodata_core::WalkStraightOutcome::NeedRegion(rx, ry) => {
                return Outcome::Unsupported(format!(
                    "geodata.barrier_siege: Gludio open-door walk needed region {rx}_{ry}"
                ));
            }
        };
        let actual = json!({
            "castles": service_ids.len(),
            "castleIds": if service_ids == catalog_ids { service_ids } else { vec![] },
            "doorCounts": door_counts,
            "defaultClosedMasks": default_masks,
            "allCastlesHaveResidenceServices": all_residence_services,
            "allSevenHaveHeraldAndArtifact": all_herald_and_artifact,
            "castleDefsWithDoormen": castle_defs_with_doormen,
            "gludioDoorBlocksWhenClosed": closed_blocked,
            "gludioDoorPassesWhenOpen": open_passes,
        });
        return finish_actual(expected, &actual);
    }
    let Some(mask_obj) = inputs.get("mask").and_then(Value::as_object) else {
        return Outcome::Unsupported("geodata.barrier_siege: missing mask".to_string());
    };
    if mask_obj.keys().any(|k| k != "1" && k != "2") {
        return Outcome::Unsupported(
            "geodata.barrier_siege: mask references a castle outside the synthetic wallSlot/outerSlot fixtures"
                .to_string(),
        );
    }
    let mask_at = |key: &str| -> Option<i32> {
        match mask_obj.get(key) {
            None => Some(0),
            Some(v) => v
                .as_i64()
                .filter(|n| *n >= i64::from(i32::MIN) && *n <= i64::from(i32::MAX))
                .map(|n| n as i32),
        }
    };
    let (Some(m1), Some(m2)) = (mask_at("1"), mask_at("2")) else {
        return Outcome::Unsupported(
            "geodata.barrier_siege: invalid mask value for castle 1/2".to_string(),
        );
    };
    let masks = [m1, m2];
    let (Some(from), Some(to)) = (
        inputs.get("from").and_then(point3),
        inputs.get("to").and_then(point3),
    ) else {
        return Outcome::Unsupported("geodata.barrier_siege: missing from/to".to_string());
    };
    let Some(allow_door_target) = b(inputs, "allowDoorTarget") else {
        return Outcome::Unsupported(
            "geodata.barrier_siege: missing allowDoorTarget".to_string(),
        );
    };
    // Vector Z values are integral i16-range heights; represent them in a flat
    // synthetic region, then use the public walk/LOS barrier path.
    if from.2.fract() != 0.0 || from.2 < i16::MIN as f64 || from.2 > i16::MAX as f64 {
        return Outcome::Unsupported(
            "geodata.barrier_siege: from.z not representable as flat cell i16".to_string(),
        );
    }
    let z = from.2 as i16;
    let mut world = l2_geodata_core::GeodataWorld::new();
    if !register_flat(&mut world, from.0, from.1, z) || !register_flat(&mut world, to.0, to.1, z) {
        return Outcome::Unsupported(
            "geodata.barrier_siege: failed to register synthetic flat region".to_string(),
        );
    }
    if world.set_siege_castles(siege_fixture_castles()).is_err() {
        return Outcome::Unsupported("geodata.barrier_siege: set_siege_castles failed".to_string());
    }
    let barriers = l2_geodata_core::DynamicBarriers {
        garden_closed: false,
        siege_masks: &masks,
        clan_hall_closed_mask: 0,
    };
    // has_line_of_sight passes allow_door_target=true; walk_straight passes
    // allow_door_target=false, so each vector exercises the matching public
    // entry point without reimplementing siege_blocks.
    let blocked = if allow_door_target {
        match world.has_line_of_sight(from.0, from.1, from.2, to.0, to.1, to.2, barriers) {
            l2_geodata_core::LosOutcome::Result(clear) => !clear,
            l2_geodata_core::LosOutcome::NeedRegion(rx, ry) => {
                return Outcome::Unsupported(format!(
                    "geodata.barrier_siege: LOS needed region {rx}_{ry}"
                ));
            }
        }
    } else {
        match world.walk_straight(from.0, from.1, from.2, to.0, to.1, to.2, barriers) {
            l2_geodata_core::WalkStraightOutcome::Result { reached, .. } => !reached,
            l2_geodata_core::WalkStraightOutcome::NeedRegion(rx, ry) => {
                return Outcome::Unsupported(format!(
                    "geodata.barrier_siege: walk_straight needed region {rx}_{ry}"
                ));
            }
        }
    };
    finish_actual(expected, &json!({"blocked": blocked}))
}

// ---------------------------------------------------------------------------
// prototype.geodata_model (proof inventory + live l2-geodata-verified checks)
// ---------------------------------------------------------------------------

fn prototype_geodata_model(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("empty expected".to_string());
    }
    let Some(module_rel) = s(inputs, "module") else {
        return Outcome::Unsupported("prototype.geodata_model: missing module".to_string());
    };
    let repo_root = d4_repo_root();
    let lean_path = repo_root.join(module_rel);
    let lean_text = match std::fs::read_to_string(&lean_path) {
        Ok(t) => t,
        Err(e) => {
            return Outcome::Unsupported(format!(
                "prototype.geodata_model: cannot read {module_rel}: {e}"
            ));
        }
    };
    let theorems: Vec<String> = lean_text
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("theorem ")?;
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if name.is_empty() { None } else { Some(name) }
        })
        .collect();

    // Exercise every exported l2-geodata-verified primitive with positive & negative controls.
    let mut diffs = Vec::new();
    let mut verified_fns: Vec<&str> = Vec::new();
    if l2_geodata_verified::decode_cell_z(0xFFF8) == -8
        && l2_geodata_verified::decode_cell_z(0x7FF0) == 16376
        && l2_geodata_verified::decode_cell_z(0x8000) == -16384
        && l2_geodata_verified::decode_cell_z(0x1235) % 8 == 0
    {
        verified_fns.push("decode_cell_z");
    } else {
        diffs.push("l2_geodata_verified::decode_cell_z sanity failed".to_string());
    }
    if l2_geodata_verified::decode_cell_nswe(0x000F) == 15
        && l2_geodata_verified::decode_cell_nswe(0xFFF8) == 8
        && l2_geodata_verified::decode_cell_nswe(0x8000) == 0
    {
        verified_fns.push("decode_cell_nswe");
    } else {
        diffs.push("l2_geodata_verified::decode_cell_nswe sanity failed".to_string());
    }
    if l2_geodata_verified::cell_step_allowed(15, 1, 15, 0, 64)
        && !l2_geodata_verified::cell_step_allowed(15, 1, 15, 0, 65)
        && !l2_geodata_verified::cell_step_allowed(15, 1, 0, 0, 0)
    {
        verified_fns.push("cell_step_allowed");
    } else {
        diffs.push("l2_geodata_verified::cell_step_allowed sanity failed".to_string());
    }
    if l2_geodata_verified::block_index_in_region(0, 0) == 0
        && l2_geodata_verified::block_index_in_region(32767, 32767) == 65535
    {
        verified_fns.push("block_index_in_region");
    } else {
        diffs.push("l2_geodata_verified::block_index_in_region sanity failed".to_string());
    }
    if l2_geodata_verified::cell_in_block(0, 0) == 0
        && l2_geodata_verified::cell_in_block(32767, 32767) == 63
    {
        verified_fns.push("cell_in_block");
    } else {
        diffs.push("l2_geodata_verified::cell_in_block sanity failed".to_string());
    }
    if l2_geodata_verified::vertical_heuristic_units(0, 0) == 0
        && l2_geodata_verified::vertical_heuristic_units(0, 64) == 16
        && l2_geodata_verified::vertical_heuristic_units(0, 65) == 32
        && l2_geodata_verified::vertical_heuristic_units(65, 0) == 32
    {
        verified_fns.push("vertical_heuristic_units");
    } else {
        diffs.push("l2_geodata_verified::vertical_heuristic_units sanity failed".to_string());
    }
    if l2_geodata_verified::see_over_clear(64, 0) && !l2_geodata_verified::see_over_clear(65, 0) {
        verified_fns.push("see_over_clear");
    } else {
        diffs.push("l2_geodata_verified::see_over_clear sanity failed".to_string());
    }

    let core_rules: Vec<&str> = [
        "geodata.cell_decode",
        "geodata.cell_step_rule",
        "geodata.region_cell_index",
        "geodata.los",
        "geodata.astar_heuristic",
    ]
    .into_iter()
    .filter(|r| adapter(r).is_some())
    .collect();

    if let Some(meta_unproven) = vector.get("unproven").and_then(Value::as_array) {
        for item in meta_unproven {
            if let Some(label) = item.as_str() {
                if theorems.iter().any(|t| t == label) {
                    diffs.push(format!("unproven metadata entry {label:?} unexpectedly exists as Lean theorem"));
                }
            }
        }
    }

    if let Some(manifest_exp) = vector.get("geodataManifest") {
        let rel_path = repo_root.join("scripts/geodata-release.json");
        match std::fs::read_to_string(&rel_path)
            .map_err(|e| format!("read geodata-release.json: {e}"))
            .and_then(|s| serde_json::from_str::<Value>(&s).map_err(|e| format!("parse geodata-release.json: {e}")))
        {
            Ok(doc) => {
                if let Some(m) = doc.get("manifest") {
                    let regions = m.get("regions").and_then(Value::as_array);
                    let actual_manifest = json!({
                        "regions": regions.map(|a| a.len()).unwrap_or(0),
                        "excludedRegions": m.get("excludedRegions").cloned().unwrap_or_else(|| json!([])),
                        "bytes": regions
                            .map(|a| a.iter().filter_map(|r| r.get("bytes").and_then(Value::as_i64)).sum::<i64>())
                            .unwrap_or(0),
                        "releaseSha256": doc.get("sha256").cloned().unwrap_or(Value::Null),
                    });
                    cmp_value("geodataManifest", manifest_exp, &actual_manifest, &mut diffs);
                } else {
                    diffs.push("scripts/geodata-release.json missing manifest key".to_string());
                }
            }
            Err(e) => diffs.push(e),
        }
    }

    let actual = json!({
        "theorems": theorems,
        "count": theorems.len(),
        "rules": core_rules,
        "verifiedFunctions": verified_fns,
    });
    cmp_value("out", expected, &actual, &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// restart.location_flags (runtime RestartPoint locations/Die flags/arena)
// ---------------------------------------------------------------------------

fn restart_location_flags(vector: &Value) -> Outcome {
    use l2_world_data::restart::resolve_restart_location;
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("restart.location_flags: empty expected object".into());
    }
    let (
        Some(loc_i),
        Some(siege),
        Some(hall),
        Some(castle),
        Some(hq),
        Some(arena_death),
        Some(duel),
        Some(siege_town),
    ) = (
        i(inputs, "location"),
        b(inputs, "siege"),
        b(inputs, "hall"),
        b(inputs, "castle"),
        b(inputs, "hq"),
        b(inputs, "arenaDeath"),
        b(inputs, "duel"),
        b(inputs, "siegeTown"),
    ) else {
        return Outcome::Unsupported("restart.location_flags: incomplete inputs".into());
    };
    let Ok(location) = i32::try_from(loc_i) else {
        return Outcome::Unsupported("restart.location_flags: location out of i32".into());
    };
    let out = resolve_restart_location(location, siege, hall, castle, hq, arena_death, duel, siege_town);
    let actual = if out.accepted {
        json!({
            "accepted": true,
            "destination": out.destination,
            "reason": out.reason,
            "followCompanions": out.follow_companions,
            "dieFlags": {
                "clanHall": out.die_clan_hall,
                "castle": out.die_castle,
                "headquarters": out.die_headquarters,
            },
            "releaseArena": out.release_arena,
        })
    } else {
        json!({
            "accepted": false,
            "action": out.action,
        })
    };
    let mut diffs = Vec::new();
    cmp_value("out", expected, &actual, &mut diffs);
    finish(diffs)
}

fn spawn_day_night_period(vector: &Value) -> Outcome {
    use l2_world_data::spawn::{
        advance_period_revision, is_night_game_minute, is_spawn_period_active,
    };
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("spawn.day_night_period: empty expected".to_string());
    }
    if inputs.get("source").is_some() {
        if s(inputs, "source") != Some("data/Npcs/Spawns/*.json") {
            return Outcome::Unsupported(
                "spawn.day_night_period: unrecognized source audit".into(),
            );
        }
        let audit = match spawn_catalogue_audit() {
            Ok(v) => v,
            Err(err) => return Outcome::Unsupported(format!("spawn.day_night_period: {err}")),
        };
        return finish_actual(expected, audit);
    }
    let actual = if let (Some(period), Some(mode)) = (s(inputs, "period"), s(inputs, "mode")) {
        let Some(active) = is_spawn_period_active(period, mode) else {
            return Outcome::Unsupported("spawn.day_night_period: unknown period/mode".into());
        };
        json!({ "active": active })
    } else if let Some(gm) = i(inputs, "gameMinute") {
        if gm < 0 || gm >= 1440 {
            return Outcome::Unsupported("spawn.day_night_period: gameMinute out of range".into());
        }
        json!({ "isNight": is_night_game_minute(gm) })
    } else if let (Some(old_rev), Some(changed)) = (i(inputs, "oldRevision"), b(inputs, "changed")) {
        let (new_rev, stale_skipped) = advance_period_revision(old_rev, changed);
        json!({ "newRevision": new_rev, "staleRespawnSkipped": stale_skipped })
    } else {
        return Outcome::Unsupported("spawn.day_night_period: unrecognized shape".into());
    };
    let mut diffs = Vec::new();
    cmp_value("out", expected, &actual, &mut diffs);
    finish(diffs)
}

fn spawn_corpse_decay(vector: &Value) -> Outcome {
    use l2_world_data::spawn::{
        compute_npc_death_deadlines, decay_failure_policy, effective_corpse_time_ms,
        DECAY_RETRY_DELAY_MS, MAX_DECAY_FAILURES,
    };
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if inputs.get("source").is_some() {
        let short = compute_npc_death_deadlines(10_000, 500, false, 60_000);
        let long = compute_npc_death_deadlines(10_000, 60_000, true, 60_000);
        let respawn_independent =
            short.decay_at_ms != long.decay_at_ms && short.respawn_at_ms == long.respawn_at_ms;
        let actual = json!({
            "retryDelayMs": DECAY_RETRY_DELAY_MS,
            "maxDecayFailures": MAX_DECAY_FAILURES,
            "respawnIndependentOfDecay": respawn_independent,
        });
        return finish_actual(expected, &actual);
    }
    let actual = if let (Some(tpl_i), Some(sweepable)) = (i(inputs, "templateMs"), b(inputs, "sweepable")) {
        let Ok(template_ms) = u64::try_from(tpl_i) else {
            return Outcome::Unsupported("spawn.corpse_decay: templateMs out of u64".into());
        };
        json!({ "corpseTimeMs": effective_corpse_time_ms(template_ms, sweepable) })
    } else if let Some(failures) = i(inputs, "failures") {
        if failures < 0 {
            return Outcome::Unsupported("spawn.corpse_decay: negative failures".into());
        }
        let (action, retry_delay_ms) = decay_failure_policy(failures);
        json!({ "action": action, "retryDelayMs": retry_delay_ms })
    } else {
        return Outcome::Unsupported("spawn.corpse_decay: unrecognized shape".into());
    };
    let mut diffs = Vec::new();
    cmp_value("out", expected, &actual, &mut diffs);
    finish(diffs)
}

fn spawn_respawn_delay(vector: &Value) -> Outcome {
    use l2_world_data::spawn::compute_respawn_delay_ms;
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let (Some(respawn_sec), Some(bias_sec), Some(random_01)) = (
        f(inputs, "respawnSec"),
        f(inputs, "biasSec"),
        f(inputs, "random"),
    ) else {
        return Outcome::Unsupported("spawn.respawn_delay: missing respawnSec/biasSec/random".into());
    };
    if !respawn_sec.is_finite()
        || !bias_sec.is_finite()
        || bias_sec < 0.0
        || !random_01.is_finite()
        || !(0.0..=1.0).contains(&random_01)
    {
        return Outcome::Unsupported(
            "spawn.respawn_delay: out-of-range or non-finite input".into(),
        );
    }
    let (delay_ms, should_respawn) = compute_respawn_delay_ms(respawn_sec, bias_sec, random_01);
    let actual = json!({
        "delayMs": delay_ms,
        "shouldRespawn": should_respawn,
    });
    let mut diffs = Vec::new();
    cmp_value("out", expected, &actual, &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// restart.town_destination / restart.chaotic_point / restart.revive_state
// ---------------------------------------------------------------------------

fn opt_i32(v: &Value, key: &str) -> Option<i32> {
    let n = i(v, key)?;
    i32::try_from(n).ok()
}

fn opt_u64(v: &Value, key: &str) -> Option<u64> {
    let n = i(v, key)?;
    u64::try_from(n).ok()
}

fn restart_lookup_outcome(vector: &Value, rule: &str) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let (Some(loc_x), Some(loc_y), Some(karma), Some(roll)) = (
        opt_i32(inputs, "locX"),
        opt_i32(inputs, "locY"),
        opt_i32(inputs, "karma"),
        f(inputs, "roll"),
    ) else {
        return Outcome::Unsupported(format!("{rule}: missing locX/locY/karma/roll"));
    };
    let loc_z = match inputs.get("locZ") {
        Some(Value::Null) | None => None,
        Some(_) => match opt_i32(inputs, "locZ") {
            Some(z) => Some(z),
            None => return Outcome::Unsupported(format!("{rule}: invalid locZ")),
        },
    };
    let dest = l2_world_data::restart::restart_coords(loc_x, loc_y, loc_z, karma, roll);
    let regional_group = l2_world_data::restart::region_group(loc_x, loc_y, loc_z);
    let town_key = match regional_group {
        Some(group) => match l2_world_data::restart::town(group) {
            Some(t) => t.key,
            None => group,
        },
        None => l2_world_data::restart::closest_town(loc_x, loc_y, loc_z).key,
    };
    let needs_roll = l2_world_data::restart::restart_needs_roll(loc_x, loc_y, loc_z, karma);
    let actual = json!({
        "locX": dest.loc_x,
        "locY": dest.loc_y,
        "locZ": dest.loc_z,
        "regionalGroup": regional_group,
        "townKey": town_key,
        "needsRoll": needs_roll,
    });
    finish_actual(expected, &actual)
}

fn restart_town_destination(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if inputs.get("source").is_some() {
        let mut towns_map = serde_json::Map::new();
        for t in l2_world_data::restart::towns() {
            let mut obj = serde_json::Map::new();
            obj.insert("name".to_string(), json!(t.name));
            obj.insert("locX".to_string(), json!(t.loc_x));
            obj.insert("locY".to_string(), json!(t.loc_y));
            obj.insert("locZ".to_string(), json!(t.loc_z));
            if let Some(rt) = t.respawn_town {
                obj.insert("respawnTown".to_string(), json!(rt));
            }
            towns_map.insert(t.key.to_string(), Value::Object(obj));
        }
        let mut cells_map = serde_json::Map::new();
        let mut groups_map = serde_json::Map::new();
        for g in l2_world_data::restart::region_groups() {
            let mut cell_list = Vec::with_capacity(g.cells.len());
            for c in g.cells {
                cells_map.insert((*c).to_string(), json!(g.group));
                cell_list.push(json!(c));
            }
            groups_map.insert(g.group.to_string(), Value::Array(cell_list));
        }
        let respawn_zones: Vec<Value> = l2_world_data::restart::respawn_zones()
            .iter()
            .map(|z| {
                let pts: Vec<Value> = z.points.iter().map(|(x, y)| json!([x, y])).collect();
                json!({ "group": z.group, "points": pts })
            })
            .collect();
        let dungeon_overrides: Vec<Value> = l2_world_data::restart::dungeon_overrides()
            .iter()
            .map(|d| json!({ "cell": d.cell, "belowZ": d.below_z, "group": d.group }))
            .collect();
        let cell_count = cells_map.len();
        let actual = json!({
            "towns": Value::Object(towns_map),
            "cells": Value::Object(cells_map),
            "regionGroups": Value::Object(groups_map),
            "respawnZones": respawn_zones,
            "dungeonOverrides": dungeon_overrides,
            "gatekeeperOffset": {
                "locX": l2_world_data::restart::GATEKEEPER_RESPAWN_OFFSET_X,
                "locY": l2_world_data::restart::GATEKEEPER_RESPAWN_OFFSET_Y,
            },
            "counts": {
                "towns": l2_world_data::restart::towns().len(),
                "cells": cell_count,
                "groups": l2_world_data::restart::region_groups().len(),
                "respawnZones": l2_world_data::restart::respawn_zones().len(),
                "dungeonOverrides": l2_world_data::restart::dungeon_overrides().len(),
            },
        });
        let mut diffs = Vec::new();
        for key in [
            "towns",
            "cells",
            "regionGroups",
            "respawnZones",
            "dungeonOverrides",
            "gatekeeperOffset",
            "counts",
        ] {
            if let Some(ev) = expected.get(key) {
                match actual.get(key) {
                    Some(av) => cmp_value(&format!("out.{key}"), ev, av, &mut diffs),
                    None => diffs.push(format!("out.{key}: missing in actual")),
                }
            }
        }
        return finish(diffs);
    }
    restart_lookup_outcome(vector, "restart.town_destination")
}

fn restart_chaotic_point(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if let Some(group) = s(inputs, "group") {
        let Some(pts) = l2_world_data::restart::chaotic_respawn_points(group) else {
            return Outcome::Fail(format!("unknown chaotic respawn group: {group}"));
        };
        let points_json: Vec<Value> = pts.iter().map(|(x, y, z)| json!([x, y, z])).collect();
        let actual = json!({
            "points": points_json,
            "count": pts.len(),
        });
        return finish_actual(expected, &actual);
    }
    restart_lookup_outcome(vector, "restart.chaotic_point")
}

fn restart_revive_state(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let Some(max_hp) = f(inputs, "maxHp") else {
        return Outcome::Unsupported("restart.revive_state: missing maxHp".to_string());
    };
    let hp = l2_world_data::restart::respawn_hp(max_hp);
    let mut diffs = Vec::new();
    let mut checked = false;
    if let Some(exp_hp) = i(expected, "hp") {
        checked = true;
        cmp_i("hp", exp_hp, i64::from(hp), &mut diffs);
    }
    if let Some(exp_sa) = i(expected, "socialActionId") {
        checked = true;
        cmp_i(
            "socialActionId",
            exp_sa,
            i64::from(l2_world_data::restart::REVIVE_SOCIAL_ACTION_ID),
            &mut diffs,
        );
    }
    if !checked {
        return Outcome::Unsupported(
            "restart.revive_state: no hp/socialActionId expected field".to_string(),
        );
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// movement.validate_position / movement.fall_damage / movement.underground_snap
// ---------------------------------------------------------------------------

fn coords_from(v: &Value, key: &str) -> Option<l2_world_data::movement::Coords> {
    let obj = v.get(key)?;
    Some((opt_i32(obj, "x")?, opt_i32(obj, "y")?, opt_i32(obj, "z")?))
}

fn movement_validate_position(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let (Some(from), Some(to), Some(now_ms), Some(g)) = (
        coords_from(inputs, "from"),
        coords_from(inputs, "to"),
        opt_u64(inputs, "nowMs"),
        inputs.get("gates"),
    ) else {
        return Outcome::Unsupported(
            "movement.validate_position: missing from/to/nowMs/gates".to_string(),
        );
    };
    let (
        Some(teleport_pending),
        Some(dead),
        Some(fake_dead),
        Some(effects_can_move),
        Some(seated),
        Some(private_store),
        Some(weight_penalty_immobile),
        Some(falling_until_ms),
        Some(flying),
    ) = (
        b(g, "teleportPending"),
        b(g, "dead"),
        b(g, "fakeDead"),
        b(g, "effectsCanMove"),
        b(g, "seated"),
        b(g, "privateStore"),
        b(g, "weightPenaltyImmobile"),
        opt_u64(g, "fallingUntilMs"),
        b(g, "flying"),
    ) else {
        return Outcome::Unsupported("movement.validate_position: incomplete gates".to_string());
    };
    let gates = l2_world_data::movement::ValidatePositionGates {
        teleport_pending,
        dead,
        fake_dead,
        effects_can_move,
        seated,
        private_store,
        weight_penalty_immobile,
        falling_until_ms,
        flying,
    };
    let outcome = l2_world_data::movement::validate_position_decision(&gates, from, to, now_ms);
    let send_stop = matches!(
        outcome,
        l2_world_data::movement::ValidatePositionDecision::Immobile { send_stop: true }
    );
    finish_actual(
        expected,
        &json!({
            "decision": outcome.as_str(),
            "sendStop": send_stop,
        }),
    )
}

fn movement_fall_damage(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let (
        Some(previous_z),
        Some(next_z),
        Some(max_hp),
        Some(current_hp),
        Some(fall_add),
        Some(fall_mul),
        Some(has_geodata),
        Some(dead),
        Some(flying),
        Some(falling_until_ms),
        Some(now_ms),
    ) = (
        opt_i32(inputs, "previousZ"),
        opt_i32(inputs, "nextZ"),
        f(inputs, "maxHp"),
        f(inputs, "currentHp"),
        f(inputs, "fallAdd"),
        f(inputs, "fallMul"),
        b(inputs, "hasGeodata"),
        b(inputs, "dead"),
        b(inputs, "flying"),
        opt_u64(inputs, "fallingUntilMs"),
        opt_u64(inputs, "nowMs"),
    ) else {
        return Outcome::Unsupported("movement.fall_damage: incomplete inputs".to_string());
    };
    let fi = l2_world_data::movement::FallInput {
        previous_z,
        next_z,
        max_hp,
        current_hp,
        fall_add,
        fall_mul,
        has_geodata,
        dead,
        flying,
        falling_until_ms,
        now_ms,
    };
    let out = l2_world_data::movement::evaluate_fall(&fi);
    let actual = match out {
        l2_world_data::movement::FallOutcome::Inactive => json!({
            "outcome": "inactive",
            "damage": 0,
            "hpAfter": current_hp,
            "systemMessage296": false,
            "cooldownUntilMs": Value::Null,
        }),
        l2_world_data::movement::FallOutcome::Cooldown => json!({
            "outcome": "cooldown",
            "damage": 0,
            "hpAfter": current_hp,
            "systemMessage296": false,
            "cooldownUntilMs": Value::Null,
        }),
        l2_world_data::movement::FallOutcome::Fall {
            damage,
            hp_after,
            system_message_296,
            cooldown_until_ms,
        } => json!({
            "outcome": "fall",
            "damage": damage,
            "hpAfter": hp_after,
            "systemMessage296": system_message_296,
            "cooldownUntilMs": cooldown_until_ms,
        }),
    };
    finish_actual(expected, &actual)
}

fn movement_underground_snap(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if let Some(cond) = inputs.get("conditions") {
        let (
            Some(flying),
            Some(state_water),
            Some(has_boat),
            Some(vehicle_id),
            Some(has_geodata),
            Some(in_water_zone),
        ) = (
            b(cond, "flying"),
            b(cond, "stateWater"),
            b(cond, "hasBoat"),
            opt_i32(cond, "vehicleId"),
            b(cond, "hasGeodata"),
            b(cond, "inWaterZone"),
        ) else {
            return Outcome::Unsupported(
                "movement.underground_snap: incomplete conditions".to_string(),
            );
        };
        let can_check = l2_world_data::movement::can_check_underground(
            flying,
            state_water,
            has_boat,
            vehicle_id,
            has_geodata,
            in_water_zone,
        );
        return finish_actual(expected, &json!({ "canCheck": can_check }));
    }
    let (
        Some(can_check),
        Some(previous_z),
        Some(target_z),
        Some(floor_z),
        Some(movement_admitted),
        Some(apply_fall_damage),
        Some(max_hp),
        Some(current_hp),
        Some(now_ms),
    ) = (
        b(inputs, "canCheck"),
        opt_i32(inputs, "previousZ"),
        opt_i32(inputs, "targetZ"),
        opt_i32(inputs, "floorZ"),
        b(inputs, "movementAdmitted"),
        b(inputs, "applyFallDamage"),
        f(inputs, "maxHp"),
        f(inputs, "currentHp"),
        opt_u64(inputs, "nowMs"),
    ) else {
        return Outcome::Unsupported("movement.underground_snap: incomplete inputs".to_string());
    };
    let snap = l2_world_data::movement::underground_snap(
        can_check,
        previous_z,
        target_z,
        floor_z,
        movement_admitted,
    );
    let fall_json = match snap {
        l2_world_data::movement::UndergroundSnapOutcome::Snapped { corrected_z }
            if apply_fall_damage =>
        {
            let fi = l2_world_data::movement::FallInput {
                previous_z,
                next_z: corrected_z,
                max_hp,
                current_hp,
                fall_add: 0.0,
                fall_mul: 1.0,
                has_geodata: true,
                dead: false,
                flying: false,
                falling_until_ms: 0,
                now_ms,
            };
            match l2_world_data::movement::evaluate_fall(&fi) {
                l2_world_data::movement::FallOutcome::Inactive => json!({
                    "outcome": "inactive",
                    "damage": 0,
                    "hpAfter": current_hp,
                    "systemMessage296": false,
                    "cooldownUntilMs": Value::Null,
                }),
                l2_world_data::movement::FallOutcome::Cooldown => json!({
                    "outcome": "cooldown",
                    "damage": 0,
                    "hpAfter": current_hp,
                    "systemMessage296": false,
                    "cooldownUntilMs": 0,
                }),
                l2_world_data::movement::FallOutcome::Fall {
                    damage,
                    hp_after,
                    system_message_296,
                    cooldown_until_ms,
                } => json!({
                    "outcome": "fall",
                    "damage": damage,
                    "hpAfter": hp_after,
                    "systemMessage296": system_message_296,
                    "cooldownUntilMs": cooldown_until_ms,
                }),
            }
        }
        _ => Value::Null,
    };
    finish_actual(
        expected,
        &json!({
            "outcome": snap.as_str(),
            "correctedZ": snap.corrected_z(),
            "fall": fall_json,
        }),
    )
}

fn movement_heading(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("movement.heading: empty expected object".to_string());
    }
    let (Some(dx), Some(dy), Some(fallback)) = (
        f(inputs, "dx"),
        f(inputs, "dy"),
        opt_i32(inputs, "fallback"),
    ) else {
        return Outcome::Unsupported("movement.heading: missing dx/dy/fallback".to_string());
    };
    let heading = l2_world_data::movement::compute_l2_heading(dx, dy, fallback);
    finish_actual(expected, &json!({ "heading": heading }))
}

fn movement_stop_move(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("movement.stop_move: empty expected object".to_string());
    }
    let (Some(from), Some(reported)) = (
        coords_from(inputs, "from"),
        coords_from(inputs, "reported"),
    ) else {
        return Outcome::Unsupported("movement.stop_move: missing from/reported".to_string());
    };
    let (accepted, dist_sq) = l2_world_data::movement::stop_move_tolerance_check(from, reported);
    finish_actual(
        expected,
        &json!({
            "jsServerUpdatesPosition": l2_world_data::movement::JS_STOP_MOVE_UPDATES_POSITION,
            "nativeAcceptsWithin512": accepted,
            "distSq": dist_sq,
        }),
    )
}

// ---------------------------------------------------------------------------
// aggro.town_guard (shared with d5::karma.guard_engagement)
// ---------------------------------------------------------------------------

fn opt_str_strict<'a>(obj: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(v)) => Ok(Some(v.as_str())),
        Some(other) => Err(format!("expected string or null for '{key}', got {other}")),
    }
}

fn opt_bool_strict(obj: &Value, key: &str, default: bool) -> Result<bool, String> {
    match obj.get(key) {
        None => Ok(default),
        Some(Value::Bool(v)) => Ok(*v),
        Some(other) => Err(format!("expected bool for '{key}', got {other}")),
    }
}

fn opt_f64_strict(obj: &Value, key: &str) -> Result<Option<f64>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_f64()
            .filter(|v| v.is_finite())
            .map(Some)
            .ok_or_else(|| format!("non-finite number for '{key}'")),
        Some(other) => Err(format!("expected number or null for '{key}', got {other}")),
    }
}

pub(crate) fn aggro_town_guard(vector: &Value) -> Outcome {
    use l2_hot_world_core::{evaluate_town_guard_engage, is_town_guard, TownGuardEngageInput};
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("aggro.town_guard: empty expected object".to_string());
    }
    let (Some(kind), Some(name)) = (s(inputs, "kind"), s(inputs, "name")) else {
        return Outcome::Unsupported("aggro.town_guard: missing kind/name".to_string());
    };
    let siege_type = match opt_str_strict(inputs, "siegeType") {
        Ok(v) => v,
        Err(msg) => return Outcome::Unsupported(format!("aggro.town_guard: {msg}")),
    };
    if expected.get("canEngage").is_some() || inputs.get("karma").is_some() {
        let (Some(karma_i64), Some(dist), Some(dead), Some(in_combat), Some(los)) = (
            i(inputs, "karma"),
            f(inputs, "dist"),
            b(inputs, "dead"),
            b(inputs, "inCombat"),
            b(inputs, "los"),
        ) else {
            return Outcome::Unsupported(
                "aggro.town_guard: missing engagement inputs".to_string(),
            );
        };
        let Ok(karma) = i32::try_from(karma_i64) else {
            return Outcome::Unsupported("aggro.town_guard: karma out of i32 range".to_string());
        };
        if !dist.is_finite() || dist < 0.0 {
            return Outcome::Unsupported("aggro.town_guard: invalid dist".to_string());
        }
        if let Err(msg) = opt_f64_strict(inputs, "dz") {
            return Outcome::Unsupported(format!("aggro.town_guard: {msg}"));
        }
        let outcome = evaluate_town_guard_engage(&TownGuardEngageInput {
            kind,
            name,
            siege_type,
            karma,
            dist_sq: dist * dist,
            dead,
            in_combat,
            los,
        });
        return finish_actual(
            expected,
            &json!({
                "isTownGuard": outcome.is_town_guard,
                "canEngage": outcome.can_engage,
            }),
        );
    }
    finish_actual(
        expected,
        &json!({ "isTownGuard": is_town_guard(kind, name, siege_type) }),
    )
}

// ---------------------------------------------------------------------------
// aggro.target_validity
// ---------------------------------------------------------------------------

fn aggro_target_validity(vector: &Value) -> Outcome {
    use l2_hot_world_core::{
        evaluate_aggro_target_validity, AggroTargetClass, AggroTargetState,
        AggroTargetValidityInput,
    };
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("aggro.target_validity: empty expected object".to_string());
    }
    let Some(class_str) = s(inputs, "targetClass") else {
        return Outcome::Unsupported("aggro.target_validity: missing targetClass".to_string());
    };
    let target_class = match class_str {
        "player" => AggroTargetClass::Player,
        "hot_bot" => AggroTargetClass::HotBot,
        "summon" => AggroTargetClass::Summon,
        "npc" => AggroTargetClass::Npc,
        "confusion_npc" => AggroTargetClass::ConfusionNpc,
        "flag" => AggroTargetClass::Flag,
        other => {
            return Outcome::Unsupported(format!(
                "aggro.target_validity: unknown targetClass '{other}'"
            ));
        }
    };
    let Some(state_str) = s(inputs, "state") else {
        return Outcome::Unsupported("aggro.target_validity: missing state".to_string());
    };
    let state = match state_str {
        "alive" => AggroTargetState::Alive,
        "dead" => AggroTargetState::Dead,
        "fake_dead" => AggroTargetState::FakeDead,
        "offline" => AggroTargetState::Offline,
        "stale" => AggroTargetState::Stale,
        other => {
            return Outcome::Unsupported(format!(
                "aggro.target_validity: unknown state '{other}'"
            ));
        }
    };
    let (
        Some(is_self),
        Some(siege_guard),
        Some(can_guard_attack),
        Some(passive_grand_boss),
        Some(non_guard_siege_type),
    ) = (
        b(inputs, "self"),
        b(inputs, "siegeGuard"),
        b(inputs, "canGuardAttack"),
        b(inputs, "passiveGrandBoss"),
        b(inputs, "nonGuardSiegeType"),
    ) else {
        return Outcome::Unsupported("aggro.target_validity: missing boolean inputs".to_string());
    };
    let out = evaluate_aggro_target_validity(&AggroTargetValidityInput {
        target_class,
        state,
        is_self,
        siege_guard,
        can_guard_attack,
        passive_grand_boss,
        non_guard_siege_type,
    });
    finish_actual(
        expected,
        &json!({
            "valid": out.valid,
            "canEngage": out.can_engage,
            "reason": out.reason,
        }),
    )
}

// ---------------------------------------------------------------------------
// aggro.social_assist
// ---------------------------------------------------------------------------

fn aggro_social_assist(vector: &Value) -> Outcome {
    use l2_hot_world_core::{can_social_assist, SocialAssistInput};
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("aggro.social_assist: empty expected object".to_string());
    }
    let (
        Some(helper_id),
        Some(attacked_id),
        Some(helper_is_attacked),
        Some(helper_attackable),
        Some(helper_dead),
        Some(helper_in_combat),
        Some(script_call),
        Some(helper_clan),
        Some(attacked_clan),
        Some(helper_dest_id),
        Some(attacker_id),
        Some(hx),
        Some(hy),
        Some(hz),
        Some(ax),
        Some(ay),
        Some(az),
        Some(radius),
        Some(los),
    ) = (
        i(inputs, "helperId"),
        i(inputs, "attackedId"),
        b(inputs, "helperIsAttacked"),
        b(inputs, "helperAttackable"),
        b(inputs, "helperDead"),
        b(inputs, "helperInCombat"),
        b(inputs, "scriptCall"),
        s(inputs, "helperClan"),
        s(inputs, "attackedClan"),
        i(inputs, "helperDestId"),
        i(inputs, "attackerId"),
        f(inputs, "helperX"),
        f(inputs, "helperY"),
        f(inputs, "helperZ"),
        f(inputs, "attackedX"),
        f(inputs, "attackedY"),
        f(inputs, "attackedZ"),
        f(inputs, "radius"),
        b(inputs, "los"),
    ) else {
        return Outcome::Unsupported("aggro.social_assist: missing or mistyped inputs".to_string());
    };
    let assist = can_social_assist(&SocialAssistInput {
        helper_id,
        attacked_id,
        helper_is_attacked,
        helper_attackable,
        helper_dead,
        helper_in_combat,
        script_call,
        helper_clan,
        attacked_clan,
        helper_dest_id,
        attacker_id,
        dx: hx - ax,
        dy: hy - ay,
        dz: hz - az,
        radius,
        los,
    });
    finish_actual(expected, &json!({ "assist": assist }))
}

// ---------------------------------------------------------------------------
// targeting.player_select_attack
// ---------------------------------------------------------------------------

fn targeting_player_select_attack(vector: &Value) -> Outcome {
    use l2_hot_world_core::{
        evaluate_attack_request, evaluate_player_click, AttackRequestGate, PlayerClickTarget,
    };
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported(
            "targeting.player_select_attack: empty expected object".to_string(),
        );
    }
    if let Some(req_val) = inputs.get("request") {
        let Some(req) = req_val.as_str() else {
            return Outcome::Unsupported(
                "targeting.player_select_attack: request must be string".to_string(),
            );
        };
        if req != "attack" {
            return Outcome::Unsupported(format!(
                "targeting.player_select_attack: unknown request '{req}'"
            ));
        }
        let target_dead = match opt_bool_strict(inputs, "targetDead", false) {
            Ok(v) => v,
            Err(msg) => {
                return Outcome::Unsupported(format!("targeting.player_select_attack: {msg}"))
            }
        };
        let can_attack = match opt_bool_strict(inputs, "canAttack", true) {
            Ok(v) => v,
            Err(msg) => {
                return Outcome::Unsupported(format!("targeting.player_select_attack: {msg}"))
            }
        };
        let blocked = match opt_bool_strict(inputs, "blocked", false) {
            Ok(v) => v,
            Err(msg) => {
                return Outcome::Unsupported(format!("targeting.player_select_attack: {msg}"))
            }
        };
        let rooted = match opt_bool_strict(inputs, "rooted", false) {
            Ok(v) => v,
            Err(msg) => {
                return Outcome::Unsupported(format!("targeting.player_select_attack: {msg}"))
            }
        };
        let in_range = match opt_bool_strict(inputs, "inRange", true) {
            Ok(v) => v,
            Err(msg) => {
                return Outcome::Unsupported(format!("targeting.player_select_attack: {msg}"))
            }
        };
        let same_melee_target = match opt_bool_strict(inputs, "sameMeleeTarget", false) {
            Ok(v) => v,
            Err(msg) => {
                return Outcome::Unsupported(format!("targeting.player_select_attack: {msg}"))
            }
        };
        let decision = evaluate_attack_request(&AttackRequestGate {
            target_dead,
            can_attack,
            blocked,
            rooted,
            in_range,
            same_melee_target,
        });
        return finish_actual(expected, &json!({ "action": decision.as_str() }));
    }

    let Some(clicks_u64) = u(inputs, "clickCount") else {
        return Outcome::Unsupported(
            "targeting.player_select_attack: missing clickCount".to_string(),
        );
    };
    let Ok(click_count) = u32::try_from(clicks_u64) else {
        return Outcome::Unsupported(
            "targeting.player_select_attack: clickCount out of u32 range".to_string(),
        );
    };
    let Some(class_str) = s(inputs, "targetClass") else {
        return Outcome::Unsupported(
            "targeting.player_select_attack: missing targetClass".to_string(),
        );
    };
    let target = match class_str {
        "npc" => PlayerClickTarget::Npc,
        "player" => PlayerClickTarget::Player,
        "bot" => PlayerClickTarget::Bot,
        "peddler" => PlayerClickTarget::Peddler,
        "item" => PlayerClickTarget::Item,
        "merchant" => PlayerClickTarget::Merchant,
        "unknown" => PlayerClickTarget::Unknown,
        other => {
            return Outcome::Unsupported(format!(
                "targeting.player_select_attack: unknown targetClass '{other}'"
            ));
        }
    };
    let same_target = match opt_bool_strict(inputs, "sameTarget", false) {
        Ok(v) => v,
        Err(msg) => return Outcome::Unsupported(format!("targeting.player_select_attack: {msg}")),
    };
    let distance = match opt_f64_strict(inputs, "distance") {
        Ok(v) => v,
        Err(msg) => return Outcome::Unsupported(format!("targeting.player_select_attack: {msg}")),
    };
    let action = evaluate_player_click(click_count, target, same_target, distance);
    let mut actual = json!({ "action": action.as_str() });
    if expected.get("packets").is_some() {
        let Some(packets) = action.packets() else {
            return Outcome::Unsupported(format!(
                "targeting.player_select_attack: action '{}' has no packet list",
                action.as_str()
            ));
        };
        actual["packets"] = json!(packets);
    }
    finish_actual(expected, &actual)
}

// ---------------------------------------------------------------------------
// Shared real-data caches for D4 spawn / water / grand-boss audits
// ---------------------------------------------------------------------------

fn d4_repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn spawn_catalogue_audit() -> Result<&'static Value, String> {
    static CACHE: OnceLock<Result<Value, String>> = OnceLock::new();
    let res = CACHE.get_or_init(|| {
        let dir = d4_repo_root().join("data/Npcs/Spawns");
        let entries = std::fs::read_dir(&dir)
            .map_err(|err| format!("cannot read data/Npcs/Spawns: {err}"))?;
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|err| format!("read_dir entry: {err}"))?;
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if name.ends_with(".json") && !name.starts_with('.') {
                names.push(name);
            }
        }
        names.sort();
        let (mut files, mut areas, mut defs, mut instances) = (0u64, 0u64, 0u64, 0u64);
        let (mut night_defs, mut day_defs, mut always_defs) = (0u64, 0u64, 0u64);
        let (mut night_inst, mut day_inst) = (0u64, 0u64);
        for name in names {
            let text = std::fs::read_to_string(dir.join(&name))
                .map_err(|err| format!("cannot read {name}: {err}"))?;
            let doc: Value = serde_json::from_str(&text)
                .map_err(|err| format!("invalid JSON in {name}: {err}"))?;
            let Some(rows) = doc.as_array() else {
                continue;
            };
            files += 1;
            for area in rows {
                areas += 1;
                if let Some(spawns) = area.get("spawns").and_then(Value::as_array) {
                    for sp in spawns {
                        defs += 1;
                        let total = match sp.get("total").and_then(Value::as_u64) {
                            Some(t) if t > 0 => t,
                            _ => 1,
                        };
                        match sp.get("period").and_then(Value::as_str) {
                            Some("night") => {
                                night_defs += 1;
                                night_inst += total;
                            }
                            Some("day") => {
                                day_defs += 1;
                                day_inst += total;
                            }
                            _ => always_defs += 1,
                        }
                        instances += total;
                    }
                }
            }
        }
        Ok(json!({
            "files": files,
            "areas": areas,
            "definitions": defs,
            "instances": instances,
            "nightDefinitions": night_defs,
            "dayDefinitions": day_defs,
            "alwaysDefinitions": always_defs,
            "nightInstances": night_inst,
            "dayInstances": day_inst,
        }))
    });
    res.as_ref().map_err(Clone::clone)
}

struct WaterZonesDoc {
    source: String,
    revision: String,
    c4_elevation_adjusted: bool,
    elevation_revision_note: Option<String>,
    zones: Vec<l2_world_data::zones::WaterZone>,
    n_poly_count: u64,
    cuboid_count: u64,
}

fn parse_water_zone(obj: &Value) -> Result<l2_world_data::zones::WaterZone, String> {
    use l2_world_data::zones::{WaterZone, WaterZoneShape};
    let shape = match s(obj, "shape") {
        Some("NPoly") => WaterZoneShape::NPoly,
        Some("Cuboid") => WaterZoneShape::Cuboid,
        other => return Err(format!("invalid water zone shape: {other:?}")),
    };
    let req_i32 = |k: &str| -> Result<i32, String> {
        let v = i(obj, k).ok_or_else(|| format!("missing water zone field '{k}'"))?;
        i32::try_from(v).map_err(|_| format!("water zone field '{k}' out of i32 range"))
    };
    Ok(WaterZone {
        id: req_i32("id")?,
        shape,
        min_x: req_i32("minX")?,
        max_x: req_i32("maxX")?,
        min_y: req_i32("minY")?,
        max_y: req_i32("maxY")?,
        min_z: req_i32("minZ")?,
        max_z: req_i32("maxZ")?,
    })
}

fn water_zones_doc() -> Result<&'static WaterZonesDoc, String> {
    use l2_world_data::zones::WaterZoneShape;
    static CACHE: OnceLock<Result<WaterZonesDoc, String>> = OnceLock::new();
    let res = CACHE.get_or_init(|| {
        let path = d4_repo_root().join("data/World/c4_water_zones.json");
        let text = std::fs::read_to_string(&path)
            .map_err(|err| format!("cannot read c4_water_zones.json: {err}"))?;
        let doc: Value = serde_json::from_str(&text)
            .map_err(|err| format!("invalid c4_water_zones.json: {err}"))?;
        let source = s(&doc, "source")
            .ok_or_else(|| "c4_water_zones.json missing source".to_string())?
            .to_string();
        let revision = s(&doc, "revision")
            .ok_or_else(|| "c4_water_zones.json missing revision".to_string())?
            .to_string();
        let c4_elevation_adjusted = doc
            .get("c4ElevationAdjusted")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let elevation_revision_note = s(&doc, "elevationRevisionNote").map(str::to_string);
        let raw_zones = doc
            .get("zones")
            .and_then(Value::as_array)
            .ok_or_else(|| "c4_water_zones.json missing zones array".to_string())?;
        let mut zones = Vec::with_capacity(raw_zones.len());
        let (mut n_poly_count, mut cuboid_count) = (0u64, 0u64);
        for rz in raw_zones {
            let z = parse_water_zone(rz)?;
            match z.shape {
                WaterZoneShape::NPoly => n_poly_count += 1,
                WaterZoneShape::Cuboid => cuboid_count += 1,
            }
            zones.push(z);
        }
        Ok(WaterZonesDoc {
            source,
            revision,
            c4_elevation_adjusted,
            elevation_revision_note,
            zones,
            n_poly_count,
            cuboid_count,
        })
    });
    res.as_ref().map_err(Clone::clone)
}

pub(crate) fn grand_bosses_doc() -> Result<&'static Value, String> {
    static CACHE: OnceLock<Result<Value, String>> = OnceLock::new();
    let res = CACHE.get_or_init(|| {
        let path = d4_repo_root().join("data/RaidBoss/c4_grand_bosses.json");
        let text = std::fs::read_to_string(&path)
            .map_err(|err| format!("cannot read c4_grand_bosses.json: {err}"))?;
        serde_json::from_str(&text)
            .map_err(|err| format!("invalid c4_grand_bosses.json: {err}"))
    });
    res.as_ref().map_err(Clone::clone)
}

fn req_i32_field(obj: &Value, key: &str, rule: &str) -> Result<i32, Outcome> {
    let Some(v) = i(obj, key) else {
        return Err(Outcome::Unsupported(format!("{rule}: missing {key}")));
    };
    i32::try_from(v).map_err(|_| Outcome::Unsupported(format!("{rule}: {key} out of i32 range")))
}

// ---------------------------------------------------------------------------
// movement.player_destination
// ---------------------------------------------------------------------------

fn movement_player_destination(vector: &Value) -> Outcome {
    use l2_world_data::movement::{resolve_player_move_destination, PlayerMoveDestInput};
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("movement.player_destination: empty expected".to_string());
    }
    let rule = "movement.player_destination";
    let from_x = match req_i32_field(inputs, "fromX", rule) { Ok(v) => v, Err(o) => return o };
    let from_y = match req_i32_field(inputs, "fromY", rule) { Ok(v) => v, Err(o) => return o };
    let from_z = match req_i32_field(inputs, "fromZ", rule) { Ok(v) => v, Err(o) => return o };
    let to_x = match req_i32_field(inputs, "toX", rule) { Ok(v) => v, Err(o) => return o };
    let to_y = match req_i32_field(inputs, "toY", rule) { Ok(v) => v, Err(o) => return o };
    let start_cell_z = match req_i32_field(inputs, "startCellZ", rule) { Ok(v) => v, Err(o) => return o };
    let end_cell_z = match req_i32_field(inputs, "endCellZ", rule) { Ok(v) => v, Err(o) => return o };
    let (Some(dst_z), Some(size)) = (f(inputs, "dstZ"), f(inputs, "size")) else {
        return Outcome::Unsupported(format!("{rule}: missing dstZ/size"));
    };
    if !dst_z.is_finite() || !size.is_finite() {
        return Outcome::Unsupported(format!("{rule}: non-finite dstZ/size"));
    }
    let (
        Some(has_geo_from),
        Some(has_geo_to),
        Some(can_walk_straight),
        Some(flying),
        Some(state_water),
        Some(in_water),
        Some(boat),
    ) = (
        b(inputs, "hasGeoFrom"),
        b(inputs, "hasGeoTo"),
        b(inputs, "canWalkStraight"),
        b(inputs, "flying"),
        b(inputs, "stateWater"),
        b(inputs, "inWater"),
        b(inputs, "boat"),
    ) else {
        return Outcome::Unsupported(format!("{rule}: missing boolean flags"));
    };
    let boat_id = match inputs.get("boatId") {
        Some(Value::Bool(false)) => 0i64,
        Some(Value::Bool(true)) => 1i64,
        Some(Value::Number(n)) => match n.as_i64() {
            Some(v) => v,
            None => return Outcome::Unsupported(format!("{rule}: non-integer boatId")),
        },
        other => return Outcome::Unsupported(format!("{rule}: invalid boatId {other:?}")),
    };
    let (loc_x, loc_y, loc_z) = resolve_player_move_destination(&PlayerMoveDestInput {
        from_x,
        from_y,
        from_z,
        to_x,
        to_y,
        dst_z,
        size,
        has_geo_from,
        has_geo_to,
        start_cell_z,
        end_cell_z,
        can_walk_straight,
        flying,
        state_water,
        in_water,
        boat,
        boat_id,
    });
    finish_actual(
        expected,
        &json!({ "locX": loc_x, "locY": loc_y, "locZ": loc_z }),
    )
}

// ---------------------------------------------------------------------------
// zone.water_underwater
// ---------------------------------------------------------------------------

fn zone_water_underwater(vector: &Value) -> Outcome {
    use l2_world_data::zones::{compute_drowning_params, point_in_water_zones};
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("zone.water_underwater: empty expected".to_string());
    }
    if let Some(src) = s(inputs, "source") {
        if src != "data/World/c4_water_zones.json" {
            return Outcome::Unsupported("zone.water_underwater: unknown source".to_string());
        }
        let doc = match water_zones_doc() {
            Ok(d) => d,
            Err(err) => return Outcome::Unsupported(format!("zone.water_underwater: {err}")),
        };
        let mut actual = json!({
            "zones": doc.zones.len(),
            "nPoly": doc.n_poly_count,
            "cuboid": doc.cuboid_count,
            "source": doc.source,
            "revision": doc.revision,
            "c4ElevationAdjusted": doc.c4_elevation_adjusted,
        });
        if let Some(note) = &doc.elevation_revision_note {
            actual["elevationRevisionNote"] = json!(note);
        }
        return finish_actual(expected, &actual);
    }
    if let Some(zone_val) = inputs.get("zone") {
        let sample = match parse_water_zone(zone_val) {
            Ok(z) => z,
            Err(err) => return Outcome::Unsupported(format!("zone.water_underwater: {err}")),
        };
        let x = match req_i32_field(inputs, "x", "zone.water_underwater") { Ok(v) => v, Err(o) => return o };
        let y = match req_i32_field(inputs, "y", "zone.water_underwater") { Ok(v) => v, Err(o) => return o };
        let z = match req_i32_field(inputs, "z", "zone.water_underwater") { Ok(v) => v, Err(o) => return o };
        let doc = match water_zones_doc() {
            Ok(d) => d,
            Err(err) => return Outcome::Unsupported(format!("zone.water_underwater: {err}")),
        };
        if !doc.zones.contains(&sample) {
            return Outcome::Unsupported(format!(
                "zone.water_underwater: zone id {} not found matching dataset",
                sample.id
            ));
        }
        let inside = point_in_water_zones(&doc.zones, x, y, z);
        return finish_actual(expected, &json!({ "inWaterZone": inside }));
    }
    if let (Some(max_hp), Some(breath_mul), Some(breath_add)) = (
        f(inputs, "maxHp"),
        f(inputs, "breathMul"),
        f(inputs, "breathAdd"),
    ) {
        if !max_hp.is_finite() || !breath_mul.is_finite() || !breath_add.is_finite() {
            return Outcome::Unsupported("zone.water_underwater: non-finite drowning input".into());
        }
        let out = compute_drowning_params(max_hp, breath_mul, breath_add);
        return finish_actual(
            expected,
            &json!({
                "durationMs": out.duration_ms,
                "tickDamageRaw": out.tick_damage_raw,
                "consoleDamage": out.console_damage,
                "tickMs": out.tick_ms,
            }),
        );
    }
    Outcome::Unsupported("zone.water_underwater: unrecognized shape".to_string())
}

// ---------------------------------------------------------------------------
// spawn.territory_point
// ---------------------------------------------------------------------------

fn spawn_territory_point(vector: &Value) -> Outcome {
    use l2_world_data::spawn::{
        orfen_spawn_coord_index, resolve_explicit_spawn_head, resolve_territory_spawn_z,
        select_explicit_spawn_coord_index, ORFEN_SELF_ID,
    };
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("spawn.territory_point: empty expected".to_string());
    }
    if let Some(src) = s(inputs, "source") {
        if src != "data/Npcs/Spawns/*.json" {
            return Outcome::Unsupported("spawn.territory_point: unknown source".to_string());
        }
        let audit = match spawn_catalogue_audit() {
            Ok(v) => v,
            Err(err) => return Outcome::Unsupported(format!("spawn.territory_point: {err}")),
        };
        return finish_actual(expected, audit);
    }
    if s(inputs, "mode") == Some("explicit") {
        let (Some(self_id_u64), Some(coords), Some(kind), Some(rand_a), Some(rand_b)) = (
            u(inputs, "selfId"),
            inputs.get("coords").and_then(Value::as_array),
            s(inputs, "kind"),
            f(inputs, "randomA"),
            f(inputs, "randomB"),
        ) else {
            return Outcome::Unsupported("spawn.territory_point: missing explicit inputs".into());
        };
        let Ok(self_id) = u32::try_from(self_id_u64) else {
            return Outcome::Unsupported("spawn.territory_point: selfId out of u32".into());
        };
        if !rand_a.is_finite() || !rand_b.is_finite() {
            return Outcome::Unsupported("spawn.territory_point: non-finite random".into());
        }
        let Some(idx) = select_explicit_spawn_coord_index(self_id, coords.len(), rand_a) else {
            return Outcome::Unsupported("spawn.territory_point: empty coords".into());
        };
        let coord = &coords[idx];
        let Some(cfg_head_i64) = i(coord, "head") else {
            return Outcome::Unsupported("spawn.territory_point: coord missing head".into());
        };
        let Ok(cfg_head) = i32::try_from(cfg_head_i64) else {
            return Outcome::Unsupported("spawn.territory_point: head out of i32".into());
        };
        let head = resolve_explicit_spawn_head(kind, cfg_head, rand_b);
        let total_count = if self_id == ORFEN_SELF_ID {
            3usize
        } else {
            coords.len()
        };
        return finish_actual(
            expected,
            &json!({ "coord": coord, "head": head, "totalCount": total_count }),
        );
    }
    if let (Some(self_id_u64), Some(roll)) = (u(inputs, "selfId"), f(inputs, "roll")) {
        if self_id_u64 != u64::from(ORFEN_SELF_ID) || !roll.is_finite() {
            return Outcome::Unsupported("spawn.territory_point: invalid orfen roll input".into());
        }
        return finish_actual(expected, &json!({ "coordIndex": orfen_spawn_coord_index(roll) }));
    }
    if let Some(bounds) = inputs.get("bounds").and_then(Value::as_array) {
        let Some(first) = bounds.first() else {
            return Outcome::Unsupported("spawn.territory_point: empty bounds".into());
        };
        let max_z = match req_i32_field(first, "maxZ", "spawn.territory_point") { Ok(v) => v, Err(o) => return o };
        let geodata_z = match inputs.get("geodataZ") {
            None | Some(Value::Null) => None,
            Some(Value::Number(n)) => match n.as_i64().and_then(|v| i32::try_from(v).ok()) {
                Some(z) => Some(z),
                None => {
                    return Outcome::Unsupported("spawn.territory_point: invalid geodataZ".into());
                }
            },
            Some(_) => {
                return Outcome::Unsupported("spawn.territory_point: geodataZ must be int or null".into());
            }
        };
        return finish_actual(
            expected,
            &json!({ "z": resolve_territory_spawn_z(max_z, geodata_z) }),
        );
    }
    Outcome::Unsupported("spawn.territory_point: unrecognized shape".to_string())
}

// ---------------------------------------------------------------------------
// spawn.grand_boss_respawn
// ---------------------------------------------------------------------------

fn verify_raid_boss_state_sqlite_roundtrip() -> Result<Vec<String>, String> {
    use l2_server::persistence::WorldStore;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDbCleanup(std::path::PathBuf);
    impl Drop for TempDbCleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
            for suffix in ["-wal", "-shm"] {
                let mut side = self.0.as_os_str().to_os_string();
                side.push(suffix);
                let _ = std::fs::remove_file(std::path::PathBuf::from(side));
            }
        }
    }

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let db_path = std::env::temp_dir().join(format!(
        "l2_conf_raid_boss_state_{}_{}.sqlite",
        std::process::id(),
        nanos
    ));
    let _guard = TempDbCleanup(db_path.clone());
    let deadline_ms = 1_800_000_000_000i64;
    {
        let (store, _) = WorldStore::open(&db_path).map_err(|e| format!("open: {e}"))?;
        store
            .save_raid_boss_respawn(12001, deadline_ms, 1_700_000_000)
            .map_err(|e| format!("save_raid_boss_respawn: {e}"))?;
    }
    {
        let (reopened, _) = WorldStore::open(&db_path).map_err(|e| format!("reopen: {e}"))?;
        let rows = reopened
            .load_raid_boss_respawns()
            .map_err(|e| format!("load_raid_boss_respawns: {e}"))?;
        if rows != vec![(12001, deadline_ms)] {
            return Err(format!("raid_boss_state mismatch after reopen: {rows:?}"));
        }
        reopened
            .delete_raid_boss_respawn(12001)
            .map_err(|e| format!("delete_raid_boss_respawn: {e}"))?;
    }
    let (after_del, _) = WorldStore::open(&db_path).map_err(|e| format!("reopen after delete: {e}"))?;
    let rows_after = after_del
        .load_raid_boss_respawns()
        .map_err(|e| format!("load after delete: {e}"))?;
    if !rows_after.is_empty() {
        return Err(format!("raid_boss_state not empty after delete: {rows_after:?}"));
    }
    Ok(vec![
        "boss_id".to_string(),
        "respawn_at_ms".to_string(),
        "updated_at".to_string(),
    ])
}

fn spawn_grand_boss_respawn(vector: &Value) -> Outcome {
    use l2_world_data::spawn::{
        compute_grand_boss_respawn_delay_ms, grand_boss_respawn_hours, ANTHARAS_SELF_ID,
        BAIUM_SELF_ID, CORE_SELF_ID, ORFEN_SELF_ID, QUEEN_ANT_SELF_ID, VALAKAS_SELF_ID,
        ZAKEN_SELF_ID,
    };
    let Some(inputs) = inputs_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("spawn.grand_boss_respawn: empty expected".to_string());
    }
    if inputs.get("source").is_some() {
        if expected.get("fields").is_some() {
            let fields = match verify_raid_boss_state_sqlite_roundtrip() {
                Ok(cols) => cols,
                Err(err) => {
                    return Outcome::Fail(format!(
                        "spawn.grand_boss_respawn: raid_boss_state SQLite roundtrip failed: {err}"
                    ));
                }
            };
            return finish_actual(
                expected,
                &json!({
                    "fields": fields,
                    "persistsAcrossReopen": true,
                    "deletesOnRespawn": true,
                }),
            );
        }
        let doc = match grand_bosses_doc() {
            Ok(d) => d,
            Err(err) => return Outcome::Unsupported(format!("spawn.grand_boss_respawn: {err}")),
        };
        let mut all_hours = serde_json::Map::new();
        for boss_id in [
            QUEEN_ANT_SELF_ID,
            CORE_SELF_ID,
            ORFEN_SELF_ID,
            ANTHARAS_SELF_ID,
            BAIUM_SELF_ID,
            ZAKEN_SELF_ID,
            VALAKAS_SELF_ID,
        ] {
            if let Some((base, bias)) = grand_boss_respawn_hours(boss_id) {
                all_hours.insert(boss_id.to_string(), json!([base, bias]));
            }
        }
        if grand_boss_respawn_hours(12002).is_some() {
            return Outcome::Fail("non-Grand-Boss 12002 returned Some respawn hours".to_string());
        }
        let actual = json!({
            "respawnHours": doc.get("respawnHours").cloned().unwrap_or(Value::Null),
            "allGrandBossRespawnHours": Value::Object(all_hours),
            "minions": doc.get("minions").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0),
            "ambientSpawns": doc.get("ambientSpawns").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0),
            "locations": doc.get("locations").and_then(Value::as_object).map(|m| m.len()).unwrap_or(0),
            "orfenLair": doc.get("orfenLair").is_some_and(Value::is_object),
            "orfenZonePoints": doc.get("orfenZone").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0),
        });
        return finish_actual(expected, &actual);
    }
    let (Some(npc_id_u64), Some(roll)) = (u(inputs, "npcId"), f(inputs, "roll")) else {
        return Outcome::Unsupported("spawn.grand_boss_respawn: missing npcId/roll".into());
    };
    let Ok(npc_id) = u32::try_from(npc_id_u64) else {
        return Outcome::Unsupported("spawn.grand_boss_respawn: npcId out of u32".into());
    };
    if !roll.is_finite() {
        return Outcome::Unsupported("spawn.grand_boss_respawn: non-finite roll".into());
    }
    let actual = match (
        grand_boss_respawn_hours(npc_id),
        compute_grand_boss_respawn_delay_ms(npc_id, roll),
    ) {
        (Some((base, bias)), Some(delay_ms)) => {
            json!({ "hours": [base, bias], "delayMs": delay_ms })
        }
        _ => json!({ "delayMs": Value::Null, "fallback": "ordinary respawn formula" }),
    };
    finish_actual(expected, &actual)
}

// ---------------------------------------------------------------------------
// spawn.managed_spawns
// ---------------------------------------------------------------------------

fn parse_and_validate_minion_spawn_rows<F>(
    rel: &str,
    raw: &str,
    has_template: F,
) -> Result<(usize, usize), String>
where
    F: Fn(u32) -> bool,
{
    let val: Value = serde_json::from_str(raw).map_err(|e| format!("parse {rel}: {e}"))?;
    let arr = val
        .as_array()
        .ok_or_else(|| format!("{rel}: expected JSON array"))?;
    let mut unique = std::collections::BTreeSet::new();
    let mut seen_pairs = std::collections::BTreeSet::new();
    for (idx, row) in arr.iter().enumerate() {
        let boss_id = row
            .get("bossId")
            .and_then(Value::as_u64)
            .filter(|&id| id > 0)
            .and_then(|id| u32::try_from(id).ok())
            .ok_or_else(|| format!("{rel}[{idx}]: bossId must be a positive u32"))?;
        let minion_id = row
            .get("minionId")
            .and_then(Value::as_u64)
            .filter(|&id| id > 0)
            .and_then(|id| u32::try_from(id).ok())
            .ok_or_else(|| {
                format!("{rel}[{idx}]: minionId must be a positive u32 (bossId={boss_id})")
            })?;
        let min = row
            .get("min")
            .and_then(Value::as_u64)
            .filter(|&n| n >= 1)
            .ok_or_else(|| {
                format!("{rel}[{idx}]: min must be >= 1 (bossId={boss_id}, minionId={minion_id})")
            })?;
        if row.get("max").and_then(Value::as_u64).is_none_or(|n| n < min) {
            return Err(format!(
                "{rel}[{idx}]: max must be >= min ({min}) (bossId={boss_id}, minionId={minion_id})"
            ));
        }
        if !seen_pairs.insert((boss_id, minion_id)) {
            return Err(format!(
                "{rel}[{idx}]: duplicate (bossId={boss_id}, minionId={minion_id}) pair"
            ));
        }
        if !has_template(boss_id) {
            return Err(format!(
                "{rel}[{idx}]: unknown bossId template {boss_id}"
            ));
        }
        if !has_template(minion_id) {
            return Err(format!(
                "{rel}[{idx}]: unknown minionId template {minion_id} (bossId={boss_id})"
            ));
        }
        unique.insert(minion_id);
    }
    Ok((arr.len(), unique.len()))
}

fn read_minion_spawn_rows_and_unique_ids<F>(
    rel: &str,
    has_template: F,
) -> Result<(usize, usize), String>
where
    F: Fn(u32) -> bool,
{
    let path = d4_repo_root().join(rel);
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("read {rel}: {e}"))?;
    parse_and_validate_minion_spawn_rows(rel, &raw, has_template)
}

fn read_json_array_len_and_unique_minion_ids(rel: &str) -> Result<(usize, usize), String> {
    let path = d4_repo_root().join(rel);
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("read {rel}: {e}"))?;
    let val: Value = serde_json::from_str(&raw).map_err(|e| format!("parse {rel}: {e}"))?;
    let arr = val
        .as_array()
        .ok_or_else(|| format!("{rel}: expected JSON array"))?;
    let unique: std::collections::BTreeSet<u64> = arr
        .iter()
        .filter_map(|row| row.get("minionId").and_then(Value::as_u64))
        .collect();
    Ok((arr.len(), unique.len()))
}

fn spawn_managed_spawns(vector: &Value) -> Outcome {
    use l2_world_data::spawn::{is_seal_managed_spawn, SEAL_MANAGED_SPAWN_IDS};
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if inputs.get("source").is_some() {
        let doc = match grand_bosses_doc() {
            Ok(d) => d,
            Err(err) => return Outcome::Unsupported(format!("spawn.managed_spawns: {err}")),
        };
        let world_data = match loaded_world_data() {
            Ok(wd) => wd,
            Err(err) => return Outcome::Unsupported(format!("spawn.managed_spawns: {err}")),
        };
        let (gl_tpl_len, _) = match read_json_array_len_and_unique_minion_ids(
            "data/Npcs/c4_group_leader_minions.json",
        ) {
            Ok(v) => v,
            Err(err) => return Outcome::Unsupported(format!("spawn.managed_spawns: {err}")),
        };
        let (rm_tpl_len, _) = match read_json_array_len_and_unique_minion_ids(
            "data/Npcs/c4_raid_boss_minions.json",
        ) {
            Ok(v) => v,
            Err(err) => return Outcome::Unsupported(format!("spawn.managed_spawns: {err}")),
        };
        let has_template = |id: u32| world_data.npc_templates.contains_key(&id);
        let (gl_rows, gl_unique_minions) = match read_minion_spawn_rows_and_unique_ids(
            "data/Npcs/Minions/c4_group_leaders.json",
            has_template,
        ) {
            Ok(v) => v,
            Err(err) => return Outcome::Unsupported(format!("spawn.managed_spawns: {err}")),
        };
        let (rm_rows, rm_unique_minions) = match read_minion_spawn_rows_and_unique_ids(
            "data/Npcs/Minions/c4_raid_bosses.json",
            has_template,
        ) {
            Ok(v) => v,
            Err(err) => return Outcome::Unsupported(format!("spawn.managed_spawns: {err}")),
        };
        let all_seal_ok = SEAL_MANAGED_SPAWN_IDS.iter().all(|&id| is_seal_managed_spawn(id))
            && !is_seal_managed_spawn(12001);
        let all_seal_loaded = SEAL_MANAGED_SPAWN_IDS
            .iter()
            .all(|&id| world_data.npc_templates.contains_key(&id));
        let file_backed_seal: Vec<u32> = SEAL_MANAGED_SPAWN_IDS
            .iter()
            .copied()
            .filter(|&id| matches!(id, 10283 | 10286 | 8092 | 8126))
            .collect();
        let synth_seal: Vec<u32> = SEAL_MANAGED_SPAWN_IDS
            .iter()
            .copied()
            .filter(|&id| matches!(id, 8093 | 8094 | 8113))
            .collect();
        let actual = json!({
            "grandBossMinions": doc.get("minions").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0),
            "ambientSpawns": doc.get("ambientSpawns").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0),
            "groupLeaderMinionTemplates": gl_tpl_len,
            "groupLeaderSpawnRows": gl_rows,
            "groupLeaderUniqueMinionIds": gl_unique_minions,
            "raidBossMinionTemplates": rm_tpl_len,
            "raidBossSpawnRows": rm_rows,
            "raidBossUniqueMinionIds": rm_unique_minions,
            "sealManagedSpawnIds": file_backed_seal,
            "synthesizedSealManagedSpawnIds": synth_seal,
            "allSealManagedSpawnIds": SEAL_MANAGED_SPAWN_IDS,
            "allSealManagedTemplatesLoaded": all_seal_loaded,
            "skipsSealManagedInStaticSpawn": all_seal_ok,
        });
        return finish_actual(expected, &actual);
    }
    if expected.get("sealManaged").is_some() {
        let Some(self_id_u64) = u(inputs, "selfId") else {
            return Outcome::Unsupported("spawn.managed_spawns: missing selfId".into());
        };
        let Ok(self_id) = u32::try_from(self_id_u64) else {
            return Outcome::Unsupported("spawn.managed_spawns: selfId out of u32".into());
        };
        return finish_actual(
            expected,
            &json!({ "sealManaged": is_seal_managed_spawn(self_id) }),
        );
    }
    if let (Some(boss_id), Some(minion_id)) = (u(inputs, "bossId"), u(inputs, "minionId")) {
        let doc = match grand_bosses_doc() {
            Ok(d) => d,
            Err(err) => return Outcome::Unsupported(format!("spawn.managed_spawns: {err}")),
        };
        let Some(row) = doc
            .get("minions")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter().find(|r| {
                    r.get("bossId").and_then(Value::as_u64) == Some(boss_id)
                        && r.get("minionId").and_then(Value::as_u64) == Some(minion_id)
                })
            })
        else {
            return Outcome::Unsupported("spawn.managed_spawns: minion entry not found".into());
        };
        let (Some(min_v), Some(max_v), Some(respawn_v)) = (
            row.get("min"),
            row.get("max"),
            row.get("respawnMs"),
        ) else {
            return Outcome::Unsupported(
                "spawn.managed_spawns: minion entry missing min/max/respawnMs".into(),
            );
        };
        let mut actual = json!({
            "min": min_v,
            "max": max_v,
            "respawnMs": respawn_v,
        });
        if expected.get("passive").is_some() {
            actual["passive"] = row.get("passive").cloned().unwrap_or(Value::Bool(false));
        }
        return finish_actual(expected, &actual);
    }
    if expected.get("name").is_some() {
        let Some(self_id) = u(inputs, "selfId") else {
            return Outcome::Unsupported("spawn.managed_spawns: missing ambient selfId".into());
        };
        let doc = match grand_bosses_doc() {
            Ok(d) => d,
            Err(err) => return Outcome::Unsupported(format!("spawn.managed_spawns: {err}")),
        };
        let Some(arr) = doc.get("ambientSpawns").and_then(Value::as_array) else {
            return Outcome::Unsupported("spawn.managed_spawns: missing ambientSpawns".into());
        };
        let row = if let Some(idx) = vector
            .get("id")
            .and_then(Value::as_str)
            .and_then(|vid| vid.strip_prefix("ambient-"))
            .and_then(|rest| rest.split('-').next())
            .and_then(|idx_s| idx_s.parse::<usize>().ok())
        {
            arr.get(idx)
                .filter(|r| r.get("selfId").and_then(Value::as_u64) == Some(self_id))
        } else {
            arr.iter()
                .find(|r| r.get("selfId").and_then(Value::as_u64) == Some(self_id))
        };
        let Some(row) = row else {
            return Outcome::Unsupported("spawn.managed_spawns: ambient entry not found".into());
        };
        let (Some(name_v), Some(total_v), Some(respawn_v), Some(bias_v), Some(coords_arr)) = (
            row.get("name"),
            row.get("total"),
            row.get("respawn"),
            row.get("bias"),
            row.get("coords").and_then(Value::as_array),
        ) else {
            return Outcome::Unsupported(
                "spawn.managed_spawns: ambient entry missing required fields".into(),
            );
        };
        return finish_actual(
            expected,
            &json!({
                "name": name_v,
                "total": total_v,
                "respawn": respawn_v,
                "bias": bias_v,
                "coords": coords_arr.len(),
            }),
        );
    }
    Outcome::Unsupported("spawn.managed_spawns: unrecognized shape".to_string())
}

// ---------------------------------------------------------------------------
// aggro.festival_swarm
// ---------------------------------------------------------------------------

fn aggro_festival_swarm(vector: &Value) -> Outcome {
    use l2_hot_world_core::{evaluate_festival_swarm_aggro, AggroDetectionInput};
    let Some(inputs) = inputs_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("aggro.festival_swarm: empty expected".to_string());
    }
    let (
        Some(hostile),
        Some(town_guard),
        Some(dead),
        Some(in_combat),
        Some(eligible),
        Some(silent),
        Some(raid_boss),
        Some(siege_guard),
        Some(festival_active),
        Some(festival_member),
        Some(festival_swarm),
        Some(base_range),
        Some(horizontal),
        Some(dz),
        Some(los),
    ) = (
        b(inputs, "hostile"),
        b(inputs, "townGuard"),
        b(inputs, "dead"),
        b(inputs, "inCombat"),
        b(inputs, "eligible"),
        b(inputs, "silent"),
        b(inputs, "raidBoss"),
        b(inputs, "siegeGuard"),
        b(inputs, "festivalActive"),
        b(inputs, "festivalMember"),
        b(inputs, "festivalSwarm"),
        f(inputs, "baseRange"),
        f(inputs, "horizontal"),
        f(inputs, "dz"),
        b(inputs, "los"),
    ) else {
        return Outcome::Unsupported("aggro.festival_swarm: missing or mistyped inputs".into());
    };
    let attack_range = match opt_f64_strict(inputs, "attackRange") {
        Ok(v) => v,
        Err(msg) => return Outcome::Unsupported(format!("aggro.festival_swarm: {msg}")),
    };
    let engages = evaluate_festival_swarm_aggro(&AggroDetectionInput {
        hostile,
        town_guard,
        dead,
        in_combat,
        eligible,
        silent,
        raid_boss,
        siege_guard,
        festival_active,
        festival_member,
        festival_swarm,
        base_range,
        attack_range,
        horizontal,
        dz,
        los,
    });
    finish_actual(expected, &json!({ "engages": engages }))
}

// ---------------------------------------------------------------------------
// restart.arena_death
// ---------------------------------------------------------------------------

fn restart_arena_death(vector: &Value) -> Outcome {
    use l2_world_data::restart::evaluate_arena_death_restart;
    let Some(inputs) = inputs_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("restart.arena_death: empty expected".to_string());
    }
    let (arena_duel, active_siege) = if s(inputs, "source") == Some("GiranArena.RESTART") {
        (true, false)
    } else if let Some(ad) = b(inputs, "arenaDuel") {
        let siege = if ad {
            match opt_bool_strict(inputs, "activeSiege", false) {
                Ok(v) => v,
                Err(msg) => return Outcome::Unsupported(format!("restart.arena_death: {msg}")),
            }
        } else {
            match b(inputs, "activeSiege") {
                Some(v) => v,
                None => {
                    return Outcome::Unsupported(
                        "restart.arena_death: non-arena vector requires boolean activeSiege"
                            .to_string(),
                    );
                }
            }
        };
        (ad, siege)
    } else {
        return Outcome::Unsupported("restart.arena_death: unrecognized shape".into());
    };
    if vector.get("id").and_then(Value::as_str) == Some("arena-death-suppresses-exp-penalty") {
        let out = evaluate_arena_death_restart(arena_duel, active_siege);
        let mut diffs = Vec::new();
        match i(expected, "expLoss") {
            Some(exp_loss) => match out.exp_loss {
                Some(actual_loss) => cmp_i("expLoss", exp_loss, actual_loss, &mut diffs),
                None => diffs.push(format!("expLoss: expected {exp_loss}, actual None")),
            },
            None => diffs.push("expLoss: missing or non-integer in expected".to_string()),
        }
        match s(expected, "reason") {
            Some(exp_reason) => cmp_s("reason", exp_reason, out.death_penalty_context, &mut diffs),
            None => diffs.push("reason: missing or non-string in expected".to_string()),
        }
        return finish(diffs);
    }
    let out = evaluate_arena_death_restart(arena_duel, active_siege);
    let destination = out
        .destination
        .map(|(x, y, z)| json!({ "locX": x, "locY": y, "locZ": z }))
        .unwrap_or(Value::Null);
    finish_actual(
        expected,
        &json!({
            "destination": destination,
            "deathContextArena": out.death_context_arena,
            "pkDropSkipped": out.pk_drop_skipped,
            "expRestorePercent": out.exp_restore_percent,
            "restoreExpPercent": out.exp_restore_percent,
            "expLoss": out.exp_loss,
            "deathPenaltyContext": out.death_penalty_context,
            "reason": out.reason,
            "release": out.release,
            "pvpFlagAndTallySuppressed": out.pvp_flag_and_tally_suppressed,
        }),
    )
}

// ---------------------------------------------------------------------------
// zone.arena_giran
// ---------------------------------------------------------------------------

pub(crate) fn giran_arena_manager_audit() -> Result<&'static Value, String> {
    static CACHE: OnceLock<Result<Value, String>> = OnceLock::new();
    let res = CACHE.get_or_init(|| {
        let path = d4_repo_root().join("data/Npcs/Spawns/spawns.json");
        let raw = std::fs::read_to_string(&path)
            .map_err(|err| format!("cannot read data/Npcs/Spawns/spawns.json: {err}"))?;
        let groups: Value = serde_json::from_str(&raw)
            .map_err(|err| format!("cannot parse data/Npcs/Spawns/spawns.json: {err}"))?;
        let arr = groups
            .as_array()
            .ok_or_else(|| "spawns.json is not an array".to_string())?;
        let group = arr
            .iter()
            .find(|g| {
                g.get("selfId").and_then(Value::as_str)
                    == Some(l2_world_data::zones::GIRAN_ARENA_MANAGER_SPAWN_GROUP)
            })
            .ok_or_else(|| "giran_arena_manager group missing in spawns.json".to_string())?;
        let spawn = group
            .get("spawns")
            .and_then(Value::as_array)
            .and_then(|s| s.first())
            .ok_or_else(|| "giran_arena_manager has no spawns".to_string())?;
        let npc_id = spawn
            .get("selfId")
            .and_then(Value::as_i64)
            .ok_or_else(|| "giran_arena_manager selfId missing".to_string())?;
        let coord = spawn
            .get("coords")
            .and_then(Value::as_array)
            .and_then(|c| c.first())
            .ok_or_else(|| "giran_arena_manager coord missing".to_string())?;
        let loc_x = coord
            .get("locX")
            .and_then(Value::as_i64)
            .ok_or_else(|| "giran_arena_manager locX missing".to_string())?;
        let loc_y = coord
            .get("locY")
            .and_then(Value::as_i64)
            .ok_or_else(|| "giran_arena_manager locY missing".to_string())?;
        let loc_z = coord
            .get("locZ")
            .and_then(Value::as_i64)
            .ok_or_else(|| "giran_arena_manager locZ missing".to_string())?;
        let b = l2_world_data::zones::GIRAN_ARENA_BOUNDS;
        let (rx, ry, rz) = l2_world_data::restart::GIRAN_ARENA_RESTART;
        Ok(json!({
            "bounds": {
                "minX": b.min_x,
                "maxX": b.max_x,
                "minY": b.min_y,
                "maxY": b.max_y,
                "minZ": b.min_z,
                "maxZ": b.max_z,
            },
            "restart": { "locX": rx, "locY": ry, "locZ": rz },
            "npc": { "locX": loc_x, "locY": loc_y, "locZ": loc_z },
            "managerNpc": npc_id,
            "managerSpawnGroup": l2_world_data::zones::GIRAN_ARENA_MANAGER_SPAWN_GROUP,
        }))
    });
    res.as_ref().map_err(Clone::clone)
}

fn zone_arena_giran(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("zone.arena_giran: empty expected".to_string());
    }
    if inputs.get("source").is_some() {
        let audit = match giran_arena_manager_audit() {
            Ok(v) => v,
            Err(err) => return Outcome::Unsupported(err),
        };
        return finish_actual(expected, audit);
    }
    let (Some(x), Some(y), Some(z)) = (
        inputs.get("x").and_then(Value::as_f64),
        inputs.get("y").and_then(Value::as_f64),
        inputs.get("z").and_then(Value::as_f64),
    ) else {
        return Outcome::Unsupported("zone.arena_giran: missing x/y/z".to_string());
    };
    finish_actual(
        expected,
        &json!({ "inside": l2_world_data::zones::is_in_giran_arena(x, y, z) }),
    )
}

// ---------------------------------------------------------------------------
// npc.ai.combat_loop & npc.ai.wander_return
// ---------------------------------------------------------------------------

fn npc_ai_combat_loop(vector: &Value) -> Outcome {
    use l2_hot_world_core::npc_ai::{
        decide_npc_combat_action, npc_attack_timed_out, npc_in_attack_range,
        npc_should_forget_target, npc_should_forget_target_3d, NpcCombatLoopInput,
    };
    let Some(inputs) = inputs_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("npc.ai.combat_loop: empty expected".to_string());
    }
    if inputs.get("source").is_some() {
        use l2_hot_world_core::npc_ai::{
            NPC_ATTACK_TIMEOUT_MS, NPC_CHASE_GIVEUP_RANGE, NPC_CHASE_MAX_Z_DIFF,
            NPC_COMBAT_START_DELAY_MS,
        };
        let invalid_ends = decide_npc_combat_action(&NpcCombatLoopInput {
            target_valid: false,
            ..Default::default()
        })
        .0 == "end_fight";
        let dead_ends = decide_npc_combat_action(&NpcCombatLoopInput {
            target_valid: true,
            target_dead: true,
            ..Default::default()
        })
        .0 == "end_fight";
        let fake_dead_ends = decide_npc_combat_action(&NpcCombatLoopInput {
            target_valid: true,
            target_fake_dead: true,
            ..Default::default()
        })
        .0 == "end_fight";
        let in_range_attacks = decide_npc_combat_action(&NpcCombatLoopInput {
            target_valid: true,
            sees: Some(true),
            in_range: Some(true),
            ..Default::default()
        })
        .0 == "attack_or_skill";
        return finish_actual(
            expected,
            &json!({
                "combatStartDelayMs": NPC_COMBAT_START_DELAY_MS,
                "nativeTickHz": l2_hot_world_core::BASE_HZ,
                "chaseGiveUpRange": NPC_CHASE_GIVEUP_RANGE as i64,
                "chaseMaxZDiff": NPC_CHASE_MAX_Z_DIFF as i64,
                "attackTimeoutMs": NPC_ATTACK_TIMEOUT_MS,
                "invalidTargetEndsFight": invalid_ends,
                "deadTargetEndsFight": dead_ends,
                "fakeDeadTargetEndsFight": fake_dead_ends,
                "inRangeAttacks": in_range_attacks,
            }),
        );
    }
    let is_action_vector = inputs.get("hatedCount").is_some()
        || inputs.get("targetValid").is_some()
        || inputs.get("targetDead").is_some()
        || inputs.get("targetFakeDead").is_some()
        || inputs.get("impaired").is_some()
        || inputs.get("sees").is_some();
    if is_action_vector {
        let opt_f64_strict = |key: &str| -> Result<Option<f64>, Outcome> {
            match inputs.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(v) => v
                    .as_f64()
                    .filter(|n| n.is_finite())
                    .map(Some)
                    .ok_or_else(|| {
                        Outcome::Unsupported(format!("npc.ai.combat_loop: invalid {key}"))
                    }),
            }
        };
        let opt_u64_strict = |key: &str| -> Result<Option<u64>, Outcome> {
            match inputs.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(v) => v.as_u64().map(Some).ok_or_else(|| {
                    Outcome::Unsupported(format!("npc.ai.combat_loop: invalid {key}"))
                }),
            }
        };
        let opt_b_strict = |key: &str| -> Result<Option<bool>, Outcome> {
            match inputs.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::Bool(v)) => Ok(Some(*v)),
                Some(_) => Err(Outcome::Unsupported(format!(
                    "npc.ai.combat_loop: invalid {key}"
                ))),
            }
        };
        let target_valid = match opt_bool_strict(inputs, "targetValid", true) {
            Ok(v) => v,
            Err(m) => return Outcome::Unsupported(format!("npc.ai.combat_loop: {m}")),
        };
        let target_dead = match opt_bool_strict(inputs, "targetDead", false) {
            Ok(v) => v,
            Err(m) => return Outcome::Unsupported(format!("npc.ai.combat_loop: {m}")),
        };
        let target_fake_dead = match opt_bool_strict(inputs, "targetFakeDead", false) {
            Ok(v) => v,
            Err(m) => return Outcome::Unsupported(format!("npc.ai.combat_loop: {m}")),
        };
        let impaired = match opt_bool_strict(inputs, "impaired", false) {
            Ok(v) => v,
            Err(m) => return Outcome::Unsupported(format!("npc.ai.combat_loop: {m}")),
        };
        let distance_2d = match opt_f64_strict("distance2d") {
            Ok(v) => v,
            Err(o) => return o,
        };
        let elapsed_ms = match opt_u64_strict("elapsedMs") {
            Ok(v) => v,
            Err(o) => return o,
        };
        let sees = match opt_b_strict("sees") {
            Ok(v) => v,
            Err(o) => return o,
        };
        let in_range = match opt_b_strict("inRange") {
            Ok(v) => v,
            Err(o) => return o,
        };
        let straight_walk = match opt_b_strict("straightWalk") {
            Ok(v) => v,
            Err(o) => return o,
        };
        let (action, native_action) = decide_npc_combat_action(&NpcCombatLoopInput {
            target_valid,
            target_dead,
            target_fake_dead,
            distance_2d,
            elapsed_ms,
            impaired,
            sees,
            in_range,
            straight_walk,
        });
        let mut actual = json!({ "action": action });
        if let Some(na) = native_action {
            actual["nativeAction"] = json!(na);
        }
        return finish_actual(expected, &actual);
    }
    if let (Some(dist3d), Some(dz)) = (
        inputs.get("distance3d").and_then(Value::as_f64),
        inputs.get("dz").and_then(Value::as_f64),
    ) {
        return finish_actual(
            expected,
            &json!({ "forgetTarget": npc_should_forget_target_3d(dist3d, dz) }),
        );
    }
    if let Some(dist2d) = inputs.get("distance2d").and_then(Value::as_f64) {
        return finish_actual(
            expected,
            &json!({ "forgetTarget": npc_should_forget_target(dist2d) }),
        );
    }
    if let Some(elapsed) = inputs.get("elapsedMs").and_then(Value::as_u64) {
        return finish_actual(
            expected,
            &json!({ "timeout": npc_attack_timed_out(elapsed) }),
        );
    }
    if let (Some(dist3d), Some(atk_range)) = (
        inputs.get("dist3d").and_then(Value::as_f64),
        inputs.get("atkRange").and_then(Value::as_f64),
    ) {
        return finish_actual(
            expected,
            &json!({ "inAttackRange": npc_in_attack_range(dist3d, atk_range) }),
        );
    }
    Outcome::Unsupported("npc.ai.combat_loop: unrecognized shape".to_string())
}

struct WanderExclusionsDoc {
    all_ids: std::collections::BTreeSet<i64>,
    group_counts: serde_json::Map<String, Value>,
}

fn wander_exclusions_doc() -> Result<&'static WanderExclusionsDoc, String> {
    static CACHE: OnceLock<Result<WanderExclusionsDoc, String>> = OnceLock::new();
    let res = CACHE.get_or_init(|| {
        let path = d4_repo_root().join("data/Npcs/wander-exclusions.json");
        let raw = std::fs::read_to_string(&path)
            .map_err(|err| format!("cannot read data/Npcs/wander-exclusions.json: {err}"))?;
        let parsed: Value = serde_json::from_str(&raw)
            .map_err(|err| format!("invalid wander-exclusions.json: {err}"))?;
        let groups = parsed
            .get("groups")
            .and_then(Value::as_object)
            .ok_or_else(|| "wander-exclusions.json missing groups object".to_string())?;
        let mut all_ids = std::collections::BTreeSet::new();
        let mut group_counts = serde_json::Map::new();
        for (name, arr_v) in groups {
            let arr = arr_v
                .as_array()
                .ok_or_else(|| format!("wander-exclusions group {name} is not an array"))?;
            for v in arr {
                let id = v
                    .as_i64()
                    .ok_or_else(|| format!("wander-exclusions group {name} has non-integer id"))?;
                all_ids.insert(id);
            }
            group_counts.insert(name.clone(), json!(arr.len()));
        }
        Ok(WanderExclusionsDoc {
            all_ids,
            group_counts,
        })
    });
    res.as_ref().map_err(Clone::clone)
}

fn npc_ai_wander_return(vector: &Value) -> Outcome {
    use l2_hot_world_core::npc_ai::{
        compute_wander_destination, is_npc_wander_eligible, npc_is_away_from_home,
        should_wander_this_tick, WanderEligibilityInput, WANDER_AWAY_THRESHOLD, WANDER_DRIFT_RANGE,
        WANDER_MAX_ACTIVE_WALKS, WANDER_MAX_GEO_CHECKS, WANDER_TERRITORY_RADIUS, WANDER_WALK_RATE,
    };
    let Some(inputs) = inputs_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("npc.ai.wander_return: empty expected".to_string());
    }
    if s(inputs, "source") == Some("data/Npcs/wander-exclusions.json") {
        let doc = match wander_exclusions_doc() {
            Ok(d) => d,
            Err(err) => return Outcome::Unsupported(err),
        };
        return finish_actual(
            expected,
            &json!({
                "totalExcluded": doc.all_ids.len(),
                "groups": doc.group_counts,
                "walkRate": WANDER_WALK_RATE as i64,
                "driftRange": WANDER_DRIFT_RANGE as i64,
                "territoryRadius": WANDER_TERRITORY_RADIUS as i64,
                "awayThreshold": WANDER_AWAY_THRESHOLD as i64,
                "maxGeoChecks": WANDER_MAX_GEO_CHECKS,
                "maxActiveWalks": WANDER_MAX_ACTIVE_WALKS,
            }),
        );
    }
    if let (Some(random), Some(walk_rate)) = (
        inputs.get("random").and_then(Value::as_f64),
        inputs.get("walkRate").and_then(Value::as_f64),
    ) {
        return finish_actual(
            expected,
            &json!({ "wanderThisTick": should_wander_this_tick(random, walk_rate) }),
        );
    }
    if let (Some(from), Some(home), Some(random), Some(max_step)) = (
        inputs.get("from").and_then(Value::as_object),
        inputs.get("home").and_then(Value::as_object),
        inputs.get("random").and_then(Value::as_f64),
        inputs.get("maxStep").and_then(Value::as_f64),
    ) {
        let (Some(fx), Some(fy), Some(fz), Some(hx), Some(hy)) = (
            from.get("locX").and_then(Value::as_f64),
            from.get("locY").and_then(Value::as_f64),
            from.get("locZ").and_then(Value::as_f64),
            home.get("locX").and_then(Value::as_f64),
            home.get("locY").and_then(Value::as_f64),
        ) else {
            return Outcome::Unsupported("npc.ai.wander_return: missing from/home coords".into());
        };
        let (away, dx, dy, dz) =
            compute_wander_destination(fx, fy, fz, hx, hy, random, max_step);
        return finish_actual(
            expected,
            &json!({
                "away": away,
                "destination": { "locX": dx, "locY": dy, "locZ": dz },
            }),
        );
    }
    if let Some(dist2d) = inputs.get("distance2d").and_then(Value::as_f64) {
        let parse_opt_bool = |key: &str| -> Result<Option<bool>, Outcome> {
            match inputs.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::Bool(v)) => Ok(Some(*v)),
                Some(_) => Err(Outcome::Unsupported(format!(
                    "npc.ai.wander_return: invalid {key}"
                ))),
            }
        };
        let inside_from = match parse_opt_bool("insideFrom") {
            Ok(v) => v,
            Err(o) => return o,
        };
        let home_inside = match parse_opt_bool("homeInside") {
            Ok(v) => v,
            Err(o) => return o,
        };
        return finish_actual(
            expected,
            &json!({ "awayFromHome": npc_is_away_from_home(dist2d, inside_from, home_inside) }),
        );
    }
    if let (Some(self_id), Some(kind)) = (i(inputs, "selfId"), s(inputs, "kind")) {
        let doc = match wander_exclusions_doc() {
            Ok(d) => d,
            Err(err) => return Outcome::Unsupported(err),
        };
        let excluded = doc.all_ids.contains(&self_id);
        let Some(inp) = (|| {
            Some(WanderEligibilityInput {
                kind,
                has_spawn_def: b(inputs, "hasSpawnDef")?,
                siege_guard: b(inputs, "siegeGuard")?,
                excluded,
                raid_boss: b(inputs, "raidBoss")?,
                summon: b(inputs, "summon")?,
                pet: b(inputs, "pet")?,
                minion: b(inputs, "minion")?,
                quest_monster: b(inputs, "questMonster")?,
                town_guard: b(inputs, "townGuard")?,
                alive: b(inputs, "alive")?,
                in_combat: b(inputs, "inCombat")?,
                in_motion: b(inputs, "inMotion")?,
                blocked: b(inputs, "blocked")?,
                invisible: b(inputs, "invisible")?,
                walk_spd: inputs.get("walkSpd")?.as_f64()?,
            })
        })() else {
            return Outcome::Unsupported("npc.ai.wander_return: missing eligibility fields".into());
        };
        return finish_actual(
            expected,
            &json!({
                "excluded": excluded,
                "eligible": is_npc_wander_eligible(&inp),
            }),
        );
    }
    Outcome::Unsupported("npc.ai.wander_return: unrecognized shape".to_string())
}

#[cfg(test)]
mod barrier_zone_audit_tests {
    use super::*;

    #[test]
    fn barrier_and_zone_audit_vectors_execute_with_pos_and_neg_controls() {
        let siege = adapter("geodata.barrier_siege").expect("geodata.barrier_siege registered");
        let siege_ok = json!({
            "inputs": { "source": "data/World/c4_castle_services.json + l2-siege-core catalog_data.rs" },
            "expected": {
                "castles": 7,
                "castleIds": [1, 2, 3, 4, 5, 6, 7],
                "doorCounts": [9, 9, 9, 9, 20, 9, 15],
                "defaultClosedMasks": [511, 511, 511, 511, 65535, 511, 13311],
                "allCastlesHaveResidenceServices": true,
                "allSevenHaveHeraldAndArtifact": true,
                "castleDefsWithDoormen": 6,
                "gludioDoorBlocksWhenClosed": true,
                "gludioDoorPassesWhenOpen": true
            }
        });
        assert_eq!(siege(&siege_ok), Outcome::Pass);
        let siege_bad = json!({
            "inputs": { "source": "data/World/c4_castle_services.json + l2-siege-core catalog_data.rs" },
            "expected": { "castles": 7, "gludioDoorBlocksWhenClosed": false }
        });
        assert!(matches!(siege(&siege_bad), Outcome::Fail(_)));

        let zone = adapter("zone.siege_battlefield").expect("zone.siege_battlefield registered");
        let zone_ok = json!({
            "inputs": { "source": "data/World/c4_castle_services.json + l2-siege-core catalog_data.rs" },
            "expected": {
                "castles": 7,
                "castleIds": [1, 2, 3, 4, 5, 6, 7],
                "allHaveBattlefieldZone": true,
                "allHaveCastleGroundsZone": true,
                "allDefenderRestartsInBattlefield": true,
                "allDefenderRestartsInCastleGrounds": true,
                "farOutsideExcludedForAllCastles": true,
                "sideOwnerIsDefender": true,
                "sideAttackerRegIsAttacker": true,
                "sideFormerOwnerIsAttacker": true,
                "sideDefenderRegIdleIsDefender": true,
                "sideDefenderRegBattleOtherOwnerIsAttacker": true
            }
        });
        assert_eq!(zone(&zone_ok), Outcome::Pass);
        let zone_bad = json!({
            "inputs": { "source": "data/World/c4_castle_services.json + l2-siege-core catalog_data.rs" },
            "expected": { "castles": 7, "farOutsideExcludedForAllCastles": false }
        });
        assert!(matches!(zone(&zone_bad), Outcome::Fail(_)));

        let proto = adapter("prototype.geodata_model").expect("prototype.geodata_model registered");
        let proto_ok = json!({
            "inputs": { "module": "formal/aeneas/geodata/GeodataLean/Proofs.lean" },
            "expected": {
                "count": 9,
                "rules": [
                    "geodata.cell_decode",
                    "geodata.cell_step_rule",
                    "geodata.region_cell_index",
                    "geodata.los",
                    "geodata.astar_heuristic"
                ],
                "verifiedFunctions": [
                    "decode_cell_z",
                    "decode_cell_nswe",
                    "cell_step_allowed",
                    "block_index_in_region",
                    "cell_in_block",
                    "vertical_heuristic_units",
                    "see_over_clear"
                ]
            },
            "unproven": ["block-type dispatch/nearest-layer fallback"]
        });
        assert_eq!(proto(&proto_ok), Outcome::Pass);
        let proto_empty = json!({
            "inputs": { "module": "formal/aeneas/geodata/GeodataLean/Proofs.lean" },
            "expected": {}
        });
        assert!(matches!(proto(&proto_empty), Outcome::Unsupported(_)));
        for bad_expected in [
            json!({ "count": 99 }),
            json!({ "theorems": ["nonexistent_theorem"] }),
            json!({ "rules": ["geodata.cell_decode"] }),
            json!({ "verifiedFunctions": ["decode_cell_z"] }),
            json!({ "unproven": ["should-not-echo"] }),
        ] {
            let proto_bad = json!({
                "inputs": { "module": "formal/aeneas/geodata/GeodataLean/Proofs.lean" },
                "expected": bad_expected
            });
            assert!(matches!(proto(&proto_bad), Outcome::Fail(_)), "expected Fail for {bad_expected}");
        }

        let ai = adapter("npc.ai.combat_loop").expect("npc.ai.combat_loop registered");
        let ai_ok = json!({
            "inputs": { "source": "l2-hot-world-core/npc_ai.rs + l2-hot-world-core/multi_rate.rs" },
            "expected": { "combatStartDelayMs": 1000, "nativeTickHz": 32, "chaseGiveUpRange": 4000, "chaseMaxZDiff": 500, "attackTimeoutMs": 120000, "invalidTargetEndsFight": true }
        });
        assert_eq!(ai(&ai_ok), Outcome::Pass);
        let ai_bad = json!({
            "inputs": { "source": "l2-hot-world-core/npc_ai.rs + l2-hot-world-core/multi_rate.rs" },
            "expected": { "nativeTickHz": 60 }
        });
        assert!(matches!(ai(&ai_bad), Outcome::Fail(_)));

        let gb = adapter("spawn.grand_boss_respawn").expect("spawn.grand_boss_respawn registered");
        let gb_schema_ok = json!({
            "inputs": { "source": "l2-server/persistence.rs raid_boss_state" },
            "expected": { "fields": ["boss_id", "respawn_at_ms", "updated_at"], "persistsAcrossReopen": true, "deletesOnRespawn": true }
        });
        assert_eq!(gb(&gb_schema_ok), Outcome::Pass);
        let gb_schema_bad = json!({
            "inputs": { "source": "l2-server/persistence.rs raid_boss_state" },
            "expected": { "fields": ["npcId", "respawnTime"], "persistsAcrossReopen": true }
        });
        assert!(matches!(gb(&gb_schema_bad), Outcome::Fail(_)));

        let ms = adapter("spawn.managed_spawns").expect("spawn.managed_spawns registered");
        let ms_ok = json!({
            "inputs": { "source": "data/RaidBoss/c4_grand_bosses.json + data/Npcs/Minions/*.json + l2-world-data/spawn.rs" },
            "expected": {
                "grandBossMinions": 9,
                "ambientSpawns": 27,
                "groupLeaderMinionTemplates": 76,
                "groupLeaderSpawnRows": 132,
                "groupLeaderUniqueMinionIds": 127,
                "raidBossMinionTemplates": 311,
                "raidBossSpawnRows": 311,
                "raidBossUniqueMinionIds": 311,
                "sealManagedSpawnIds": [10283, 10286, 8092, 8126],
                "synthesizedSealManagedSpawnIds": [8093, 8094, 8113],
                "allSealManagedSpawnIds": [10283, 10286, 8092, 8093, 8094, 8113, 8126],
                "allSealManagedTemplatesLoaded": true,
                "skipsSealManagedInStaticSpawn": true
            }
        });
        assert_eq!(ms(&ms_ok), Outcome::Pass);
        let ms_bad = json!({
            "inputs": { "source": "data/RaidBoss/c4_grand_bosses.json + data/Npcs/Minions/*.json + l2-world-data/spawn.rs" },
            "expected": { "groupLeaderUniqueMinionIds": 76 }
        });
        assert!(matches!(ms(&ms_bad), Outcome::Fail(_)));

        // Positive + negative controls for minion spawn row validation.
        let known = |id: u32| matches!(id, 100 | 200 | 201);
        assert_eq!(
            parse_and_validate_minion_spawn_rows(
                "test.json",
                r#"[{"bossId":100,"minionId":200,"min":1,"max":2},{"bossId":100,"minionId":201,"min":1,"max":1}]"#,
                known,
            ),
            Ok((2, 2))
        );
        for (label, raw) in [
            ("bossId_zero", r#"[{"bossId":0,"minionId":200,"min":1,"max":1}]"#),
            ("minionId_zero", r#"[{"bossId":100,"minionId":0,"min":1,"max":1}]"#),
            ("min_zero", r#"[{"bossId":100,"minionId":200,"min":0,"max":1}]"#),
            ("max_lt_min", r#"[{"bossId":100,"minionId":200,"min":2,"max":1}]"#),
            (
                "duplicate_pair",
                r#"[{"bossId":100,"minionId":200,"min":1,"max":1},{"bossId":100,"minionId":200,"min":1,"max":2}]"#,
            ),
            ("unknown_boss", r#"[{"bossId":999,"minionId":200,"min":1,"max":1}]"#),
            ("unknown_minion", r#"[{"bossId":100,"minionId":999,"min":1,"max":1}]"#),
        ] {
            assert!(
                parse_and_validate_minion_spawn_rows("test.json", raw, known).is_err(),
                "expected error for case {label}"
            );
        }

        // Positive control: non-source GoE barrier vector executes and passes.
        let goe_runtime = json!({
            "inputs": {
                "state": 1,
                "from": { "x": 86024.5, "y": 247061.5, "z": -8589 },
                "to": { "x": 86424.5, "y": 247061.5, "z": -8589 }
            },
            "expected": { "blocked": true }
        });
        let f = adapter("geodata.barrier_garden_of_eva").expect("adapter registered");
        assert_eq!(f(&goe_runtime), Outcome::Pass);

        // Positive + negative controls for GoE door-table audit and geodata.los garden barrier.
        let goe_audit_ok = json!({
            "inputs": { "source": "data/World/garden_of_eva_doors.json" },
            "expected": { "doors": 24, "zeroWidthWalls": 1, "stateValues": ["inactive", "closed", "open"] }
        });
        assert_eq!(f(&goe_audit_ok), Outcome::Pass);
        let goe_audit_bad = json!({
            "inputs": { "source": "data/World/garden_of_eva_doors.json" },
            "expected": { "doors": 25, "zeroWidthWalls": 1, "stateValues": ["inactive", "closed", "open"] }
        });
        assert!(matches!(f(&goe_audit_bad), Outcome::Fail(_)));

        let los = adapter("geodata.los").expect("geodata.los adapter registered");
        let los_garden_ok = json!({
            "inputs": { "branch": "barrier", "barrier": "garden" },
            "expected": { "result": false }
        });
        assert_eq!(los(&los_garden_ok), Outcome::Pass);
        let los_garden_bad = json!({
            "inputs": { "branch": "barrier", "barrier": "garden" },
            "expected": { "result": true }
        });
        assert!(matches!(los(&los_garden_bad), Outcome::Fail(_)));

        // Positive + negative controls for spawn.corpse_decay schedule audit.
        let decay = adapter("spawn.corpse_decay").expect("spawn.corpse_decay adapter registered");
        let decay_ok = json!({
            "inputs": { "source": "src/GameServer/World/Generics/NpcDecay.js" },
            "expected": { "retryDelayMs": 1000, "maxDecayFailures": 3, "respawnIndependentOfDecay": true }
        });
        assert_eq!(decay(&decay_ok), Outcome::Pass);
        let decay_bad = json!({
            "inputs": { "source": "src/GameServer/World/Generics/NpcDecay.js" },
            "expected": { "retryDelayMs": 1000, "maxDecayFailures": 4, "respawnIndependentOfDecay": true }
        });
        assert!(matches!(decay(&decay_bad), Outcome::Fail(_)));
    }
}
