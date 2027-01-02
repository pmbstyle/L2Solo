//! Scripted C4 encounters. Ambient packs contribute to a forecast even
//! when their spawns come from the normal map. Keep them out of the
//! leader's spawn list to avoid duplicating guards.
use super::*;

#[derive(Clone, Debug)]
pub struct Guard {
    pub template: u32,
    pub count: u32,
    pub respawn_ms: u64,
    pub healer: bool,
    pub ambient: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Encounter {
    pub sites: Vec<NpcSpawnCoord>,
    pub guards: Vec<Guard>,
}

#[derive(Clone, Debug, Default)]
pub struct Encounters {
    pub by_id: HashMap<u32, Encounter>,
    pub orfen_lair: Option<NpcSpawnCoord>,
    pub orfen_zone: Vec<(i32, i32)>,
}

impl Encounters {
    pub(super) fn read(root: &JsonValue) -> Self {
        let mut data = Self {
            orfen_lair: root.get("orfenLair").and_then(parse_npc_spawn_coord),
            ..Self::default()
        };
        if let Some(vertices) = root.get("orfenZone").and_then(JsonValue::as_array) {
            data.orfen_zone = vertices
                .iter()
                .filter_map(|node| {
                    let pt = node.as_array()?;
                    Some((
                        i32::try_from(pt.first()?.as_i64()?).ok()?,
                        i32::try_from(pt.get(1)?.as_i64()?).ok()?,
                    ))
                })
                .collect();
        }
        if let Some(rows) = root.get("epicDrops").and_then(JsonValue::as_array) {
            for id in rows.iter().filter_map(|r| r.get("npcId")?.as_u32()) {
                let sites = root
                    .get("locations")
                    .and_then(|m| m.get(&id.to_string()))
                    .and_then(JsonValue::as_array)
                    .map(|v| v.iter().filter_map(parse_npc_spawn_coord).collect())
                    .unwrap_or_default();
                data.by_id.insert(
                    id,
                    Encounter {
                        sites,
                        ..Default::default()
                    },
                );
            }
        }
        if let Some(rows) = root.get("minions").and_then(JsonValue::as_array) {
            for row in rows {
                let flag = |key: &str| row.get(key).and_then(JsonValue::as_bool).unwrap_or(false);
                if flag("passive") {
                    continue;
                }
                let Some(encounter) = row
                    .get("bossId")
                    .and_then(JsonValue::as_u32)
                    .and_then(|id| data.by_id.get_mut(&id))
                else {
                    continue;
                };
                let Some(template) = row.get("minionId").and_then(JsonValue::as_u32) else {
                    continue;
                };
                let count = row
                    .get("max")
                    .and_then(JsonValue::as_u32)
                    .filter(|n| *n > 0)
                    .or_else(|| row.get("min").and_then(JsonValue::as_u32))
                    .unwrap_or_default();
                let respawn_ms = row
                    .get("respawnMs")
                    .and_then(JsonValue::as_i64)
                    .filter(|n| *n > 0)
                    .unwrap_or(300_000) as u64;
                if count > 0 {
                    encounter.guards.push(Guard {
                        template,
                        count,
                        respawn_ms,
                        healer: flag("healer"),
                        ambient: flag("ambient"),
                    });
                }
            }
        }
        data
    }
}
