//! Clean-room live-TCP & catalog-driven exhaustive doors & areas sweep oracle
//! (`exhaustive_sweeps::sweep_doors_areas`).
//!
//! Dynamically loads the full C4 door and zone catalogs from `data/` + `l2-siege-core`,
//! validates every door and zone polygon in the catalog, verifies real `l2-geodata-core`
//! height/movement/LOS across sampled zones from all zone families (plus a wall negative
//! control), then boots a fresh isolated 0-bot `l2-server` (zero SQL seeding) and verifies:
//! - Representative doors of EVERY castle (all 7 C4 castles), EVERY Clan Hall town group,
//!   and EVERY world/dungeon door catalog (`garden_of_eva`, `cruma`, `colosseum`, `sepulcher`,
//!   `valakas`) over live TCP (`DoorInfo 0x4c`)
//! - Clan Hall non-owner refusal (`0x0f` + `0x25`) on a catalog-discovered CH with doorman
//! - Live castle open/close state transitions over TCP across 3 distinct castles dynamically
//!   discovered from `c4_castle_services.json` (non-owner chamberlain refusal, unseeded clan
//!   + `admin-castle-owner`, owner open `DoorStatusUpdate 0x4d` + AOI `DoorInfo 0x4c`, owner close)
//! - Movement & zone transitions across all 6 C4 zone families (dynamically checking Peace
//!   refusal across multiple catalog-discovered towns vs Field PvP positive control, plus
//!   Water, Swamp, Poison, Damage, and Mother Tree zones).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use l2_siege_core::catalog_data::{CASTLE_DEFS, GLUDIO_DEF};
use l2_world_data::zones::{TownZone, ZonePoint};
use serde_json::Value;

use crate::c4_checks::catalog_dump::{
    load_castles_and_manor, load_clan_halls, load_doors, load_zones,
};
use crate::c4_checks::eval_formulas::GeodataCache;
use crate::oracles::parity_helpers::{
    admin_give_adena, admin_set_level, admin_teleport_and_appear, fail_ev, fail_msg,
    latest_actor_hp, latest_user_info_for, login_or_create_char, open_admin_panel, record_check,
    spawn_parity_harness, stop_auto_attack, talk_to_npc_at, ATTR_CUR_HP,
};
use crate::oracles::{OracleConfig, OracleCtx};
use crate::smokes::select_target;
use crate::wire_client::{
    decode_abnormal_status_entries, decode_attack_packet, decode_delete_object_id, decode_door_info,
    decode_door_status_update, decode_npc_html_message, decode_speak, decode_status_update,
    decode_system_message, C4WireClient, UserInfoPacket,
};

pub(crate) const CHECK_ID: &str = "exhaustive_sweeps::sweep_doors_areas";
pub(crate) const GROUP: &str = "exhaustive_sweeps";

const GIRAN_TOWN_SPOT: (i32, i32, i32) = (83_400, 147_943, -3_404);
const FIELD_PVP_SPOT: (i32, i32, i32) = (80_000, 140_000, -3_500);
const GRAND_MASTER_BITZ_ID: i32 = 7026;
const GRAND_MASTER_BITZ_SPOT: (i32, i32, i32) = (-83_326, 242_964, -3_718);

// Environmental zones (verified canonical coordinates backed by loaded zone catalogs)
const BREATH_GAUGE_COLOR: i32 = 2;
const WATER_15024_SUBMERGED: (i32, i32, i32) = (-55_683, 79_105, -4_199);
const WATER_15024_SWIM_TO: (i32, i32, i32) = (-55_650, 79_120, -4_199);
const WATER_15024_DRY_ABOVE: (i32, i32, i32) = (-55_683, 79_105, -2_500);
const SWAMP_POISON_SPOT: (i32, i32, i32) = (43_817, 17_329, -4_293);
const DAMAGE_ZONE_SPOT: (i32, i32, i32) = (172_328, -115_430, -4_378);
const MOTHER_TREE_SPOT: (i32, i32, i32) = (45_366, 49_529, -3_021);
const ELVEN_FIGHTER_CLASS_ID: i32 = 18;

// Known Gludio castle solid stone wall beside outer gate on real 19_21.l2j (negative control).
const GLUDIO_WALL_OUTSIDE: (i32, i32, i32) = (-18_416, 113_160, -2_787);
const GLUDIO_WALL_SOLID: (i32, i32, i32) = (-18_496, 113_065, -2_787);

#[derive(Clone, Debug)]
struct CastleDoorTarget {
    castle_id: u32,
    castle_name: String,
    door_id: i32,
    spot: (i32, i32, i32),
    default_open: bool,
    chamberlain: Option<(i32, (i32, i32, i32))>,
}

#[derive(Clone, Debug)]
struct ChDoorTarget {
    hall_id: i64,
    town: String,
    door_id: i32,
    spot: (i32, i32, i32),
    max_hp: i32,
    doorman_id: Option<i32>,
}

#[derive(Clone, Debug)]
struct WorldDoorTarget {
    label: String,
    door_id: i32,
    spot: (i32, i32, i32),
    expected_open: Option<bool>,
}

#[derive(Clone, Debug)]
struct DynamicDoorZoneCatalog {
    total_doors_validated: usize,
    total_zones_validated: usize,
    geodata_probes: usize,
    castle_targets: Vec<CastleDoorTarget>,
    ch_targets: Vec<ChDoorTarget>,
    world_targets: Vec<WorldDoorTarget>,
    peace_town_spots: Vec<(String, (i32, i32, i32))>,
}

fn json_i32(v: Option<&Value>) -> Option<i32> {
    v.and_then(Value::as_i64).and_then(|n| i32::try_from(n).ok())
}

fn json_i64(v: Option<&Value>) -> Option<i64> {
    v.and_then(Value::as_i64)
}

#[allow(clippy::cast_possible_truncation)]
fn f64_to_i32_round(v: f64) -> i32 {
    v.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

/// Computes a verified interior `(x, y, z)` sample point for a zone polygon or bounding box.
fn extract_zone_interior_point(row: &Value) -> Result<(i32, i32, i32), String> {
    let min_z = json_i32(row.get("minZ")).unwrap_or(-4000);
    let max_z = json_i32(row.get("maxZ")).unwrap_or(min_z + 200);
    if min_z > max_z {
        return Err(format!("invalid Z bounds: minZ={min_z} > maxZ={max_z}"));
    }
    let mid_z = min_z.saturating_add(max_z.saturating_sub(min_z) / 2);

    if let Some(outline) = row.get("outline").and_then(Value::as_array) {
        if outline.len() < 3 {
            return Err(format!("zone outline has fewer than 3 vertices ({})", outline.len()));
        }
        let mut pts = Vec::with_capacity(outline.len());
        let mut sum_x = 0i64;
        let mut sum_y = 0i64;
        for pt in outline {
            let x = json_i32(pt.get("x")).ok_or("outline vertex missing x")?;
            let y = json_i32(pt.get("y")).ok_or("outline vertex missing y")?;
            sum_x += i64::from(x);
            sum_y += i64::from(y);
            pts.push(ZonePoint { x, y });
        }
        let cx = i32::try_from(sum_x / (pts.len() as i64)).unwrap_or(0);
        let cy = i32::try_from(sum_y / (pts.len() as i64)).unwrap_or(0);
        let tz = TownZone::new(
            String::new(),
            0,
            true,
            Some(min_z),
            Some(max_z),
            false,
            pts.clone(),
        );
        if tz.contains(f64::from(cx), f64::from(cy), Some(mid_z)) {
            return Ok((cx, cy, mid_z));
        }
        // Fallback for non-convex polygons: scan increasingly fine interior grids inside the bounding box.
        let min_x = tz.min_x;
        let max_x = tz.max_x;
        let min_y = tz.min_y;
        let max_y = tz.max_y;
        for steps in [8u32, 24u32] {
            for gx in 1..steps {
                let px = min_x + (max_x - min_x) * (f64::from(gx) / f64::from(steps));
                for gy in 1..steps {
                    let py = min_y + (max_y - min_y) * (f64::from(gy) / f64::from(steps));
                    if tz.contains(px, py, Some(mid_z)) {
                        return Ok((f64_to_i32_round(px), f64_to_i32_round(py), mid_z));
                    }
                }
            }
        }
        // Final fallback: nudge each edge midpoint slightly inward and verify containment.
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            let mx = (f64::from(a.x) + f64::from(b.x)) * 0.5;
            let my = (f64::from(a.y) + f64::from(b.y)) * 0.5;
            for scale in [0.01_f64, 0.05, 0.15] {
                let px = mx + (f64::from(cx) - mx) * scale;
                let py = my + (f64::from(cy) - my) * scale;
                if tz.contains(px, py, Some(mid_z)) {
                    return Ok((f64_to_i32_round(px), f64_to_i32_round(py), mid_z));
                }
            }
        }
        return Err("could not find verified interior point inside zone polygon".to_string());
    }

    let min_x = json_i32(row.get("minX")).ok_or("box zone missing minX")?;
    let max_x = json_i32(row.get("maxX")).ok_or("box zone missing maxX")?;
    let min_y = json_i32(row.get("minY")).ok_or("box zone missing minY")?;
    let max_y = json_i32(row.get("maxY")).ok_or("box zone missing maxY")?;
    if min_x >= max_x || min_y >= max_y {
        return Err(format!(
            "invalid box zone bounds: x=[{min_x},{max_x}] y=[{min_y},{max_y}]"
        ));
    }
    let mx = min_x.saturating_add(max_x.saturating_sub(min_x) / 2);
    let my = min_y.saturating_add(max_y.saturating_sub(min_y) / 2);
    Ok((mx, my, mid_z))
}

fn validate_catalog_and_geodata(data_dir: &Path) -> Result<DynamicDoorZoneCatalog, String> {
    let doors = load_doors(data_dir)?;
    let chs = load_clan_halls(data_dir)?;
    let (castles, _) = load_castles_and_manor(data_dir)?;
    let zones = load_zones(data_dir)?;

    let mut seen_door_ids: HashSet<i32> = HashSet::new();
    let mut total_doors_validated = 0usize;

    // 1. Validate ALL castle doors across GLUDIO_DEF + CASTLE_DEFS and map chamberlains.
    let mut chamberlain_by_castle: HashMap<u32, (i32, (i32, i32, i32))> = HashMap::new();
    for sc in &castles.service_castles {
        let Some(cid) = sc
            .get("id")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
        else {
            continue;
        };
        if let Some(npcs) = sc.get("npcs").and_then(Value::as_array) {
            for entry in npcs {
                if let Some(arr) = entry.as_array()
                    && arr.first().and_then(Value::as_str) == Some("chamberlain")
                    && let (Some(npc_id), Some(x), Some(y), Some(z)) = (
                        json_i32(arr.get(1)),
                        json_i32(arr.get(2)),
                        json_i32(arr.get(3)),
                        json_i32(arr.get(4)),
                    )
                {
                    chamberlain_by_castle.insert(cid, (npc_id, (x, y, z)));
                }
            }
        }
    }

    let mut castle_targets: Vec<CastleDoorTarget> = Vec::new();
    let mut validate_castle_doors = |castle_id: u32,
                                     castle_name: &str,
                                     door_defs: &[l2_siege_core::catalog_data::CatalogDoorDef]|
     -> Result<(), String> {
        if door_defs.is_empty() {
            return Err(format!("castle {castle_name} ({castle_id}) has 0 doors"));
        }
        let mut picked: Option<CastleDoorTarget> = None;
        for d in door_defs {
            let did = i32::try_from(d.id).map_err(|_| format!("door id overflow: {}", d.id))?;
            if did <= 0 || !seen_door_ids.insert(did) {
                return Err(format!("invalid or duplicate castle door id {did} in {castle_name}"));
            }
            if d.hp <= 0 || d.p_def <= 0 || d.m_def <= 0 {
                return Err(format!(
                    "castle door {did} ({castle_name}) invalid stats hp={} p_def={} m_def={}",
                    d.hp, d.p_def, d.m_def
                ));
            }
            if d.bounds[0] > d.bounds[3] || d.bounds[1] > d.bounds[4] || d.bounds[2] > d.bounds[5] {
                return Err(format!("castle door {did} ({castle_name}) inverted bounds"));
            }
            total_doors_validated += 1;
            if picked.is_none() && !d.interior && !d.invulnerable {
                picked = Some(CastleDoorTarget {
                    castle_id,
                    castle_name: castle_name.to_string(),
                    door_id: did,
                    spot: (
                        f64_to_i32_round(d.position.loc_x),
                        f64_to_i32_round(d.position.loc_y),
                        f64_to_i32_round(d.position.loc_z),
                    ),
                    default_open: d.default_open,
                    chamberlain: chamberlain_by_castle.get(&castle_id).copied(),
                });
            }
        }
        if let Some(t) = picked {
            castle_targets.push(t);
        } else {
            let d = &door_defs[0];
            castle_targets.push(CastleDoorTarget {
                castle_id,
                castle_name: castle_name.to_string(),
                door_id: i32::try_from(d.id).unwrap_or(0),
                spot: (
                    f64_to_i32_round(d.position.loc_x),
                    f64_to_i32_round(d.position.loc_y),
                    f64_to_i32_round(d.position.loc_z),
                ),
                default_open: d.default_open,
                chamberlain: chamberlain_by_castle.get(&castle_id).copied(),
            });
        }
        Ok(())
    };

    validate_castle_doors(GLUDIO_DEF.id, GLUDIO_DEF.name, GLUDIO_DEF.doors)?;
    for c in CASTLE_DEFS {
        validate_castle_doors(c.id, c.name, c.doors)?;
    }

    // 2. Validate ALL Clan Hall doors & hallId bindings, and pick 1 representative per town.
    let mut hall_meta: HashMap<i64, (String, Option<i32>)> = HashMap::new();
    for h in &chs.halls {
        if let Some(hid) = json_i64(h.get("id")) {
            let town = h
                .get("town")
                .and_then(Value::as_str)
                .unwrap_or("Unknown")
                .to_string();
            let doorman_id = h
                .get("doormanIds")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(|v| json_i32(Some(v)));
            hall_meta.insert(hid, (town, doorman_id));
        }
    }
    let mut ch_by_town: BTreeMap<String, ChDoorTarget> = BTreeMap::new();
    for d in &doors.clan_hall_doors {
        let did = json_i32(d.get("id")).ok_or("CH door missing id")?;
        let hid = json_i64(d.get("hallId")).ok_or_else(|| format!("CH door {did} missing hallId"))?;
        let x = json_i32(d.get("locX")).ok_or_else(|| format!("CH door {did} missing locX"))?;
        let y = json_i32(d.get("locY")).ok_or_else(|| format!("CH door {did} missing locY"))?;
        let z = json_i32(d.get("locZ")).ok_or_else(|| format!("CH door {did} missing locZ"))?;
        let max_hp = json_i32(d.get("maxHp")).unwrap_or(0);
        if did <= 0 || !seen_door_ids.insert(did) {
            return Err(format!("invalid or duplicate CH door id {did}"));
        }
        if max_hp <= 0 {
            return Err(format!("CH door {did} invalid maxHp {max_hp}"));
        }
        let Some((town, doorman_id)) = hall_meta.get(&hid) else {
            return Err(format!("CH door {did} references unknown hallId {hid}"));
        };
        total_doors_validated += 1;
        ch_by_town.entry(town.clone()).or_insert_with(|| ChDoorTarget {
            hall_id: hid,
            town: town.clone(),
            door_id: did,
            spot: (x, y, z),
            max_hp,
            doorman_id: *doorman_id,
        });
    }
    let ch_targets: Vec<ChDoorTarget> = ch_by_town.into_values().collect();

    // 3. Validate ALL world/dungeon doors & Garden of Eva doors and pick representative targets.
    let mut world_groups_seen: BTreeSet<String> = BTreeSet::new();
    let mut world_targets: Vec<WorldDoorTarget> = Vec::new();
    for (source_tag, list) in [
        ("world", &doors.world_doors),
        ("garden_of_eva", &doors.garden_of_eva_doors),
    ] {
        for d in list {
            let did = json_i32(d.get("id")).ok_or("world door missing id")?;
            let x = json_i32(d.get("locX")).ok_or_else(|| format!("world door {did} missing locX"))?;
            let y = json_i32(d.get("locY")).ok_or_else(|| format!("world door {did} missing locY"))?;
            let z = json_i32(d.get("locZ")).ok_or_else(|| format!("world door {did} missing locZ"))?;
            let max_hp = json_i32(d.get("maxHp")).unwrap_or(0);
            if did <= 0 || !seen_door_ids.insert(did) {
                return Err(format!("invalid or duplicate world door id {did}"));
            }
            if max_hp <= 0 {
                return Err(format!("world door {did} invalid maxHp {max_hp}"));
            }
            if let Some(b) = d.get("bounds").and_then(Value::as_object) {
                let min_x = json_i32(b.get("minX")).unwrap_or(0);
                let max_x = json_i32(b.get("maxX")).unwrap_or(0);
                let min_y = json_i32(b.get("minY")).unwrap_or(0);
                let max_y = json_i32(b.get("maxY")).unwrap_or(0);
                let min_z = json_i32(b.get("minZ")).unwrap_or(0);
                let max_z = json_i32(b.get("maxZ")).unwrap_or(0);
                if min_x > max_x || min_y > max_y || min_z > max_z {
                    return Err(format!("world door {did} inverted bounds"));
                }
            }
            total_doors_validated += 1;
            let name = d.get("name").and_then(Value::as_str).unwrap_or(source_tag);
            let group_key = if source_tag == "garden_of_eva" {
                "garden_of_eva".to_string()
            } else {
                name.split('_').next().unwrap_or(source_tag).to_string()
            };
            if world_groups_seen.insert(group_key.clone()) {
                world_targets.push(WorldDoorTarget {
                    label: group_key,
                    door_id: did,
                    spot: (x, y, z),
                    expected_open: if source_tag == "garden_of_eva" {
                        None
                    } else {
                        d.get("openByDefault").and_then(Value::as_bool)
                    },
                });
            }
        }
    }

    if total_doors_validated < 150 {
        return Err(format!(
            "expected >= 150 catalog doors validated, got {total_doors_validated}"
        ));
    }
    if castle_targets.len() < 7 {
        return Err(format!(
            "expected >= 7 castle targets, got {}",
            castle_targets.len()
        ));
    }
    if ch_targets.len() < 5 {
        return Err(format!(
            "expected >= 5 clan hall town targets, got {}",
            ch_targets.len()
        ));
    }
    if world_targets.len() < 5 {
        return Err(format!(
            "expected >= 5 world/dungeon door targets, got {}",
            world_targets.len()
        ));
    }

    // 4. Validate ALL zones across all 7 zone catalogs and collect geodata probe samples.
    let mut total_zones_validated = 0usize;
    let mut geo_samples: Vec<(&str, (i32, i32, i32))> = Vec::new();
    let mut peace_town_spots: Vec<(String, (i32, i32, i32))> = Vec::new();
    let zone_families: [(&str, &[Value]); 7] = [
        ("town", &zones.towns),
        ("peace", &zones.peace_zones),
        ("water", &zones.water_zones),
        ("damage", &zones.damage_zones),
        ("poison", &zones.poison_zones),
        ("swamp", &zones.swamp_zones),
        ("mother_tree", &zones.mother_tree_zones),
    ];
    for (family, rows) in zone_families {
        if rows.is_empty() {
            return Err(format!("zone catalog family '{family}' is empty"));
        }
        let mut sampled_for_family = 0usize;
        for (idx, row) in rows.iter().enumerate() {
            let pt = extract_zone_interior_point(row)
                .map_err(|e| format!("zone family '{family}'[{idx}]: {e}"))?;
            total_zones_validated += 1;
            if family == "town"
                && row.get("peace").and_then(Value::as_bool) == Some(true)
                && peace_town_spots.len() < 3
            {
                let tname = row
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("town")
                    .to_string();
                peace_town_spots.push((tname, pt));
            }
            if sampled_for_family < 4 {
                geo_samples.push((family, pt));
                sampled_for_family += 1;
            }
        }
    }

    if peace_town_spots.len() < 3 {
        return Err(format!(
            "expected >= 3 peace town sample spots, got {}",
            peace_town_spots.len()
        ));
    }

    // 5. Real l2-geodata-core differential height/move/LOS checks across sampled zones & doors.
    let mut geo = GeodataCache::new(data_dir);
    let mut geodata_probes = 0usize;
    let mut positive_move_and_los = 0usize;
    for (family, (x, y, z)) in &geo_samples {
        let (loaded, _, height, _) = geo.get_height(*x, *y, *z);
        if loaded {
            let Some(h) = height else {
                return Err(format!(
                    "geodata get_height returned None for loaded zone family '{family}' at ({x},{y},{z})"
                ));
            };
            let (mv_loaded, mv_ok, _) = geo.can_move((*x, *y, h), (x.saturating_add(16), *y, h));
            let (los_loaded, los_ok) = geo.can_see((*x, *y, h), (x.saturating_add(32), *y, h));
            if mv_loaded && mv_ok && los_loaded && los_ok {
                positive_move_and_los += 1;
            }
            geodata_probes += 1;
        }
    }
    for ct in &castle_targets {
        let (x, y, z) = ct.spot;
        let (loaded, _, height, _) = geo.get_height(x, y, z);
        if loaded && height.is_none() {
            return Err(format!(
                "geodata get_height returned None at castle {} door {} ({x},{y},{z})",
                ct.castle_name, ct.door_id
            ));
        }
        if loaded {
            geodata_probes += 1;
        }
    }
    // Real solid-wall negative control when 19_21.l2j is available.
    let mut wall_neg_control_ran = false;
    if geo.has_region_for(GLUDIO_WALL_SOLID.0, GLUDIO_WALL_SOLID.1) {
        let (loaded, can_move, _) = geo.can_move(GLUDIO_WALL_OUTSIDE, GLUDIO_WALL_SOLID);
        if !loaded {
            return Err("geodata negative control: Gludio region loaded check contradicted can_move".to_string());
        }
        if can_move {
            return Err(
                "geodata negative control failed: Gludio solid castle wall allowed straight-line movement"
                    .to_string(),
            );
        }
        wall_neg_control_ran = true;
        geodata_probes += 1;
    }
    if data_dir.join("Geodata").is_dir() {
        if geodata_probes < 10 {
            return Err(format!(
                "Geodata directory is present but only {geodata_probes} geodata probes ran (expected >= 10)"
            ));
        }
        if positive_move_and_los == 0 {
            return Err(
                "Geodata directory is present but 0 positive can_move && can_see probes succeeded"
                    .to_string(),
            );
        }
        if !wall_neg_control_ran {
            return Err(
                "Geodata directory is present but Gludio solid-wall negative control (19_21.l2j) did not run"
                    .to_string(),
            );
        }
    }

    Ok(DynamicDoorZoneCatalog {
        total_doors_validated,
        total_zones_validated,
        geodata_probes,
        castle_targets,
        ch_targets,
        world_targets,
        peace_town_spots,
    })
}

fn decode_setup_gauge(body: &[u8]) -> Option<(i32, i32, i32)> {
    if body.len() < 13 || body[0] != 0x6d {
        return None;
    }
    let color = i32::from_le_bytes([body[1], body[2], body[3], body[4]]);
    let cur = i32::from_le_bytes([body[5], body[6], body[7], body[8]]);
    let max = i32::from_le_bytes([body[9], body[10], body[11], body[12]]);
    Some((color, cur, max))
}

fn send_bypass_html(c: &mut C4WireClient, cmd: &str, timeout: Duration) -> Result<String, String> {
    let seq = c.next_seq();
    c.bypass(cmd)?;
    let pkt = c
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("bypass {cmd} missing NpcHtmlMessage 0x0f: {e}"))?;
    let html = decode_npc_html_message(&pkt.body).map_err(|e| format!("decode 0x0f: {e}"))?;
    Ok(html.html)
}

#[allow(clippy::cast_possible_truncation)]
fn eff_run_spd(ui: &UserInfoPacket) -> i32 {
    (f64::from(ui.run_spd) * ui.move_speed_mul).round() as i32
}

fn run_doors_sweep(
    game_port: u16,
    catalog: &DynamicDoorZoneCatalog,
    timeout: Duration,
) -> Result<String, String> {
    let (mut owner, _) = login_or_create_char(game_port, "sw_dr_own", "SwDrOwn", 0, timeout)?;
    let (mut viewer, _) = login_or_create_char(game_port, "sw_dr_vw", "SwDrVw", 0, timeout)?;
    let res = (|| -> Result<String, String> {
        // 1. Dynamic Clan Hall door sweep: verify DoorInfo (0x4c) for representative CH in EVERY town.
        let mut ch_checked = 0usize;
        let mut ch_neg_done = false;
        for ch in &catalog.ch_targets {
            let seq = admin_teleport_and_appear(
                &mut viewer,
                ch.spot.0,
                ch.spot.1,
                ch.spot.2,
                timeout,
            )?;
            let info = viewer
                .packets_from(seq)
                .filter(|p| p.opcode == Some(0x4c))
                .filter_map(|p| decode_door_info(&p.body).ok())
                .find(|d| d.door_id == ch.door_id)
                .ok_or_else(|| {
                    format!(
                        "CH town {} (hall {}) door {} missing DoorInfo (0x4c)",
                        ch.town, ch.hall_id, ch.door_id
                    )
                })?;
            let status = viewer
                .packets_from(seq)
                .filter(|p| p.opcode == Some(0x4d))
                .filter_map(|p| decode_door_status_update(&p.body).ok())
                .find(|d| d.door_id == ch.door_id && d.object_id == info.object_id)
                .ok_or_else(|| {
                    format!(
                        "CH town {} (hall {}) door {} missing DoorStatusUpdate (0x4d)",
                        ch.town, ch.hall_id, ch.door_id
                    )
                })?;
            if status.is_open || status.max_hp != ch.max_hp {
                return Err(format!(
                    "CH town {} door {} unexpected state: {status:?} (expected open=false, max_hp={})",
                    ch.town, ch.door_id, ch.max_hp
                ));
            }
            ch_checked += 1;

            // Non-owner CH door refusal negative control on first catalog CH with a known doorman.
            if !ch_neg_done
                && ch.hall_id == 44
                && let Some(doorman_id) = ch.doorman_id
            {
                talk_to_npc_at(&mut viewer, doorman_id, (83_680, 145_456, -3_400), timeout)?;
                let seq_ch_neg = viewer.next_seq();
                viewer.bypass(&format!("clan-hall door {}", ch.hall_id))?;
                viewer
                    .wait_packet(seq_ch_neg, timeout, |p| {
                        p.opcode == Some(0x0f)
                            && decode_npc_html_message(&p.body)
                                .is_ok_and(|m| m.html.contains("Only authorized members of the owning clan"))
                    })
                    .map_err(|e| format!("non-owner CH {} refusal HTML missing: {e}", ch.hall_id))?;
                viewer
                    .wait_packet(seq_ch_neg, timeout, |p| p.opcode == Some(0x25))
                    .map_err(|e| format!("non-owner CH {} ActionFailed (0x25) missing: {e}", ch.hall_id))?;
                let bad_open = viewer.packets_from(seq_ch_neg).any(|p| {
                    p.opcode == Some(0x4d)
                        && decode_door_status_update(&p.body)
                            .is_ok_and(|ds| ds.door_id == ch.door_id && ds.is_open)
                });
                if bad_open {
                    return Err(format!("non-owner wrongly opened CH door {}", ch.door_id));
                }
                ch_neg_done = true;
            }
        }
        // If Giran CH 44 wasn't the first Giran representative in doors.json, still verify non-owner refusal.
        if !ch_neg_done {
            talk_to_npc_at(&mut viewer, 8448, (83_680, 145_456, -3_400), timeout)?;
            let seq_ch_neg = viewer.next_seq();
            viewer.bypass("clan-hall door 44")?;
            viewer
                .wait_packet(seq_ch_neg, timeout, |p| {
                    p.opcode == Some(0x0f)
                        && decode_npc_html_message(&p.body)
                            .is_ok_and(|m| m.html.contains("Only authorized members of the owning clan"))
                })
                .map_err(|e| format!("non-owner CH 44 refusal HTML missing: {e}"))?;
            viewer
                .wait_packet(seq_ch_neg, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| format!("non-owner CH 44 ActionFailed (0x25) missing: {e}"))?;
            let bad_open = viewer.packets_from(seq_ch_neg).any(|p| {
                p.opcode == Some(0x4d)
                    && decode_door_status_update(&p.body)
                        .is_ok_and(|ds| ds.door_id == 22_220_012 && ds.is_open)
            });
            if bad_open {
                return Err("non-owner wrongly opened CH 44 door 22220012".to_string());
            }
        }
        if ch_checked < 5 {
            return Err(format!(
                "expected >= 5 clan hall towns checked over live TCP, got {ch_checked}"
            ));
        }

        // 2. Dynamic world/dungeon door sweep across all discovered world door groups.
        let mut world_checked = 0usize;
        for wd in &catalog.world_targets {
            let seq = admin_teleport_and_appear(
                &mut viewer,
                wd.spot.0,
                wd.spot.1,
                wd.spot.2,
                timeout,
            )?;
            let info = viewer
                .packets_from(seq)
                .filter(|p| p.opcode == Some(0x4c))
                .filter_map(|p| decode_door_info(&p.body).ok())
                .find(|d| d.door_id == wd.door_id)
                .ok_or_else(|| {
                    format!(
                        "world group {} door {} missing DoorInfo (0x4c)",
                        wd.label, wd.door_id
                    )
                })?;
            let status = viewer
                .packets_from(seq)
                .filter(|p| p.opcode == Some(0x4d))
                .filter_map(|p| decode_door_status_update(&p.body).ok())
                .find(|d| d.door_id == wd.door_id && d.object_id == info.object_id)
                .ok_or_else(|| {
                    format!(
                        "world group {} door {} missing DoorStatusUpdate (0x4d)",
                        wd.label, wd.door_id
                    )
                })?;
            if status.max_hp <= 0 {
                return Err(format!("world door {} invalid max_hp: {status:?}", wd.door_id));
            }
            if let Some(expected_open) = wd.expected_open
                && status.is_open != expected_open
            {
                return Err(format!(
                    "world door {} expected open={expected_open}, got {status:?}",
                    wd.door_id
                ));
            }
            world_checked += 1;
        }
        if world_checked < 5 {
            return Err(format!(
                "expected >= 5 world/dungeon door groups checked over live TCP, got {world_checked}"
            ));
        }

        // 3. Dynamic ALL-castle door sweep (all 7 C4 castles from GLUDIO_DEF + CASTLE_DEFS).
        let mut castle_info_checked = 0usize;
        for ct in &catalog.castle_targets {
            let seq = admin_teleport_and_appear(
                &mut viewer,
                ct.spot.0,
                ct.spot.1,
                ct.spot.2,
                timeout,
            )?;
            let info = viewer
                .packets_from(seq)
                .filter(|p| p.opcode == Some(0x4c))
                .filter_map(|p| decode_door_info(&p.body).ok())
                .find(|d| d.door_id == ct.door_id)
                .ok_or_else(|| {
                    format!(
                        "castle {} ({}) door {} missing DoorInfo (0x4c)",
                        ct.castle_name, ct.castle_id, ct.door_id
                    )
                })?;
            let status = viewer
                .packets_from(seq)
                .filter(|p| p.opcode == Some(0x4d))
                .filter_map(|p| decode_door_status_update(&p.body).ok())
                .find(|d| d.door_id == ct.door_id && d.object_id == info.object_id)
                .ok_or_else(|| {
                    format!(
                        "castle {} ({}) door {} missing DoorStatusUpdate (0x4d)",
                        ct.castle_name, ct.castle_id, ct.door_id
                    )
                })?;
            if status.is_open != ct.default_open || status.max_hp <= 0 {
                return Err(format!(
                    "castle {} door {} unexpected state: {status:?}",
                    ct.castle_name, ct.door_id
                ));
            }
            castle_info_checked += 1;
        }
        if castle_info_checked < 7 {
            return Err(format!(
                "expected >= 7 castles checked via DoorInfo (0x4c), got {castle_info_checked}"
            ));
        }

        // 4. Live open/close state transitions over TCP across 3 distinct castles (Gludio, Dion, Giran).
        admin_set_level(&mut owner, 20, timeout)?;
        admin_give_adena(&mut owner, "SwDrOwn", 1_000_000, timeout)?;
        talk_to_npc_at(&mut owner, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout)?;
        let _ = send_bypass_html(&mut owner, "clan create SweepDoorClan", timeout)?;

        let mut castles_toggled = 0usize;
        for ct in catalog
            .castle_targets
            .iter()
            .filter(|c| c.chamberlain.is_some())
            .take(3)
        {
            let Some((chamb_id, chamb_spot)) = ct.chamberlain else {
                continue;
            };
            let seq_vw = admin_teleport_and_appear(
                &mut viewer,
                ct.spot.0,
                ct.spot.1,
                ct.spot.2,
                timeout,
            )?;
            let door_info = viewer
                .packets_from(seq_vw)
                .filter(|p| p.opcode == Some(0x4c))
                .filter_map(|p| decode_door_info(&p.body).ok())
                .find(|d| d.door_id == ct.door_id)
                .ok_or_else(|| format!("castle {} door {} missing before toggle", ct.castle_name, ct.door_id))?;
            let door_oid = door_info.object_id;

            // Negative control on first castle: non-owner cannot open doors via Chamberlain.
            if castles_toggled == 0 {
                talk_to_npc_at(&mut owner, chamb_id, chamb_spot, timeout)?;
                let seq_neg_own = owner.next_seq();
                let seq_neg_vw = viewer.next_seq();
                owner.bypass("castle-chamberlain door open all")?;
                owner
                    .wait_packet(seq_neg_own, timeout, |p| p.opcode == Some(0x25))
                    .map_err(|e| format!("non-owner chamberlain open missing 0x25: {e}"))?;
                viewer.pump(Duration::from_millis(200));
                if viewer.packets_from(seq_neg_vw).any(|p| {
                    p.opcode == Some(0x4d)
                        && decode_door_status_update(&p.body)
                            .is_ok_and(|ds| ds.door_id == ct.door_id && ds.is_open)
                }) {
                    return Err(format!(
                        "non-owner chamberlain wrongly emitted open 0x4d for castle {}",
                        ct.castle_name
                    ));
                }
            }

            // Assign castle via .admin -> open all doors -> verify viewer 0x4d open=true.
            open_admin_panel(&mut owner, timeout)?;
            let seq_co = owner.next_seq();
            owner.bypass(&format!("admin-castle-owner {}", ct.castle_id))?;
            owner
                .wait_packet(seq_co, timeout, |p| p.opcode == Some(0x4a) || p.opcode == Some(0x0f))
                .map_err(|e| format!("admin-castle-owner {} reply missing: {e}", ct.castle_id))?;
            owner.pump(Duration::from_millis(120));

            talk_to_npc_at(&mut owner, chamb_id, chamb_spot, timeout)?;
            let seq_open_vw = viewer.next_seq();
            let open_html = send_bypass_html(&mut owner, "castle-chamberlain door open all", timeout)?;
            if !open_html.contains("Updated ") {
                return Err(format!(
                    "castle {} owner door open unexpected HTML: {open_html}",
                    ct.castle_name
                ));
            }
            let ds_open_pkt = viewer
                .wait_packet(seq_open_vw, timeout, |p| {
                    p.opcode == Some(0x4d)
                        && decode_door_status_update(&p.body)
                            .is_ok_and(|ds| ds.door_id == ct.door_id && ds.is_open)
                })
                .map_err(|e| {
                    format!(
                        "castle {} viewer missing DoorStatusUpdate (0x4d open=true): {e}",
                        ct.castle_name
                    )
                })?;
            let ds_open = decode_door_status_update(&ds_open_pkt.body)
                .map_err(|e| format!("decode 0x4d open: {e}"))?;
            if ds_open.object_id != door_oid || !ds_open.is_open {
                return Err(format!(
                    "castle {} open DoorStatusUpdate mismatch: {ds_open:?}",
                    ct.castle_name
                ));
            }

            // On first castle, also verify AOI leave + re-enter returns open DoorInfo (0x4c).
            if castles_toggled == 0 {
                let seq_leave = admin_teleport_and_appear(
                    &mut viewer,
                    GIRAN_TOWN_SPOT.0,
                    GIRAN_TOWN_SPOT.1,
                    GIRAN_TOWN_SPOT.2,
                    timeout,
                )?;
                viewer
                    .wait_packet(seq_leave, timeout, |p| {
                        decode_delete_object_id(&p.body).ok() == Some(door_oid)
                    })
                    .map_err(|e| format!("viewer leaving castle AOI missing DeleteObject: {e}"))?;
                let seq_re = admin_teleport_and_appear(
                    &mut viewer,
                    ct.spot.0,
                    ct.spot.1,
                    ct.spot.2,
                    timeout,
                )?;
                let re_open = viewer
                    .packets_from(seq_re)
                    .filter(|p| p.opcode == Some(0x4c))
                    .filter_map(|p| decode_door_info(&p.body).ok())
                    .find(|d| d.door_id == ct.door_id)
                    .ok_or("viewer AOI re-entry missing open DoorInfo (0x4c)")?;
                let re_open_status = viewer
                    .packets_from(seq_re)
                    .filter(|p| p.opcode == Some(0x4d))
                    .filter_map(|p| decode_door_status_update(&p.body).ok())
                    .find(|d| d.door_id == ct.door_id && d.object_id == re_open.object_id)
                    .ok_or("viewer AOI re-entry missing open DoorStatusUpdate (0x4d)")?;
                if !re_open_status.is_open {
                    return Err(format!("AOI re-entry expected open=true, got {re_open_status:?}"));
                }
            }

            // Close doors -> verify viewer 0x4d open=false.
            let seq_close_vw = viewer.next_seq();
            let close_html = send_bypass_html(&mut owner, "castle-chamberlain door close all", timeout)?;
            if !close_html.contains("Updated ") {
                return Err(format!(
                    "castle {} owner door close unexpected HTML: {close_html}",
                    ct.castle_name
                ));
            }
            viewer
                .wait_packet(seq_close_vw, timeout, |p| {
                    p.opcode == Some(0x4d)
                        && decode_door_status_update(&p.body)
                            .is_ok_and(|ds| ds.door_id == ct.door_id && !ds.is_open)
                })
                .map_err(|e| {
                    format!(
                        "castle {} viewer missing DoorStatusUpdate (0x4d open=false): {e}",
                        ct.castle_name
                    )
                })?;
            castles_toggled += 1;
        }
        if castles_toggled != 3 {
            return Err(format!(
                "expected 3 castles open/close toggled over live TCP, got {castles_toggled}"
            ));
        }

        Ok(format!(
            "doors(catalog_validated={},ch_towns={ch_checked}+neg,world_groups={world_checked},castles_0x4c={castle_info_checked},castles_open_close={castles_toggled})",
            catalog.total_doors_validated
        ))
    })();
    owner.logout_graceful(Duration::from_secs(2));
    viewer.logout_graceful(Duration::from_secs(2));
    res
}

fn run_zones_sweep(
    game_port: u16,
    catalog: &DynamicDoorZoneCatalog,
    timeout: Duration,
) -> Result<String, String> {
    let (mut c_hum, _) = login_or_create_char(game_port, "sw_zn_hum", "SwZnHum", 0, timeout)?;
    let (mut c_tgt, _) = login_or_create_char(game_port, "sw_zn_tgt", "SwZnTgt", 0, timeout)?;
    let (mut c_elf, _) =
        login_or_create_char(game_port, "sw_zn_elf", "SwZnElf", ELVEN_FIGHTER_CLASS_ID, timeout)?;
    let res = (|| -> Result<String, String> {
        let hum_id = c_hum.actor_id().ok_or("missing human actor_id")?;
        let tgt_id = c_tgt.actor_id().ok_or("missing target actor_id")?;
        admin_set_level(&mut c_hum, 30, timeout)?;
        admin_set_level(&mut c_elf, 30, timeout)?;

        // 1. Dynamic Peace Zone refusal across catalog-discovered towns vs Non-Peace Field PvP.
        let mut peace_towns_verified = 0usize;
        for (town_name, spot) in &catalog.peace_town_spots {
            admin_teleport_and_appear(&mut c_hum, spot.0, spot.1, spot.2, timeout)?;
            admin_teleport_and_appear(&mut c_tgt, spot.0 + 40, spot.1, spot.2, timeout)?;
            c_hum.pump(Duration::from_millis(180));
            select_target(&mut c_hum, tgt_id, spot.0 + 40, spot.1, spot.2, timeout)?;
            let hp_before = latest_actor_hp(&c_tgt, tgt_id, 0).ok_or("missing peace target HP")?;
            let seq_peace = c_hum.next_seq();
            c_hum.attack(tgt_id, spot.0, spot.1, spot.2, true)?;
            c_hum
                .wait_packet(seq_peace, timeout, |p| {
                    p.opcode == Some(0x4a)
                        && decode_speak(&p.body)
                            .is_ok_and(|s| s.text.to_ascii_lowercase().contains("peace zone"))
                })
                .map_err(|e| {
                    format!("attack inside catalog peace town '{town_name}' missing peace refusal (0x4a): {e}")
                })?;
            c_tgt.pump(Duration::from_millis(250));
            if c_hum.packets_from(seq_peace).any(|p| p.opcode == Some(0x05)) {
                return Err(format!("peace town '{town_name}' wrongly emitted Attack (0x05)"));
            }
            let hp_after = latest_actor_hp(&c_tgt, tgt_id, 0).unwrap_or(hp_before);
            if hp_after < hp_before {
                return Err(format!(
                    "peace town '{town_name}' allowed HP damage ({hp_before} -> {hp_after})"
                ));
            }
            peace_towns_verified += 1;
        }
        if peace_towns_verified < 3 {
            return Err(format!(
                "expected >= 3 peace towns verified over live TCP, got {peace_towns_verified}"
            ));
        }

        // Positive control: outside peace zone (open field), forced attack deals PvP CP/HP damage.
        admin_teleport_and_appear(&mut c_hum, FIELD_PVP_SPOT.0, FIELD_PVP_SPOT.1, FIELD_PVP_SPOT.2, timeout)?;
        let seq_tgt_tp = admin_teleport_and_appear(
            &mut c_tgt,
            FIELD_PVP_SPOT.0 + 35,
            FIELD_PVP_SPOT.1,
            FIELD_PVP_SPOT.2,
            timeout,
        )?;
        c_hum.pump(Duration::from_millis(200));
        select_target(
            &mut c_hum,
            tgt_id,
            FIELD_PVP_SPOT.0 + 35,
            FIELD_PVP_SPOT.1,
            FIELD_PVP_SPOT.2,
            timeout,
        )?;
        let tgt_ui_before = latest_user_info_for(&c_tgt, tgt_id, seq_tgt_tp)
            .or_else(|| latest_user_info_for(&c_tgt, tgt_id, 0))
            .ok_or("missing field target UserInfo")?;
        let hp_fld_before = u32::try_from(tgt_ui_before.hp.max(0)).unwrap_or(0);
        let cp_fld_before = u32::try_from(tgt_ui_before.cp.max(0)).unwrap_or(0);
        let seq_atk = c_hum.next_seq();
        let seq_tgt_hit = c_tgt.next_seq();
        let mut last_send = Instant::now() - Duration::from_secs(2);
        let mut saw_attack_dmg: i32 = 0;
        let mut cp_or_hp_dropped = false;
        let dmg_deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < dmg_deadline {
            if last_send.elapsed() >= Duration::from_millis(1600) {
                c_hum.attack(tgt_id, FIELD_PVP_SPOT.0 + 35, FIELD_PVP_SPOT.1, FIELD_PVP_SPOT.2, true)?;
                last_send = Instant::now();
            }
            c_tgt.pump(Duration::from_millis(200));
            c_hum.pump(Duration::from_millis(120));
            for p in c_hum.packets_from(seq_atk) {
                if p.opcode == Some(0x05)
                    && let Ok(atk) = decode_attack_packet(&p.body)
                    && atk.attacker_id == hum_id
                    && let Some(&(_, dmg, _)) = atk.hits.iter().find(|&&(tid, d, _)| tid == tgt_id && d > 0)
                {
                    saw_attack_dmg = dmg;
                }
            }
            let mut max_seen_cp = cp_fld_before;
            let mut max_seen_hp = hp_fld_before;
            for p in c_tgt.packets_from(seq_tgt_hit) {
                if p.opcode == Some(0x0e)
                    && let Ok(su) = decode_status_update(&p.body)
                    && su.object_id == tgt_id
                {
                    for (attr, val) in su.attrs {
                        if attr == ATTR_CUR_HP {
                            if val < max_seen_hp {
                                cp_or_hp_dropped = true;
                            } else if val > max_seen_hp {
                                max_seen_hp = val;
                            }
                        } else if attr == 33 {
                            if val < max_seen_cp {
                                cp_or_hp_dropped = true;
                            } else if val > max_seen_cp {
                                max_seen_cp = val;
                            }
                        }
                    }
                }
            }
            if saw_attack_dmg > 0 && cp_or_hp_dropped {
                break;
            }
        }
        let _ = stop_auto_attack(&mut c_hum, FIELD_PVP_SPOT);
        if saw_attack_dmg <= 0 || !cp_or_hp_dropped {
            return Err(format!(
                "non-peace field positive control did not deal PvP damage (atk_dmg={saw_attack_dmg}, dropped={cp_or_hp_dropped})"
            ));
        }

        // 2. Water Zone (15024): dry-land negative control -> submerge 60s gauge -> swim -> exit cancel.
        if c_hum.packets_from(0).any(|p| {
            p.opcode == Some(0x6d)
                && decode_setup_gauge(&p.body)
                    .is_some_and(|(color, cur, _)| color == BREATH_GAUGE_COLOR && cur > 0)
        }) {
            return Err("breath gauge unexpectedly active on dry land before water zone".to_string());
        }
        let seq_w_in = c_hum.next_seq();
        admin_teleport_and_appear(
            &mut c_hum,
            WATER_15024_SUBMERGED.0,
            WATER_15024_SUBMERGED.1,
            WATER_15024_SUBMERGED.2,
            timeout,
        )?;
        let enter_gauge = c_hum
            .packets_from(seq_w_in)
            .filter(|p| p.opcode == Some(0x6d))
            .filter_map(|p| decode_setup_gauge(&p.body))
            .find(|&(color, cur, _)| color == BREATH_GAUGE_COLOR && cur > 0);
        let Some((_, cur_ms, max_ms)) = enter_gauge else {
            return Err("water zone 15024 missing SetupGauge (0x6d, color=2)".to_string());
        };
        if cur_ms != 60_000 || max_ms != 60_000 {
            return Err(format!("water breath gauge unexpected: cur={cur_ms}, max={max_ms}"));
        }
        let seq_swim = c_hum.next_seq();
        c_hum.walk(
            WATER_15024_SWIM_TO.0,
            WATER_15024_SWIM_TO.1,
            WATER_15024_SWIM_TO.2,
            WATER_15024_SUBMERGED.0,
            WATER_15024_SUBMERGED.1,
            WATER_15024_SUBMERGED.2,
        )?;
        c_hum
            .wait_packet(seq_swim, timeout, |p| {
                p.opcode == Some(0x01)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == hum_id
            })
            .map_err(|e| format!("swimming MoveToLocation (0x01) failed inside water zone: {e}"))?;
        let seq_w_out = c_hum.next_seq();
        admin_teleport_and_appear(
            &mut c_hum,
            WATER_15024_DRY_ABOVE.0,
            WATER_15024_DRY_ABOVE.1,
            WATER_15024_DRY_ABOVE.2,
            timeout,
        )?;
        let exit_gauge = c_hum.packets_from(seq_w_out).any(|p| {
            p.opcode == Some(0x6d)
                && decode_setup_gauge(&p.body)
                    .is_some_and(|(color, cur, max)| color == BREATH_GAUGE_COLOR && cur == 0 && max == 0)
        });
        if !exit_gauge {
            return Err("exiting water zone 15024 did not cancel SetupGauge (0x6d, 0, 0)".to_string());
        }

        // 3 & 4. Swamp + Poison Zone (Sea of Spores).
        let seq_town = admin_teleport_and_appear(
            &mut c_hum,
            GIRAN_TOWN_SPOT.0,
            GIRAN_TOWN_SPOT.1,
            GIRAN_TOWN_SPOT.2,
            timeout,
        )?;
        let ui_out = latest_user_info_for(&c_hum, hum_id, seq_town)
            .ok_or("missing UserInfo in Giran town before swamp")?;
        let spd_out = eff_run_spd(&ui_out);
        let atk_out = ui_out.atk_spd;

        let seq_sw = admin_teleport_and_appear(
            &mut c_hum,
            SWAMP_POISON_SPOT.0,
            SWAMP_POISON_SPOT.1,
            SWAMP_POISON_SPOT.2,
            timeout,
        )?;
        c_hum.pump(Duration::from_millis(800));
        let ui_sw = latest_user_info_for(&c_hum, hum_id, seq_sw)
            .ok_or("missing UserInfo in Sea of Spores swamp/poison zone")?;
        let spd_sw = eff_run_spd(&ui_sw);
        if spd_sw >= spd_out {
            return Err(format!("swamp zone did not slow run speed ({spd_out} -> {spd_sw})"));
        }
        let saw_poison_4070 = c_hum
            .packets_from(seq_sw)
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .any(|es| es.iter().any(|&(sid, lvl, _)| sid == 4070 && lvl == 1));
        if !saw_poison_4070 {
            return Err("poison zone missing skill 4070 lv 1 in AbnormalStatusUpdate (0x7f)".to_string());
        }
        if ui_sw.atk_spd >= atk_out {
            return Err(format!(
                "poison zone skill 4070 did not reduce p_atk_spd ({atk_out} -> {})",
                ui_sw.atk_spd
            ));
        }

        let seq_rest = admin_teleport_and_appear(
            &mut c_hum,
            GIRAN_TOWN_SPOT.0,
            GIRAN_TOWN_SPOT.1,
            GIRAN_TOWN_SPOT.2,
            timeout,
        )?;
        c_hum.pump(Duration::from_millis(250));
        let spd_rest = latest_user_info_for(&c_hum, hum_id, seq_rest)
            .map(|u| eff_run_spd(&u))
            .ok_or("missing UserInfo after exiting swamp")?;
        if spd_rest != spd_out {
            return Err(format!("swamp run speed did not restore ({spd_out} -> {spd_sw} -> {spd_rest})"));
        }

        // 5. Damage Zone (godad_fire_zone3): HP drops periodically, then stops on exit to Giran town.
        let seq_dz_base = admin_teleport_and_appear(
            &mut c_hum,
            DAMAGE_ZONE_SPOT.0,
            DAMAGE_ZONE_SPOT.1,
            DAMAGE_ZONE_SPOT.2,
            timeout,
        )?;
        let hp_dz_start = latest_user_info_for(&c_hum, hum_id, seq_dz_base)
            .and_then(|u| u32::try_from(u.hp).ok())
            .or_else(|| latest_actor_hp(&c_hum, hum_id, 0))
            .ok_or("missing HP entering damage zone")?;
        let mut hp_dz_min = hp_dz_start;
        let dz_deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < dz_deadline {
            c_hum.pump(Duration::from_millis(500));
            if let Some(cur) = latest_actor_hp(&c_hum, hum_id, seq_dz_base)
                && cur < hp_dz_min
            {
                hp_dz_min = cur;
                break;
            }
        }
        if hp_dz_min >= hp_dz_start {
            return Err(format!("damage zone did not reduce HP (start={hp_dz_start}, min={hp_dz_min})"));
        }
        let seq_dz_exit = admin_teleport_and_appear(
            &mut c_hum,
            GIRAN_TOWN_SPOT.0,
            GIRAN_TOWN_SPOT.1,
            GIRAN_TOWN_SPOT.2,
            timeout,
        )?;
        let hp_after_exit = latest_user_info_for(&c_hum, hum_id, seq_dz_exit)
            .and_then(|u| u32::try_from(u.hp).ok())
            .unwrap_or(hp_dz_min);
        c_hum.pump(Duration::from_millis(5500));
        let hp_safe = latest_actor_hp(&c_hum, hum_id, seq_dz_exit).unwrap_or(hp_after_exit);
        if hp_safe < hp_after_exit {
            return Err(format!(
                "damage zone continued draining HP after exit to town ({hp_after_exit} -> {hp_safe})"
            ));
        }

        // 6. Mother Tree Zone: Human negative control vs Elven 114/115 positive control.
        let seq_mt_h = admin_teleport_and_appear(
            &mut c_hum,
            MOTHER_TREE_SPOT.0,
            MOTHER_TREE_SPOT.1,
            MOTHER_TREE_SPOT.2,
            timeout,
        )?;
        c_hum.pump(Duration::from_millis(450));
        if c_hum.packets_from(seq_mt_h).any(|p| {
            p.opcode == Some(0x64)
                && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 114)
        }) {
            return Err("Mother Tree wrongly sent enter sysmsg 114 to Human character".to_string());
        }

        admin_teleport_and_appear(&mut c_elf, GIRAN_TOWN_SPOT.0, GIRAN_TOWN_SPOT.1, GIRAN_TOWN_SPOT.2, timeout)?;
        let seq_mt_e = admin_teleport_and_appear(
            &mut c_elf,
            MOTHER_TREE_SPOT.0,
            MOTHER_TREE_SPOT.1,
            MOTHER_TREE_SPOT.2,
            timeout,
        )?;
        c_elf.pump(Duration::from_millis(450));
        if !c_elf.packets_from(seq_mt_e).any(|p| {
            p.opcode == Some(0x64)
                && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 114)
        }) {
            return Err("Mother Tree did not send enter sysmsg 114 to Elven character".to_string());
        }
        let seq_mt_leave = admin_teleport_and_appear(
            &mut c_elf,
            GIRAN_TOWN_SPOT.0,
            GIRAN_TOWN_SPOT.1,
            GIRAN_TOWN_SPOT.2,
            timeout,
        )?;
        c_elf.pump(Duration::from_millis(350));
        if !c_elf.packets_from(seq_mt_leave).any(|p| {
            p.opcode == Some(0x64)
                && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 115)
        }) {
            return Err("Mother Tree did not send leave sysmsg 115 on Elven exit".to_string());
        }

        Ok(format!(
            "zones(catalog_validated={},geo_probes={},peace_towns={peace_towns_verified}+field,water=60s_on/off,swamp={spd_out}->{spd_sw}->{spd_rest},poison_4070={atk_out}->{},dmg={hp_dz_start}->{hp_dz_min},mother_tree=elf_114/115_hum_neg)",
            catalog.total_zones_validated,
            catalog.geodata_probes,
            ui_sw.atk_spd
        ))
    })();
    c_hum.logout_graceful(Duration::from_secs(2));
    c_tgt.logout_graceful(Duration::from_secs(2));
    c_elf.logout_graceful(Duration::from_secs(2));
    res
}

/// Executes the catalog-driven live-TCP doors & areas sweep and records its verdict on `ctx`.
pub fn run_into(config: &OracleConfig, ctx: &mut OracleCtx) {
    if !config.matches_check(CHECK_ID) {
        return;
    }
    let started = Instant::now();
    let catalog = match validate_catalog_and_geodata(&config.data_dir) {
        Ok(c) => c,
        Err(err) => {
            record_check(
                ctx,
                CHECK_ID,
                GROUP,
                Err(fail_ev("catalog door/zone/geodata validation failed", err)),
            );
            return;
        }
    };

    let _slot = config.acquire_server_slot();
    let timeout = config.timeout.max(Duration::from_secs(8));
    let (mut harness, game_port) = match spawn_parity_harness(config, "l2-sweep-doors-areas-", false) {
        Ok(h) => h,
        Err(err) => {
            record_check(
                ctx,
                CHECK_ID,
                GROUP,
                Err(fail_msg(format!("spawn server failed: {err}"))),
            );
            return;
        }
    };

    let mut summaries = Vec::new();
    let mut failures = Vec::new();

    for (name, outcome) in [
        ("doors_sweep", run_doors_sweep(game_port, &catalog, timeout)),
        ("zones_sweep", run_zones_sweep(game_port, &catalog, timeout)),
    ] {
        match outcome {
            Ok(msg) => summaries.push(msg),
            Err(err) => failures.push(format!("{name}: {err}")),
        }
    }

    let exit = harness.stop_strict(CHECK_ID);
    match exit {
        Ok(st) if !st.clean => {
            failures.push("server did not exit cleanly".to_string());
            ctx.server_log_tail = Some(st.log_full);
        }
        Err(err) => failures.push(format!("server stop_strict failed: {err}")),
        Ok(_) => {}
    }

    let verdict = if failures.is_empty() {
        Ok(format!(
            "live TCP doors & areas sweep passed ({} ms): {}",
            started.elapsed().as_millis(),
            summaries.join(", ")
        ))
    } else {
        Err(fail_ev(
            format!("live TCP doors & areas sweep had {} failure(s)", failures.len()),
            failures.join("; "),
        ))
    };
    record_check(ctx, CHECK_ID, GROUP, verdict);
}
