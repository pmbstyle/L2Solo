//! Cover only the deficit and only with inventory gained during this
//! operation. A merchant's request cannot take the original personal kit.
use super::super::supplies::deposit;
use super::*;
use warehouse::{Entry, deposits::next_revision};

pub(crate) struct Delivery<'a> {
    pub owner: Owner,
    pub order: &'a Order,
    pub key: &'a str,
    pub party: &'a str,
    pub wins: i64,
    pub original: &'a [i64],
    pub now: i64,
}

fn take(tx: &Transaction<'_>, member: i64, item: u32, floor: i64, need: i64) -> io::Result<i64> {
    if floor < 0 || need <= 0 {
        return Ok(0);
    }
    let mut query = tx
        .prepare_cached(
            "SELECT id,amount FROM items WHERE characterId=? AND selfId=? AND equipped=0
        AND enchant=0 AND petData IS NULL AND amount>0 ORDER BY id DESC",
        )
        .map_err(sql_err)?;
    let lots = query
        .query_map(params![member, item], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })
        .map_err(sql_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql_err)?;
    let available = lots
        .iter()
        .fold(0i64, |n, (_, a)| n.saturating_add(*a))
        .saturating_sub(floor)
        .max(0);
    let amount = need.min(available);
    let mut left = amount;
    for (object, n) in lots {
        if left == 0 {
            break;
        }
        let count = left.min(n);
        let changed = if count == n {
            tx.prepare_cached(
                "DELETE FROM items WHERE id=? AND characterId=? AND equipped=0 AND amount=?",
            )
            .map_err(sql_err)?
            .execute(params![object, member, n])
            .map_err(sql_err)?
        } else {
            tx.prepare_cached("UPDATE items SET amount=amount-? WHERE id=? AND characterId=? AND equipped=0 AND amount=?").map_err(sql_err)?
                .execute(params![count,object,member,n]).map_err(sql_err)?
        };
        if changed != 1 {
            return Err(stale());
        }
        left -= count;
    }
    Ok(amount)
}

impl WorldStore {
    pub(crate) fn contribute_order_loot(
        &mut self,
        rows: &[BotLifeRow],
        bags: &[bot_storage::Inventory<'_>],
        d: Delivery<'_>,
    ) -> io::Result<(Vec<(i64, ItemRecord)>, i64)> {
        let o = d.order;
        let clan = o.clan_id;
        let item = o.farm_item().ok_or_else(stale)?;
        if d.wins < 1
            || rows.is_empty()
            || rows.len() > 9
            || rows.len() != bags.len()
            || rows.len() != d.original.len()
            || rows.iter().zip(bags).any(|(r, b)| {
                r.character_id != b.owner
                    || self.changed_combat_kits.contains(&b.owner)
                    || r.party_id.as_deref() != Some(d.party)
                    || r.phase != "cold"
                    || r.activity != "hunting"
            })
        {
            return Err(stale());
        }
        let mut refresh = Vec::new();
        let (items,total)=self.with_bot_batch(rows,&[],bags,|tx,w|{
            let w=w.ok_or_else(stale)?;
            let remaining=verify(tx,d.owner,o,item)?;
            let operation=active(tx,clan,Some(d.key))?.ok_or_else(stale)?;
            let prior:i64=tx.prepare_cached("SELECT COALESCE(json_extract(rewardJson,'$[0].amount'),0)
                FROM clan_operations WHERE id=? AND targetNpcId=?").map_err(sql_err)?
                .query_row(params![operation,o.plan["sourceId"].as_i64().ok_or_else(stale)?],|r|r.get(0)).map_err(sql_err)?;
            let mut left=if item==o.settings.item_id{ remaining }else{
                let materials=o.plan["craft"]["materials"].as_array().ok_or_else(stale)?;
                let demand=materials.iter().find(|m|m["selfId"]==item).ok_or_else(stale)?;
                let need=demand["required"].as_i64().ok_or_else(stale)?;
                let free:i64=tx.prepare_cached("SELECT COALESCE(SUM(MAX(amount-reservedAmount,0)),0) FROM clan_warehouse_items
                    WHERE clanId=? AND selfId=? AND enchant=0 AND petData IS NULL").map_err(sql_err)?
                    .query_row(params![clan,item],|r|r.get(0)).map_err(sql_err)?;
                need.saturating_sub(free).min(demand["missing"].as_i64().unwrap_or(0))
            };
            if left<=0{return Err(stale())}
            let mut total=0i64;
            let mut revision=None;
            for (r,&protected) in rows.iter().zip(d.original) {
                if left<=0{break}
                let member=r.character_id;
                assigned(tx,o,member)?;
                let live:bool=tx.prepare_cached("SELECT EXISTS(SELECT 1 FROM clan_operation_members WHERE
                    operationId=? AND characterId=? AND clanId=? AND status='active')").map_err(sql_err)?
                    .query_row(params![operation,member,clan],|r|r.get(0)).map_err(sql_err)?;
                if !live || refresh.contains(&member){return Err(stale())}
                let n=take(tx,member,item,protected,left)?;
                if n==0{continue}
                if revision.is_none(){revision=Some(next_revision(tx,clan,d.now)?);}
                let revision=revision.expect("harvest revision was checked");
                let key=format!("player-order:{}:drop:{operation}:{member}:{revision}",o.id);
                Entry{clan,key:&key,revision,now:d.now}.post(tx,member,item,n,"deposit")?;
                refresh.push(member);
                left-=n;
                total+=n;
            }
            if total==0{return Err(stale())}
            deposit(tx,w,clan,item,total,d.now)?;
            let name=&w.item_wire[&item].name;
            let reward=json!([{"selfId":item,"name":name,"amount":prior.checked_add(total).ok_or_else(stale)?}]);
            tx.prepare_cached("UPDATE clan_operations SET wins=MAX(wins,?),rewardJson=?,updatedAt=? WHERE id=? AND status='active'")
                .map_err(sql_err)?.execute(params![d.wins,reward.to_string(),d.now,operation]).map_err(sql_err)?;
            log(tx,o,"party_reward_applied","party_reward_applied",json!({"operationId":operation,
                "orderId":o.id,"partyId":d.party,"itemId":item,"amount":total,"contributors":refresh}),d.now)?;
            Ok(total)
        })?;
        self.changed_combat_kits.extend(refresh);
        Ok((items, total))
    }
}
