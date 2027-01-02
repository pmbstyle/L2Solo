//! Reserve a complete founding group atomically. Each existing clan intake
//! gets a savepoint too, so a concurrent human invitation cannot roll back
//! unrelated clans or leave a founder alone without a quorum.
use super::*;
use crate::config::ClanSimulationConfig;
use l2_clan_core::rules::{member_limit, validate_clan_name};
use std::sync::LazyLock;

#[derive(Debug)]
pub(crate) struct Intake {
    pub existing: Option<Owner>,
    /// Founder first for a new clan. Otherwise only the new members.
    pub members: Vec<i64>,
}

#[derive(serde::Deserialize)]
struct Catalog {
    version: i32,
    entries: Vec<Entry>,
}
#[derive(serde::Deserialize)]
struct Entry {
    name: String,
    source: String,
}
static NAMES: LazyLock<Catalog> = LazyLock::new(|| {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../data/clan-names.json"
    )))
    .expect("valid clan name catalog")
});

/// Same stable preference order as ClanNameCatalog.select. Keep original
/// spelling for display, and compare against player and bot clans alike.
fn select(leader: i64, occupied: &HashSet<String>) -> Option<&'static Entry> {
    let hash = |h: u32, b: u8| (h ^ u32::from(b)).wrapping_mul(16777619);
    let start = format!("{leader}:").bytes().fold(2166136261, hash);
    NAMES
        .entries
        .iter()
        .filter(|e| !occupied.contains(&e.name.to_ascii_lowercase()))
        .map(|e| (e, e.name.bytes().fold(start, hash)))
        .max_by(|(a, x), (b, y)| x.cmp(y).then_with(|| b.name.cmp(&a.name)))
        .map(|(e, _)| e)
}

fn apply(
    db: &Connection,
    group: &Intake,
    cfg: &ClanSimulationConfig,
    now: i64,
) -> io::Result<Owner> {
    if group.members.is_empty() {
        return Err(stale());
    }
    let (o, naming) = if let Some(o) = group.existing {
        o.authorize(db, now)?;
        let (count,locked):(usize,bool)=db.query_row(
            "SELECT (SELECT COUNT(*) FROM characters WHERE clanId=?1),charPenaltyExpiryTime>?2 FROM clans WHERE id=?1",
            params![o.clan,now],|r|Ok((r.get(0)?,r.get(1)?))).map_err(sql_err)?;
        if locked || count + group.members.len() > member_limit(o.level as f64) as usize {
            return Err(stale());
        }
        (o, None)
    } else {
        let leader = group.members[0];
        let count: u32 = db
            .query_row(
                "SELECT COUNT(*) FROM clan_simulation_clans WHERE mode='autonomous'",
                [],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if count >= cfg.max_bot_clans
            || group.members.len() < (cfg.founder_quorum.max(2) as usize)
            || group.members.len() > member_limit(0.) as usize
        {
            return Err(stale());
        }
        let names = db
            .prepare("SELECT lower(name) FROM clans")
            .map_err(sql_err)?
            .query_map([], |r| r.get(0))
            .map_err(sql_err)?
            .collect::<rusqlite::Result<HashSet<String>>>()
            .map_err(sql_err)?;
        let entry = select(leader, &names).ok_or_else(stale)?;
        let name = validate_clan_name(&entry.name).map_err(|_| stale())?;
        db.execute(
            "INSERT INTO clans(name,level,leaderId) VALUES(?,0,?)",
            params![name, leader],
        )
        .map_err(sql_err)?;
        (
            Owner {
                clan: db.last_insert_rowid(),
                leader,
                level: 0,
            },
            Some(entry),
        )
    };
    let mut assign=db.prepare_cached(
        "UPDATE characters SET clanId=?1,clanPrivileges=CASE WHEN id=?2 THEN 2047 ELSE 0 END,
         clanJoinExpiryTime=0,clanCreateExpiryTime=0
         WHERE id=?3 AND clanId=0 AND clanJoinExpiryTime<=?4 AND (id<>?2 OR clanCreateExpiryTime<=?4)
         AND EXISTS (SELECT 1 FROM bot_life_state b WHERE b.characterId=?3
          AND characters.username NOT GLOB 'bot_craft_*' AND b.accountName NOT GLOB 'bot_craft_*'
          AND (b.accountName GLOB 'bot_pop_*' OR b.accountName GLOB 'bot_scale_*'
               OR json_extract(b.statsJson,'$.generatedCold')=1)
          AND COALESCE(json_extract(b.statsJson,'$.craftStationId'),'')=''
          AND COALESCE(json_extract(b.statsJson,'$.craftShop'),'')='')").map_err(sql_err)?;
    for &id in &group.members {
        if assign
            .execute(params![o.clan, o.leader, id, now])
            .map_err(sql_err)?
            != 1
        {
            return Err(stale());
        }
    }
    if let Some(entry) = naming {
        let state = serde_json::json!({"naming":{"version":NAMES.version,"source":entry.source}});
        db.execute("INSERT INTO clan_simulation_clans(clanId,createdAt,updatedAt,stateJson) VALUES(?1,?2,?2,?3)",
            params![o.clan,now,state.to_string()]).map_err(sql_err)?;
    }
    Ok(o)
}

impl WorldStore {
    pub(crate) fn recruit_bots(
        &mut self,
        groups: &[Intake],
        cfg: &ClanSimulationConfig,
        now: i64,
    ) -> io::Result<Vec<Option<(i64, String)>>> {
        let mut tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let (pop, enrolled): (usize, usize) = tx
            .query_row(
                "SELECT COUNT(*),COUNT(*) FILTER (WHERE c.clanId<>0)
            FROM characters c JOIN bot_life_state b ON b.characterId=c.id
            WHERE c.username NOT GLOB 'bot_craft_*' AND b.accountName NOT GLOB 'bot_craft_*'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(sql_err)?;
        let cap = l2_clan_core::simulation::max_bot_members(pop as f64, cfg.max_bot_member_share)
            as usize;
        let mut left = cap.saturating_sub(enrolled);
        let mut result = Vec::with_capacity(groups.len());
        for group in groups {
            if group.members.len() > left {
                result.push(None);
                continue;
            }
            let save = tx.savepoint().map_err(sql_err)?;
            match apply(&save, group, cfg, now) {
                Ok(o) => {
                    let name = save
                        .query_row("SELECT name FROM clans WHERE id=?", [o.clan], |r| r.get(0))
                        .map_err(sql_err)?;
                    save.commit().map_err(sql_err)?;
                    left -= group.members.len();
                    result.push(Some((o.clan, name)));
                }
                Err(e) if e.kind() == io::ErrorKind::InvalidInput => {
                    save.finish().map_err(sql_err)?;
                    result.push(None);
                }
                Err(e) => return Err(e),
            }
        }
        tx.commit().map_err(sql_err)?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn js_catalog_preference_skips_player_names_and_is_case_insensitive() {
        assert!(
            NAMES
                .entries
                .iter()
                .all(|e| validate_clan_name(&e.name).is_ok())
        );
        let mut used = HashSet::new();
        assert_eq!(select(1, &used).unwrap().name, "Reinforces");
        used.insert("reinforces".to_string());
        assert_eq!(select(1, &used).unwrap().name, "Dwarves");
    }
}
