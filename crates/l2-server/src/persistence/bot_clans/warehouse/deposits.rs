//! A successful C4 deposit authorizes consideration of that one object.
//! It does not make a player clan autonomous. Keep the receipt in the
//! existing action queue until the member's inventory is available.
use super::*;

#[derive(Clone, Copy)]
pub(crate) struct Deposit {
    pub action: i64,
    pub owner: Owner,
    pub lot: Lot,
    pub ordered: bool,
}

pub(in crate::persistence) fn enqueue(
    tx: &Transaction<'_>,
    clan: i64,
    object: i64,
    now: i64,
) -> io::Result<()> {
    tx.prepare_cached("INSERT INTO clan_actions(clanId,actionKey,actionType,priority,availableAt,payloadJson,createdAt,updatedAt)
         SELECT ?1, 'gear-deposit:' || ?2, 'warehouse', 80, 0, json_object('warehouseId',?2), ?3, ?3
         WHERE EXISTS(SELECT 1 FROM characters c JOIN bot_life_state b ON b.characterId=c.id
           WHERE c.clanId=?1 AND b.accountName GLOB 'bot_*')").map_err(sql_err)?
        .execute(params![clan,object,now]).map_err(sql_err)?;
    Ok(())
}

impl WorldStore {
    pub(crate) fn pending_clan_gear(
        &self,
        clan: Option<i64>,
        now: i64,
    ) -> io::Result<Option<Deposit>> {
        self.conn.prepare_cached("SELECT a.id,c.id,c.leaderId,c.level,
                COALESCE(w.id,0),COALESCE(w.selfId,0),COALESCE(w.enchant,0),
                COALESCE(w.amount,0),COALESCE(w.reservedAmount,0),
                EXISTS(SELECT 1 FROM clan_orders o WHERE o.clanId=a.clanId AND o.itemId=w.selfId
                    AND o.status IN ('active','paused','blocked'))
            FROM clan_actions a JOIN clans c ON c.id=a.clanId
            LEFT JOIN clan_warehouse_items w ON w.id=json_extract(a.payloadJson,'$.warehouseId')
                AND w.clanId=a.clanId AND w.petData IS NULL AND c.dissolvingExpiryTime=0
            WHERE a.status='pending' AND a.actionType='warehouse' AND a.actionKey GLOB 'gear-deposit:*'
                AND a.availableAt<=?1 AND (?2 IS NULL OR a.clanId=?2)
            ORDER BY a.availableAt,a.priority DESC,a.id LIMIT 1").map_err(sql_err)?
            .query_row(params![now,clan],|r|Ok(Deposit{
                action:r.get(0)?,
                owner:Owner{clan:r.get(1)?,leader:r.get(2)?,level:r.get(3)?},
                lot:Lot{object:r.get(4)?,id:r.get(5)?,enchant:r.get(6)?,amount:r.get(7)?,reserved:r.get(8)?},
                ordered:r.get(9)?,
            })).optional().map_err(sql_err)
    }

    pub(crate) fn defer_clan_gear(
        &self,
        action: i64,
        reason: &str,
        retry: bool,
        now: i64,
    ) -> io::Result<()> {
        self.conn.prepare_cached("UPDATE clan_actions SET status=CASE WHEN ?2 THEN 'pending' ELSE 'cancelled' END,
            attempt=attempt+1,availableAt=?3+MIN(60000,2000*(1+attempt)),
            reasonCode=?4,updatedAt=?3,resolvedAt=CASE WHEN NOT ?2 THEN ?3 END
            WHERE id=?1 AND actionType='warehouse' AND actionKey GLOB 'gear-deposit:*' AND status='pending'")
            .map_err(sql_err)?.execute(params![action,retry,now,reason]).map_err(sql_err)?;
        Ok(())
    }
}

/// Consume the durable receipt in the same transaction as the physical swap.
/// A stale id, a player withdrawal, or an intervening order leaves no effect.
pub(super) fn claim(tx: &Transaction<'_>, x: &Exchange<'_>, action: i64) -> io::Result<()> {
    if x.offer.is_some() || x.stock.amount != 1 || x.stock.reserved != 0 {
        return Err(stale());
    }
    required(tx.prepare_cached("UPDATE clan_actions SET status='succeeded',attempt=attempt+1,
        updatedAt=?4,resolvedAt=?4,reasonCode='',resultJson=json_object('exchanged',1,'characterId',?5,'itemId',?6)
        WHERE id=?1 AND clanId=?2 AND actionType='warehouse' AND status='pending' AND availableAt<=?4
        AND actionKey='gear-deposit:' || ?3 AND json_extract(payloadJson,'$.warehouseId')=?3
        AND EXISTS(SELECT 1 FROM clans WHERE id=?2 AND level>=1 AND dissolvingExpiryTime=0)")
        .map_err(sql_err)?.execute(params![action,x.clan.clan,x.stock.object,x.now,x.wearer,x.stock.id]).map_err(sql_err)?)
}

/// There may be no simulation row at all for a human clan. Advance the
/// ledger regardless, retaining the current management mode and objectives.
pub(in crate::persistence::bot_clans) fn next_revision(tx: &Transaction<'_>, clan: i64, now: i64) -> io::Result<i64> {
    let rev=tx.prepare_cached("SELECT 1+MAX(
            COALESCE((SELECT json_extract(stateJson,'$.warehouseRevision') FROM clan_simulation_clans WHERE clanId=?1),0),
            COALESCE((SELECT MAX(warehouseRevision) FROM clan_warehouse_ledger WHERE clanId=?1),0))")
        .map_err(sql_err)?.query_row([clan],|r|r.get::<_,i64>(0)).map_err(sql_err)?;
    tx.prepare_cached("UPDATE clan_simulation_clans SET stateJson=json_set(stateJson,'$.warehouseRevision',?2,'$.updatedAt',?3),
        updatedAt=?3 WHERE clanId=?1").map_err(sql_err)?.execute(params![clan,rev,now]).map_err(sql_err)?;
    Ok(rev)
}
