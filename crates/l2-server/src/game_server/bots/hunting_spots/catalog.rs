//! Build the SpotService grid once. All explicit spawn points and territory
//! instances feed the floor split, edge joins, density and area estimates.
//! A floor may contain several species. Keep a separate combat template for
//! each of them while sharing capacity across every species and legacy anchor.
use super::*;
use crate::{data_loader::SpawnPeriod, game_server::npc_world};
use l2_bot_ai_planning_core::spot_table_math::{SpawnBuildItem, build_spots_from_spawns};
use l2_bot_ops_core::leveling_routes::room_for_spot;
use l2_cold_world_core::rewards::calc_acquired_exp;
use l2_hot_combat_core::CombatRng;
use l2_hot_world_core::aggro_rules::{SOCIAL_ASSIST_MAX_Z_DIFFERENCE, is_town_guard};
use std::collections::HashMap;

pub(super) const CELL: i32 = 6000;

#[derive(Clone, Debug, Default)]
pub(in crate::game_server::bots) struct Habitat {
    pub pulls: Option<std::sync::Arc<Pulls>>,
    // Zero identifies a synthetic/external spot without a grid membership.
    pub field: usize,
    pub ground: Ground,
    pub band: Band,
    pub room: usize,
    pub density: u32,
    pub species: u32,
    pub production: f64,
}

/// The level window is the mean ± one standard deviation with four
/// levels of tolerance. Keep only its integral bounds on the spawn side.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::game_server::bots) struct Band {
    pub x: i32,
    pub y: i32,
    pub min: i32,
    pub max: i32,
    pub start: u8,
    pub end: u8,
}
impl Band {
    fn new(cell: &l2_bot_ai_planning_core::spot_table_math::BuiltSpot) -> Self {
        let (levels, counts): (Vec<_>, Vec<_>) = cell
            .level_counts
            .iter()
            .map(|c| (f64::from(c.level), f64::from(c.count)))
            .unzip();
        let (lo, hi) = l2_bot_ai_planning_core::spot_table_math::level_mix(
            &levels,
            &counts,
            cell.min_level.into(),
            cell.max_level.into(),
        );
        Self {
            x: cell.center_x as i32,
            y: cell.center_y as i32,
            min: cell.min_level,
            max: cell.max_level,
            start: (lo - 4.).ceil().max(1.) as u8,
            end: (hi + 4.).floor().min(100.) as u8,
        }
    }
}

pub(in crate::game_server::bots) fn huntable(t: &NpcTemplate, clan: &str) -> bool {
    t.kind == "Monster"
        && t.level > 0
        && t.exp.is_finite()
        && t.exp > 0.
        && !is_town_guard(&t.kind, &t.name, None)
        && l2_bot_ai_core::combat_policy::hunting_can_hunt(t.raid_boss, &t.name, clan, &t.title)
}

fn spot(
    t: &NpcTemplate,
    key: String,
    at: &SpawnBuildItem,
    habitat: Habitat,
    area: Option<f64>,
) -> BotSpot {
    let scale = t.strong_type_max_hp_mul;
    BotSpot {
        key,
        x: at.x as i32,
        y: at.y as i32,
        z: at.z as i32,
        npc_id: t.self_id,
        npc_name: t.name.clone(),
        npc_level: t.level as f64,
        npc_exp: calc_acquired_exp(t.level, t.exp) * scale,
        npc_sp: t.sp as f64 * scale,
        npc_max_hp: t.effective_max_hp(),
        spacing: l2_cold_resolver_core::bg_resolver_core::solo_walk_ms(
            habitat.density.max(1) as f64,
            1000.,
            area,
            0.,
        ),
        habitat,
    }
}

pub(in crate::game_server::bots) fn build_spots(world: &LoadedWorldData) -> Vec<BotSpot> {
    let areas = &world.areas;
    let (inputs, old_anchors, legacy_len) = spawn_inputs(world, areas);
    let grid = grid(&inputs);
    let mut old = vec![None; legacy_len];
    let mut extra = Vec::new();
    let joiners = pulls::joiners(world);
    for (field, cell) in grid.spots.iter().enumerate() {
        let ground = areas.ground(cell);
        let band = Band::new(cell);
        let room = room_for_spot(0., cell.density as f64) as usize;
        // Select one real arrival point per species, closest to its cell centre.
        let mut by_species = std::collections::BTreeMap::new();
        for &record in &cell.record_indices {
            let r = record as usize;
            let point = &inputs[r];
            if world.zones.is_in_peace_zone(point.x, point.y, Some(point.z as i32)) {
                continue;
            }
            let distance = (point.x - cell.center_x).powi(2) + (point.y - cell.center_y).powi(2);
            let slot = by_species.entry(point.self_id as u32).or_insert((
                r,
                f64::INFINITY,
                0.,
                Vec::new(),
                0u32,
            ));
            if distance < slot.1 {
                slot.0 = r;
                slot.1 = distance;
            }
            slot.2 += point.production;
            slot.4 += 1;
            if let Some(&ordinal) = old_anchors.get(&r) {
                slot.3.push((ordinal, r));
            }
        }
        let mut packs = pulls::annotate(world, cell, &inputs, by_species.keys().copied(), &joiners);
        for (id, (r, _, production, aliases, species)) in by_species {
            let t = &world.npc_templates[&id];
            let habitat = Habitat {
                field: field + 1,
                pulls: packs.remove(&id),
                ground,
                band,
                room,
                density: cell.density,
                species,
                production,
            };
            if aliases.is_empty() {
                let key = format!("native_grid_{id}_{}_v2", cell.id);
                extra.push(spot(t, key, &inputs[r], habitat, cell.spawn_area));
            } else {
                for (ordinal, record) in aliases {
                    old[ordinal] = Some(spot(
                        t,
                        format!("native_spot_{id}_{ordinal}"),
                        &inputs[record],
                        habitat.clone(),
                        cell.spawn_area,
                    ));
                }
            }
        }
    }
    let mut result: Vec<_> = old.into_iter().flatten().collect();
    result.extend(extra);
    result
}

fn spawn_inputs(
    world: &LoadedWorldData,
    areas: &areas::Areas,
) -> (Vec<SpawnBuildItem>, HashMap<usize, usize>, usize) {
    let mut inputs = Vec::new();
    let mut old_anchors = HashMap::new();
    let mut legacy_len = 0;
    for (area_idx, area) in world.npc_spawns.iter().enumerate() {
        for (def_idx, spawn) in area.spawns.iter().enumerate() {
            let Some(t) = world.npc_templates.get(&spawn.self_id) else {
                continue;
            };
            if !t.is_attackable()
                || t.raid_boss
                || t.level <= 0
                || !t.exp.is_finite()
                || t.exp <= 0.
            {
                continue;
            }
            // Account for a removed quest/siege actor in the old ordinal
            // sequence. Never point the associated save at a different NPC.
            let old = (!spawn.coords.is_empty()).then(|| {
                legacy_len += 1;
                legacy_len - 1
            });
            let clan = world
                .npc_clans
                .get(&t.self_id)
                .map_or("", |c| c.clan_name.as_str());
            if !huntable(t, clan)
                || spawn.total == 0
                || t.self_id == 12053
                || l2_world_data::spawn::is_seal_managed_spawn(t.self_id)
            {
                continue;
            }
            let period = match spawn.period {
                SpawnPeriod::Always => 1.,
                SpawnPeriod::Day => 0.75,
                SpawnPeriod::Night => 0.25,
            };
            let production = if spawn.respawn_sec > 0 {
                3600. * period / spawn.respawn_sec as f64
            } else {
                0.
            };
            if let Some(ordinal) = old {
                old_anchors.insert(inputs.len(), ordinal);
            }
            let mut append = |(x, y, z): (i32, i32, i32)| {
                let (gx, gy) = (x.div_euclid(CELL), y.div_euclid(CELL));
                let area = areas.partition(x, y, z);
                let suffix = area.map_or_else(String::new, |id| format!(":{id}"));
                inputs.push(SpawnBuildItem {
                    cell_key: format!("{gx}_{gy}{suffix}"),
                    gx,
                    gy,
                    suffix,
                    area_id: area.map(str::to_owned),
                    x: x as f64,
                    y: y as f64,
                    z: z as f64,
                    level: t.level,
                    name: t.name.clone(),
                    self_id: t.self_id as i64,
                    npc_key: t.self_id.to_string(),
                    production,
                    record_idx: inputs.len() as u32,
                });
            };
            if old.is_some() {
                for c in &spawn.coords {
                    for _ in 0..spawn.total {
                        append((c.loc_x, c.loc_y, c.loc_z));
                    }
                }
            } else if !area.bounds.is_empty() {
                // A separate deterministic stream avoids rerolling the live
                // world's random spawns or changing a saved destination on boot.
                let seed =
                    hash64((area_idx as u64) << 32 ^ def_idx as u64 ^ (t.self_id as u64) << 16);
                let mut rng = CombatRng::new(seed);
                for _ in 0..spawn.total {
                    let (x, y, z) = npc_world::sample_territory_point(&area.bounds, None, &mut rng);
                    if area.bounds.len() < 3
                        || npc_world::point_in_polygon(x as f64, y as f64, &area.bounds)
                    {
                        append((x, y, z));
                    }
                }
            }
        }
    }
    (inputs, old_anchors, legacy_len)
}

fn grid(inputs: &[SpawnBuildItem]) -> l2_bot_ai_planning_core::spot_table_math::BuiltSpotsResult {
    build_spots_from_spawns(
        inputs,
        SOCIAL_ASSIST_MAX_Z_DIFFERENCE,
        CELL as f64,
        CELL as f64,
    )
}

// Recreate v1 from the same deterministic spawn records, only once when
// loading a v1 world. Repartitioning can renumber floors or change the
// root cell of a joined room. The old arrival record still belongs to
// exactly one new room even when the hunter is currently in a town.
pub(super) fn previous_rooms(world: &LoadedWorldData, spots: &[BotSpot]) -> HashMap<String, usize> {
    use std::collections::BTreeMap;
    let areas = &world.areas;
    let (mut inputs, _, _) = spawn_inputs(world, areas);
    let mut destination = HashMap::new();
    for (i, s) in spots.iter().enumerate() {
        // Several legacy anchors in the room share a combat template.
        // An exact match by position takes precedence in Upgrade::apply.
        destination.entry((s.habitat.field, s.npc_id)).or_insert(i);
    }
    let mut field = vec![0; inputs.len()];
    for (i, cell) in grid(&inputs).spots.iter().enumerate() {
        for &r in &cell.record_indices {
            field[r as usize] = i + 1
        }
    }
    for p in &mut inputs {
        if !p.suffix.is_empty() {
            p.cell_key.truncate(p.cell_key.len() - p.suffix.len());
            p.suffix.clear();
            p.area_id = None;
        }
    }
    let mut index = HashMap::new();
    for cell in grid(&inputs).spots {
        let mut nearest = BTreeMap::new();
        for &r in &cell.record_indices {
            let r = r as usize;
            let p = &inputs[r];
            let entry = nearest
                .entry(p.self_id as u32)
                .or_insert((r, f64::INFINITY));
            let d = (p.x - cell.center_x).powi(2) + (p.y - cell.center_y).powi(2);
            if d < entry.1 {
                entry.0 = r;
                entry.1 = d
            }
        }
        // Species, cell and floor uniquely identify a v1 room. C4 #627
        // also converted some territories into fixed spawn points. Keep
        // their old grid identities even if all new arrivals are anchors.
        for (npc, (r, _)) in nearest {
            if let Some(&i) = destination.get(&(field[r], npc)) {
                index.insert(format!("{npc}_{}", cell.id), i);
            }
        }
    }
    index
}

#[cfg(test)]
mod reference;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn real_grid_keeps_legacy_anchors_and_admits_territories_and_other_floors() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&root).unwrap();
        let a = build_spots(&world);
        reference::compare(&world, &a);
        let index = HuntingSpots::build(&a, 78);
        let mut groups = HashMap::new();
        let mut largest = 1.;
        let mut over_limit = 0;
        for spot in &a {
            let Some(pack) = spot.habitat.pulls.as_ref() else {
                continue;
            };
            assert!(pack.mean >= 1. && !pack.weights.is_empty());
            let mut sum = 0.;
            for &(size, weight) in &pack.weights {
                assert!(size >= 1. && weight > 0.);
                if size > largest {
                    largest = size;
                }
                sum += weight;
                if size.round() > l2_spot_eval_core::MAX_PULL_SIZE as f64 {
                    over_limit += 1;
                }
            }
            assert!((sum - 1.).abs() <= 0.00051 * pack.weights.len() as f64);
            if let Some(prior) = groups.insert((spot.habitat.field, spot.npc_id), pack) {
                assert!(std::sync::Arc::ptr_eq(prior, pack));
            }
        }
        eprintln!(
            "{} field/species groups, largest {largest}, {over_limit} above the evaluator limit",
            groups.len()
        );
        assert!(!groups.is_empty());
        assert_eq!(over_limit, 0, "a spawn group would be lost by the evaluator");
        let key = "native_spot_540_521";
        let old = index
            .restored(&a, key, 135982, -173913, -1777)
            .expect("Dwarven Village save");
        assert!(
            index
                .restored(&a, "native_spot_540_99999", 135982, -173912, -1777)
                .is_none()
        );
        assert_eq!((old.x, old.y, old.z), (135982, -173913, -1777));
        let moving = a
            .iter()
            .find(|s| s.key.starts_with("native_grid_"))
            .unwrap();
        let shifted = format!("{}_99999999", moving.key.rsplit_once('_').unwrap().0);
        assert!(std::ptr::eq(
            index
                .restored(&a, &shifted, moving.x, moving.y, moving.z)
                .unwrap(),
            moving
        ));
        assert!(std::ptr::eq(
            index.restored(&a, &shifted, 0, 0, 0).unwrap(),
            moving
        ));
        assert!(
            index
                .restored(
                    &a,
                    "native_grid_999999_missing_419",
                    moving.x,
                    moving.y,
                    moving.z
                )
                .is_none()
        );
        let areas = &world.areas;
        let mut floors = std::collections::HashMap::new();
        for s in &a {
            let id = areas.partition(s.x, s.y, s.z);
            if let Some(previous) = floors.insert(s.habitat.field, id) {
                assert_eq!(previous, id, "mixed ground at {}", s.key);
            }
        }
        assert!(floors.values().flatten().any(|id| *id == "cruma_tower"));
        assert!(
            floors
                .values()
                .flatten()
                .any(|id| id.starts_with("catacomb_"))
        );
        let mut fields = std::collections::HashSet::new();
        let mut species = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        let mut count = 0;
        for s in &a {
            assert!(names.insert(s.key.as_str()));
            assert!(std::ptr::eq(index.saved(&a, &s.key).unwrap(), s));
            assert!(s.habitat.field != 0 && s.habitat.density > 0);
            assert!((9..=36).contains(&s.habitat.room));
            assert!(s.habitat.production >= 0.);
            if fields.insert(s.habitat.field) {
                count += s.habitat.density
            }
            species.insert(s.npc_id);
        }
        eprintln!(
            "{} targets over {} fields with {} species and {count} spawns",
            a.len(),
            fields.len(),
            species.len()
        );
        assert!(a.len() > 2000 && fields.len() > 200 && count > 10000);
        assert!(
            a.iter()
                .any(|s| s.npc_level >= 70. && s.key.starts_with("native_grid_"))
        );
        assert!(
            a.iter()
                .any(|s| s.npc_id == 927 && s.key.starts_with("native_spot_"))
        );
        assert!(
            a.iter()
                .zip(build_spots(&world))
                .all(|(s, t)| s.key == t.key && (s.x, s.y, s.z) == (t.x, t.y, t.z))
        );
    }
}
