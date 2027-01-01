//! A mission is committed as one native party. Release is a linked
//! checkpoint after the last member really returns to the field.
use super::*;

impl WorldStore {
    pub(crate) fn deploy_clan_party(
        &mut self,
        owner: Owner,
        rows: &[BotLifeRow],
        bags: &[bot_storage::Inventory<'_>],
        enemy: Option<i64>,
        now: i64,
    ) -> io::Result<Vec<(i64, ItemRecord)>> {
        if !(3..=9).contains(&rows.len()) || rows.len() != bags.len() {
            return Err(stale());
        }
        let Some(group) = rows[0]
            .party_id
            .as_deref()
            .filter(|id| id.starts_with("native_party_"))
        else {
            return Err(stale());
        };
        let mut ids = std::collections::HashSet::new();
        for (r, b) in rows.iter().zip(bags) {
            if r.character_id != b.owner
                || !ids.insert(b.owner)
                || r.party_id.as_deref() != Some(group)
                || r.phase != "cold"
                || r.activity != "traveling"
                || !r.account_name.starts_with("bot_")
            {
                return Err(stale());
            }
        }
        self.with_bot_batch(rows,&[],bags,|tx,_|{
            owner.authorize(tx,now)?;
            if let Some(other)=enemy{
                let mutual:bool=tx.query_row("SELECT COUNT(*)=2 FROM clan_wars WHERE
                    (attackerClanId=?1 AND defenderClanId=?2) OR (attackerClanId=?2 AND defenderClanId=?1)",
                    params![owner.clan,other],|r|r.get(0)).map_err(sql_err)?;
                if !mutual{return Err(stale())}
            }else if owner.level!=2 || available(tx,owner.clan,1419)?>0 {return Err(stale())}
            let mut check=tx.prepare_cached("SELECT EXISTS(SELECT 1 FROM characters
                WHERE id=? AND clanId=?)").map_err(sql_err)?;
            for row in rows {
                if !check.query_row(params![row.character_id,owner.clan],|r|r.get::<_,bool>(0)).map_err(sql_err)?{
                    return Err(stale())
                }
            }
            Ok(())
        }).map(|(added,())|added)
    }
}
