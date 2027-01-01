//! Read the same clan authority and time-decayed social record as the war
//! director. A mixed clan cannot be enlisted on its leader's behalf.
use super::*;
use l2_clan_core::social::stance_of_relation;

impl Owner {
    pub(crate) fn siege_mandate(self, db: &WorldStore, roster: &[i64]) -> io::Result<bool> {
        if !roster.contains(&self.leader) || !self.valid(&db.conn)? {
            return Ok(false);
        }
        let mut q = db
            .conn
            .prepare_cached(
                "SELECT c.id FROM characters c
            JOIN clan_simulation_clans s ON s.clanId=c.clanId AND s.mode='autonomous'
            WHERE c.clanId=?",
            )
            .map_err(sql_err)?;
        let mut count = 0;
        let mut rows = q.query([self.clan]).map_err(sql_err)?;
        while let Some(r) = rows.next().map_err(sql_err)? {
            if !roster.contains(&r.get::<_, i64>(0).map_err(sql_err)?) {
                return Ok(false);
            }
            count += 1;
        }
        Ok(count == roster.len())
    }
}

impl WorldStore {
    pub(crate) fn siege_priority(&self, clan: i64, owner: i64, now: i64) -> io::Result<Option<u8>> {
        let (Some(ours), Some(theirs)) = (self.clan_by_id(clan), self.clan_by_id(owner)) else {
            return Ok(None);
        };
        if clan == owner || (ours.ally_id > 0 && ours.ally_id == theirs.ally_id) {
            return Ok(None);
        }
        if self.has_clan_war(clan, owner)? || self.has_clan_war(owner, clan)? {
            return Ok(Some(3));
        }
        let raw = self
            .conn
            .prepare_cached("SELECT snapshotJson FROM clan_social_memory WHERE clanId=?")
            .map_err(sql_err)?
            .query_row([clan], |r| r.get::<_, String>(0))
            .optional()
            .map_err(sql_err)?;
        let Some(raw) = raw else { return Ok(Some(0)) };
        let snapshot = social::decode(clan, &raw)?;
        let stance = snapshot
            .relations
            .iter()
            .find(|r| r.kind == "clan" && r.target_id == owner as f64)
            .map(|r| stance_of_relation(r, now as f64))
            .unwrap_or("neutral");
        Ok(match stance {
            "friendly" => None,
            "hostile" => Some(2),
            "wary" => Some(1),
            _ => Some(0),
        })
    }
}
