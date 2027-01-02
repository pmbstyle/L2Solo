//! Primitives shared by buyers, haulers and crafters. A completed
//! warehouse deposit counts before any new assignment or expenditure.
use super::*;
use crate::warehouse_limits::CLAN_WAREHOUSE_SHARED_CAPACITY;

pub(super) fn verify(tx: &Transaction<'_>, owner: Owner, o: &Order, item: u32) -> io::Result<i64> {
    let clan = owner.clan;
    let Some(actual) = managed(tx, clan)? else {
        return Err(stale());
    };
    if actual.leader != owner.leader
        || actual.level != owner.level
        || owner.level < 1
        || o.clan_id != clan
    {
        return Err(stale());
    }
    let Some(live) = current(tx, clan)? else {
        return Err(stale());
    };
    if live.id != o.id
        || live.revision != o.revision
        || live.paused()
        || live.spent != o.spent
        || live.settings != o.settings
        || live.plan != o.plan
    {
        return Err(stale());
    }
    let held: i64 = tx
        .prepare_cached(
            "SELECT COALESCE(SUM(amount),0) FROM clan_warehouse_items
        WHERE clanId=? AND selfId=? AND petData IS NULL",
        )
        .map_err(sql_err)?
        .query_row(params![clan, o.settings.item_id], |r| r.get(0))
        .map_err(sql_err)?;
    let delivered = if o.plan["delivery"]["kind"] == "best_upgrade" {
        tx.prepare_cached(
            "SELECT COALESCE(SUM(amount),0) FROM clan_warehouse_ledger WHERE clanId=? AND selfId=?
            AND operation='withdraw' AND resolveKey GLOB ?",
        )
        .map_err(sql_err)?
        .query_row(
            params![
                clan,
                o.settings.item_id,
                format!("player-order:{}:delivery:*", o.id)
            ],
            |r| r.get(0),
        )
        .map_err(sql_err)?
    } else {
        0i64
    };
    let remaining = o
        .settings
        .amount
        .saturating_sub(held)
        .saturating_sub(delivered);
    if remaining <= 0 || item == 0 || item == 57 {
        return Err(stale());
    }
    Ok(remaining)
}

pub(super) fn assigned(tx: &Transaction<'_>, o: &Order, member: i64) -> io::Result<()> {
    let ok:bool=tx.prepare_cached("SELECT EXISTS(SELECT 1 FROM characters c JOIN bot_life_state b ON b.characterId=c.id
        WHERE c.id=? AND c.clanId=? AND b.phase='cold' AND b.hp>0 AND b.activity NOT IN ('dead','respawning')
        AND b.accountName GLOB 'bot_*')").map_err(sql_err)?.query_row(params![member,o.clan_id],|r|r.get(0)).map_err(sql_err)?;
    if !ok || !o.settings.assigned(member) {
        return Err(stale());
    }
    Ok(())
}

pub(super) fn deposit(
    tx: &Transaction<'_>,
    w: &LoadedWorldData,
    clan: i64,
    item: u32,
    n: i64,
    now: i64,
) -> io::Result<()> {
    let wire = w
        .item_wire
        .get(&item)
        .filter(|v| v.class2 != 3 && !matches!(item, 0 | 57))
        .ok_or_else(stale)?;
    if n <= 0 || n > i64::from(i32::MAX) {
        return Err(stale());
    }
    if wire.stackable {
        if !tx_deposit_clan_warehouse_stack(tx, Some(w), clan, item, n, now)? {
            return Err(stale());
        }
    } else {
        let meta = w.static_world.get_item_meta(item).ok_or_else(stale)?;
        if n > CLAN_WAREHOUSE_SHARED_CAPACITY as i64 {
            return Err(stale());
        }
        let mut insert=tx.prepare_cached("INSERT INTO clan_warehouse_items(clanId,selfId,name,kind,amount,enchant,createdAt,updatedAt)
            VALUES(?1,?2,?3,?4,1,0,?5,?5)").map_err(sql_err)?;
        for _ in 0..n {
            insert
                .execute(params![clan, item, wire.name, meta.kind, now])
                .map_err(sql_err)?;
        }
    }
    let used: usize = tx
        .prepare_cached("SELECT COUNT(*) FROM clan_warehouse_items WHERE clanId=?")
        .map_err(sql_err)?
        .query_row([clan], |r| r.get(0))
        .map_err(sql_err)?;
    if used > CLAN_WAREHOUSE_SHARED_CAPACITY {
        return Err(stale());
    }
    Ok(())
}

pub(super) fn consume(tx: &Transaction<'_>, member: i64, id: u32, amount: i64) -> io::Result<()> {
    // Reject ambiguous stacks instead of accidentally consuming an
    // enchanted spare, pet collar or equipped material.
    let ok: bool = tx
        .prepare_cached(
            "SELECT NOT EXISTS(SELECT 1 FROM items WHERE characterId=? AND selfId=?
        AND equipped=0 AND (enchant<>0 OR petData IS NOT NULL))",
        )
        .map_err(sql_err)?
        .query_row(params![member, id], |r| r.get(0))
        .map_err(sql_err)?;
    if !ok || amount <= 0 {
        return Err(stale());
    }
    tx_consume_item_across_stacks(tx, member, id, amount)?;
    Ok(())
}

pub(super) fn log(
    tx: &Transaction<'_>,
    o: &Order,
    kind: &str,
    reason: &str,
    data: Value,
    now: i64,
) -> io::Result<()> {
    tx.prepare_cached("INSERT INTO clan_goal_events(clanId,eventType,goalType,plan,reasonCode,payloadJson,occurredAt)
        VALUES(?,?,'item',?,?,?,?)").map_err(sql_err)?
        .execute(params![o.clan_id,kind,o.plan["kind"].as_str().unwrap_or(""),reason,data.to_string(),now]).map_err(sql_err)?;
    Ok(())
}
