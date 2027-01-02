//! Immutable actor data shared by HTTP readers. Expand the nested JSON only on
//! demand and outside both the game lock and the observer publication lock.
mod map;
use serde_json::{Value, json};

#[derive(Debug)]
pub(crate) struct CombatRow {
    pub p_atk: f64,
    pub m_atk: f64,
    pub p_def: f64,
    pub m_def: f64,
    pub accuracy: f64,
    pub evasion: f64,
    pub crit_rate: f64,
    pub atk_spd: i32,
    pub cast_spd: i32,
    pub max_cp: f64,
    pub hp_regen: f64,
    pub mp_regen: f64,
}

/// Sparse status. Only simulated actors on the C4 visibility list carry one.
#[derive(Debug)]
pub(crate) struct Active {
    pub mode: String,
    pub intent: String,
    pub blockers: Vec<String>,
    pub moving: bool,
    pub towards: bool,
    pub stuck_ticks: u8,
    pub target: Option<Target>,
    pub nearby: Nearby,
    pub field: Option<(i32, i32, u32)>,
    pub stance: Option<&'static str>,
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct Target {
    pub id: i64,
    pub kind: &'static str,
    #[serde(rename = "type")]
    pub category: &'static str,
    pub name: String,
    pub distance: Option<i64>,
}

#[derive(Default, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Nearby {
    pub real_players: usize,
    pub friendly_bots: usize,
    pub hostile_players: usize,
    pub attackable_npcs: usize,
    pub eligible_attackable_npcs: usize,
    pub attackable_npc_names: Vec<Species>,
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct Species {
    pub name: String,
    pub count: usize,
}

/// A native party references the immutable row buffer published alongside it.
/// Only mixed parties need a separate name for an actor outside that buffer.
#[derive(Debug)]
pub(crate) enum Leader {
    Bot(usize),
    Player(Box<(i64, String)>),
}

#[derive(Debug, Default)]
pub(crate) struct BotRow {
    pub id: i64,
    pub name: String,
    pub phase: String,
    pub activity: String,
    pub role: String,
    pub level: i32,
    pub class_id: u32,
    pub race: i32,
    pub exp: i64,
    pub adena: i64,
    pub equipment_value: i64,
    pub home_region: String,
    pub current_region: String,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub area: Option<&'static Value>,
    pub spot_id: String,
    pub mob_id: u32,
    pub mob_name: String,
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub observing_raid: Option<u32>,
    pub party_id: Option<String>,
    pub leader: Option<Leader>,
    pub active: Option<Box<Active>>,
    pub static_service: bool,
    pub dead: bool,
    pub karma: i32,
    pub clan_id: i64,
    pub merchant_title: Option<String>,
    pub kills: u64,
    pub deaths: u64,
    pub town: String,
    pub class_name: String,
    pub race_name: &'static str,
    pub hp_pct: f64,
    pub mp_pct: f64,
    pub combat: Option<CombatRow>,
}

impl BotRow {
    #[cfg(feature = "bots")]
    pub fn locate(&mut self, world: &crate::data_loader::LoadedWorldData, x: i32, y: i32, z: i32) {
        if (x, y, z) != (self.loc_x, self.loc_y, self.loc_z) {
            (self.loc_x, self.loc_y, self.loc_z) = (x, y, z);
            self.area = super::area(world.areas.resolve(x, y, z));
        }
    }

    fn area_name(&self) -> Option<&str> {
        self.area?.get("name")?.as_str()
    }

    fn spot(&self) -> Option<Value> {
        if self.spot_id.is_empty() {
            return None;
        }
        let fallback = if self.mob_name.is_empty() {
            &self.spot_id
        } else {
            &self.mob_name
        };
        let name = self.area_name().unwrap_or(fallback);
        let mut spot = json!({"id":self.spot_id,"npcId":self.mob_id,"name":name});
        if let Some((min, max, density)) = self.active.as_ref().and_then(|a| a.field) {
            spot["minLevel"] = json!(min);
            spot["maxLevel"] = json!(max);
            spot["density"] = json!(density);
        }
        Some(spot)
    }

    pub fn json(&self, now_ms: u64, rows: &[Self]) -> Value {
        let bot = self;
        let map = self.map(rows);
        let active = self.active.as_deref();
        let blockers = if let Some(a) = active {
            json!(a.blockers)
        } else if bot.dead {
            json!(["dead"])
        } else {
            json!([])
        };
        json!({
            "id": bot.id,
            "name": bot.name,
            "kind": "bot",
            "phase": bot.phase,
            "activeActor": active.is_some(),
            "activity": bot.activity,
            "mode": map.mode,
            "intent": map.intent,
            "role": map.role,
            "level": bot.level,
            "classId": bot.class_id,
            "className": bot.class_name,
            "raceId": bot.race,
            "raceName": bot.race_name,
            "exp": bot.exp,
            "adena": bot.adena,
            "equipmentValue": bot.equipment_value,
            "combat": bot.combat.as_ref().map(|p| json!({
                "pAtk": p.p_atk, "mAtk": p.m_atk,
                "pDef": p.p_def, "mDef": p.m_def,
                "accuracy": p.accuracy, "evasion": p.evasion, "critical": p.crit_rate,
                "atkSpd": p.atk_spd, "castSpd": p.cast_spd, "maxCp": p.max_cp,
                "hpRegen": p.hp_regen, "mpRegen": p.mp_regen
            })),
            "home": {"region": bot.home_region, "visitor": false},
            "region": map.region,
            "area": bot.area,
            "loc": {"locX": bot.loc_x, "locY": bot.loc_y, "locZ": bot.loc_z},
            "spot": bot.spot(),
            "vitals": {"hp": bot.hp, "maxHp": bot.max_hp, "hpPct": bot.hp_pct, "mp": bot.mp, "maxMp": bot.max_mp, "mpPct": bot.mp_pct},
            "target": if let Some(id) = bot.observing_raid { json!({"kind": "raid", "type":"npc", "id": id}) } else { json!(active.and_then(|a|a.target.as_ref())) },
            "party": map.party,
            "clanId": bot.clan_id,
            "movement": {"moving": active.is_some_and(|a|a.moving), "towards": active.is_some_and(|a|a.towards), "stuckTicks": active.map_or(0,|a|a.stuck_ticks)},
            "nearby": active.map(|a|&a.nearby),
            "trade": bot.merchant_title.as_ref().map(|title| json!({"title": title})),
            "blockers": blockers,
            "lastSocialEvent": null,
            "roleDecision": null,
            "staticService": bot.static_service,
            "karma": bot.karma,
            "isPk": bot.karma > 0,
            "kills": bot.kills,
            "deaths": bot.deaths,
            "town": bot.town,
            "updatedAt": now_ms
        })
    }
}
