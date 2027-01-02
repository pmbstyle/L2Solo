//! Upgrade pre-partition references before restoring any consumer of the
//! checkpoint. Grid v1 included a vector ordinal. The species, square and floor
//! identify a place even if other spawn groups are inserted or removed.
use super::*;
use serde_json::{Map, Value};
use std::collections::HashMap;

#[cfg(test)]
mod tests;

fn old(key: &str) -> Option<&str> {
    let (stem, n) = key.strip_prefix("native_grid_")?.rsplit_once('_')?;
    n.parse::<usize>().ok()?;
    Some(stem)
}

#[derive(Default)]
pub(in crate::game_server::bots) struct Upgrade<'w> {
    world: Option<&'w LoadedWorldData>,
    previous: Option<HashMap<String, usize>>,
    // Created only for a v1 room that became a dungeon partition.
    // None represents an ambiguous floor, never "pick the first one".
    partition: Option<HashMap<String, Option<usize>>>,
}
impl<'w> Upgrade<'w> {
    pub(in crate::game_server::bots) fn for_world(world: &'w LoadedWorldData) -> Self {
        Self {
            world: Some(world),
            ..Self::default()
        }
    }

    fn legacy_partition(spots: &[BotSpot]) -> HashMap<String, Option<usize>> {
        let mut index = HashMap::new();
        for (i, s) in spots.iter().enumerate() {
            let Some(stem) = s
                .key
                .strip_prefix("native_grid_")
                .and_then(|v| v.strip_suffix("_v2"))
            else {
                continue;
            };
            let Some((cells, rest)) = stem.split_once(':') else {
                continue;
            };
            if !matches!(rest.split(':').next(), Some(id) if id.starts_with("catacomb_")||id.starts_with("necropolis_")||matches!(id,"cruma_tower"|"antharas_lair"|"tower_of_insolence"))
            {
                continue;
            }
            let mut alias = cells.to_owned();
            if let Some((_, floor)) = rest.split_once(':') {
                alias.push(':');
                alias.push_str(floor);
            }
            index
                .entry(alias)
                .and_modify(|target| *target = None)
                .or_insert(Some(i));
        }
        index
    }

    fn destination<'a>(
        &mut self,
        map: &HuntingSpots,
        spots: &'a [BotSpot],
        key: &str,
    ) -> Option<&'a BotSpot> {
        let stem = old(key)?;
        if let Some(w) = self.world
            && let Some(&i) = self
                .previous
                .get_or_insert_with(|| catalog::previous_rooms(w, spots))
                .get(stem)
        {
            return spots.get(i);
        }
        let id = map.grid_keys.get(stem).copied().or_else(|| {
            *self
                .partition
                .get_or_insert_with(|| Self::legacy_partition(spots))
                .get(stem)?
        })?;
        spots.get(id)
    }

    pub(in crate::game_server::bots) fn apply(
        &mut self,
        map: &HuntingSpots,
        spots: &[BotSpot],
        key: &mut Option<String>,
        pos: (i32, i32, i32),
        stats: &mut Map<String, Value>,
    ) -> (u64, u64) {
        let before = key.as_deref().filter(|s| old(s).is_some());
        // At a known arrival the physical species and position disambiguate
        // rooms. The character may also be travelling or standing in town.
        let current = before.and_then(|k| {
            map.restored(spots, k, pos.0, pos.1, pos.2)
                .filter(|s| (s.x, s.y, s.z) == pos)
                .or_else(|| self.destination(map, spots, k))
        });
        let mut changed = 0;
        let mut unknown = 0;
        let mut fix = |s: &mut String| {
            if old(s).is_none() {
                return;
            }
            let answer = if Some(s.as_str()) == before {
                current
            } else {
                self.destination(map, spots, s)
            };
            if let Some(spot) = answer {
                s.clone_from(&spot.key);
                changed += 1;
            } else {
                unknown += 1
            }
        };
        // Only fields with this identity contract. No untyped search and
        // replace in speech, item descriptions or unrelated mod data.
        for name in [
            "earning",
            "huntEfficiency",
            "stay",
            "spotRisk",
            "spotMarks",
            "spotBackoffs",
            "nativeRound",
            "nativeConstParty",
            "nativeWarIntel",
            "partySpotRisk",
        ] {
            if let Some(v) = stats.get_mut(name) {
                rewrite(v, &mut fix)
            }
        }
        if let Some(place) = current {
            *key = Some(place.key.clone());
            changed += 1;
        } else if before.is_some() {
            unknown += 1;
        }
        (changed, unknown)
    }
}
fn rewrite(value: &mut Value, fix: &mut impl FnMut(&mut String)) {
    match value {
        Value::Array(rows) => {
            for row in rows {
                rewrite(row, fix);
            }
        }
        Value::Object(record) => {
            for (k, v) in record {
                if matches!(k.as_str(), "spotId" | "spot") {
                    if let Value::String(s) = v {
                        fix(s)
                    }
                } else if v.is_object() || v.is_array() {
                    rewrite(v, fix)
                }
            }
        }
        _ => {}
    }
}
