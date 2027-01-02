//! Mirror a real player-directed party into the JS operation history.
//! Membership, travel and reserves share one commit. No elapsed timer
//! grants an item. Only drops in a member's inventory can be posted.
use super::supplies::{assigned, log, verify};
use super::*;
mod harvest;
pub(crate) use harvest::Delivery;

pub(crate) struct Departure<'a> {
    pub owner: Owner,
    pub order: &'a Order,
    pub key: &'a str,
    pub displaced: &'a [String],
    pub now: i64,
}

#[derive(Clone, Copy)]
pub(crate) enum Outcome {
    Done,
    Failed,
    Recall,
}
impl Outcome {
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Done => ("succeeded", "party_operation_succeeded"),
            Self::Failed => ("failed", "party_catastrophic_failure"),
            Self::Recall => ("cancelled", "player_clan_order_reclaimed"),
        }
    }
}

impl Order {
    pub(crate) fn farm_item(&self) -> Option<u32> {
        if self.status != "active" || self.plan["kind"] != "farm" {
            return None;
        }
        match self.settings.strategy {
            Strategy::Craft => u32::try_from(self.plan["craft"]["nextItemId"].as_u64()?)
                .ok()
                .filter(|&id| !matches!(id, 0 | 57)),
            _ => Some(self.settings.item_id),
        }
    }
}

fn active(c: &Connection, clan: i64, key: Option<&str>) -> io::Result<Option<i64>> {
    c.prepare_cached("SELECT id FROM clan_operations WHERE clanId=?1 AND status='active'
        AND operationKey GLOB 'player-order:*:field:*' AND (?2 IS NULL OR operationKey=?2) ORDER BY id LIMIT 1").map_err(sql_err)?
        .query_row(params![clan,key],|row|row.get(0)).optional().map_err(sql_err)
}

fn finish(
    tx: &Transaction<'_>,
    clan: i64,
    id: i64,
    outcome: Outcome,
    deaths: i64,
    now: i64,
) -> io::Result<()> {
    let (status, reason) = outcome.names();
    let updated=tx.prepare_cached("UPDATE clan_operations SET status=?1,reasonCode=?2,deaths=?3,updatedAt=?4,resolvedAt=?4
        WHERE id=?5 AND clanId=?6 AND status='active'").map_err(sql_err)?
        .execute(params![status,reason,deaths,now,id,clan]).map_err(sql_err)?;
    if updated != 1 {
        return Err(stale());
    }
    tx.prepare_cached("UPDATE clan_operation_members SET status='released',releasedAt=? WHERE operationId=? AND status='active'")
        .map_err(sql_err)?.execute(params![now,id]).map_err(sql_err)?;
    tx.prepare_cached("UPDATE clan_simulation_clans SET stateJson=json_set(stateJson,'$.goal.partyId',null),updatedAt=?1
        WHERE clanId=?2 AND mode='player_managed' AND json_type(stateJson,'$.goal')='object'")
        .map_err(sql_err)?.execute(params![now,clan]).map_err(sql_err)?;
    tx.prepare_cached("INSERT INTO clan_goal_events(clanId,eventType,goalType,plan,reasonCode,payloadJson,occurredAt)
        VALUES(?1,?2,'item','farm',?2,json_object('operationId',?3,'deaths',?4),?5)").map_err(sql_err)?
        .execute(params![clan,reason,id,deaths,now]).map_err(sql_err)?;
    Ok(())
}

/// Called inside the transition transaction. Restoring stale life state
/// after a crash can no longer revive an already cancelled reservation.
pub(super) fn transition(
    tx: &Transaction<'_>,
    old: Option<&Order>,
    o: &Order,
    goal: &mut Value,
    change: Change,
    now: i64,
) -> io::Result<()> {
    if !old.is_some_and(|a| a.farm_item().is_some()) {
        return Ok(());
    }
    let clan = o.clan_id;
    let Some(id) = active(tx, clan, None)? else {
        return Ok(());
    };
    if change == Change::Refresh
        && old.is_some_and(|a| {
            a.id == o.id
                && a.farm_item() == o.farm_item()
                && a.plan["sourceSpotId"] == o.plan["sourceSpotId"]
                && a.plan["spoilMemberId"] == o.plan["spoilMemberId"]
        })
    {
        let party:Option<String>=tx.prepare_cached("SELECT json_extract(stateJson,'$.goal.partyId') FROM clan_simulation_clans WHERE clanId=?")
            .map_err(sql_err)?.query_row([clan],|r|r.get(0)).map_err(sql_err)?;
        goal["partyId"] = json!(party);
        return Ok(());
    }
    let delivered: bool = tx
        .prepare_cached("SELECT json_array_length(rewardJson)>0 FROM clan_operations WHERE id=?")
        .map_err(sql_err)?
        .query_row([id], |r| r.get(0))
        .map_err(sql_err)?;
    let result = if delivered && change == Change::Refresh {
        Outcome::Done
    } else {
        Outcome::Recall
    };
    finish(tx, clan, id, result, 0, now)
}

impl WorldStore {
    pub(crate) fn field_reserved(&self, clan: i64, key: &str) -> io::Result<bool> {
        Ok(active(&self.conn, clan, Some(key))?.is_some())
    }
    pub(crate) fn end_order_field(
        &mut self,
        clan: i64,
        key: &str,
        result: Outcome,
        deaths: i64,
        now: i64,
    ) -> io::Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        if let Some(id) = active(&tx, clan, Some(key))? {
            finish(&tx, clan, id, result, deaths, now)?;
        }
        tx.commit().map_err(sql_err)
    }

    pub(crate) fn start_order_field(
        &mut self,
        rows: &[BotLifeRow],
        bags: &[bot_storage::Inventory<'_>],
        p: Departure<'_>,
    ) -> io::Result<Vec<(i64, ItemRecord)>> {
        let clan = p.owner.clan;
        let o = p.order;
        let now = p.now;
        let item = o.farm_item().ok_or_else(stale)?;
        let source = o.plan["sourceId"]
            .as_u64()
            .filter(|&n| n > 0)
            .ok_or_else(stale)?;
        let group = rows
            .first()
            .and_then(|r| r.party_id.as_deref())
            .filter(|s| s.starts_with("native_party_"))
            .ok_or_else(stale)?;
        let mut ids = Vec::with_capacity(rows.len());
        if !(2..=9).contains(&rows.len())
            || rows.len() != bags.len()
            || p.displaced.len() > rows.len()
            || !p.key.starts_with(&format!("player-order:{}:field:", o.id))
        {
            return Err(stale());
        }
        for (r, b) in rows.iter().zip(bags) {
            if b.owner != r.character_id
                || ids.contains(&b.owner)
                || r.phase != "cold"
                || r.activity != "traveling"
                || r.party_id.as_deref() != Some(group)
                || self.changed_combat_kits.contains(&b.owner)
            {
                return Err(stale());
            }
            ids.push(b.owner);
        }
        let (items,())=self.with_bot_batch(rows,&[],bags,|tx,_|{
            verify(tx,p.owner,o,item)?;
            // A surviving operation without its saved captain can never
            // award a second time. Reclaim its leases before re-forming.
            if let Some(orphan)=active(tx,clan,None)?{finish(tx,clan,orphan,Outcome::Recall,0,now)?;}
            for previous in p.displaced {
                if previous==group || previous.is_empty(){return Err(stale())}
                let released=tx.prepare_cached("UPDATE bot_background_parties SET status='dissolved',updatedAt=?1,revision=revision+1
                    WHERE partyId=?2 AND status='active' AND EXISTS (SELECT 1 FROM json_each(memberIdsJson) WHERE value IN (SELECT value FROM json_each(?3)))")
                    .map_err(sql_err)?.execute(params![now,previous,json!(&ids).to_string()]).map_err(sql_err)?;
                if released==0 && !previous.starts_with("native_party_"){return Err(stale());}
                tx.prepare_cached("UPDATE bot_life_state SET partyId=NULL,statsJson=json_remove(statsJson,'$.nativePartySlot')
                    WHERE phase IN ('cold','hot') AND partyId=? AND accountName GLOB 'bot_*'").map_err(sql_err)?.execute([previous]).map_err(sql_err)?;
            }
            tx.prepare_cached("INSERT INTO clan_operations(clanId,operationKey,operationType,targetNpcId,leaderId,memberIdsJson,status,reasonCode,createdAt,updatedAt)
                VALUES(?1,?2,'farm',?3,?4,?5,'active','party_operation_started',?6,?6)").map_err(sql_err)?
                .execute(params![clan,p.key,source,p.owner.leader,json!(&ids).to_string(),now]).map_err(sql_err)?;
            let operation=tx.last_insert_rowid();
            let mut reserve=tx.prepare_cached("INSERT OR IGNORE INTO clan_operation_members(operationId,clanId,characterId,status,reservedAt)
                VALUES(?,?,?,'active',?)").map_err(sql_err)?;
            for &id in &ids{
                assigned(tx,o,id)?;
                if reserve.execute(params![operation,clan,id,now]).map_err(sql_err)?!=1{return Err(stale());}
            }
            let applied=tx.prepare_cached("UPDATE clan_simulation_clans SET stateJson=json_set(stateJson,'$.goal.partyId',?1),updatedAt=?2
                WHERE clanId=?3 AND mode='player_managed' AND json_extract(stateJson,'$.goal.orderId')=?4")
                .map_err(sql_err)?.execute(params![group,now,clan,o.id]).map_err(sql_err)?;
            if applied!=1{return Err(stale())}
            log(tx,o,"party_operation_started","party_operation_started",json!({"orderId":o.id,"operationId":operation,"partyId":group,"memberIds":ids,"itemId":item,"sourceId":source}),now)
        })?;
        Ok(items)
    }
}
