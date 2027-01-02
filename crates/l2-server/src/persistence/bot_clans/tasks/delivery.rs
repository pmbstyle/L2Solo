use super::*;
use warehouse::Exchange;

/// A revision protects settings. The count in the physical ledger also
/// protects against a restart between the swap and the next goal review.
pub(in crate::persistence::bot_clans) fn claim(
    tx: &Transaction<'_>,
    x: &Exchange<'_>,
    id: i64,
    revision: i64,
    copy: i64,
) -> io::Result<()> {
    let clan = x.clan.clan;
    let Some(owner) = managed(tx, clan)? else {
        return Err(stale());
    };
    if owner.leader != x.clan.leader || owner.level != x.clan.level || x.offer.is_some() || copy < 0
    {
        return Err(stale());
    }
    let valid: bool = tx
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM clan_orders o
        JOIN bot_life_state b ON b.characterId=?6 AND b.phase='cold' AND COALESCE(b.partyId,'')=''
        WHERE o.id=?1 AND o.revision=?2 AND o.clanId=?3 AND o.itemId=?4
        AND o.status IN ('active','blocked') AND o.amount>?5
        AND ?5=(SELECT COALESCE(SUM(l.amount),0) FROM clan_warehouse_ledger l
            WHERE l.clanId=?3 AND l.selfId=?4 AND l.operation='withdraw'
            AND l.resolveKey GLOB 'player-order:' || ?1 || ':delivery:*'))",
        )
        .map_err(sql_err)?
        .query_row(
            params![id, revision, clan, x.stock.id, copy, x.wearer],
            |r| r.get(0),
        )
        .map_err(sql_err)?;
    if !valid {
        return Err(stale());
    }
    tx.prepare_cached("UPDATE clan_actions SET status='succeeded',attempt=attempt+1,updatedAt=?3,resolvedAt=?3,
        reasonCode='clan_order_delivered',resultJson=json_object('characterId',?4,'orderId',?5,'itemId',?6)
        WHERE clanId=?1 AND actionKey='gear-deposit:' || ?2 AND status='pending' AND actionType='warehouse'")
        .map_err(sql_err)?.execute(params![clan,x.stock.object,x.now,x.wearer,id,x.stock.id]).map_err(sql_err)?;
    Ok(())
}
