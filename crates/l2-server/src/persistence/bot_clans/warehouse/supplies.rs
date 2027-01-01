//! Shared by dyes, shot refills, and material planning. Reservations apply
//! to individual stacks. An open item order protects a total quantity, once
//! across all stacks, including units already reserved on those stacks.
use super::*;
use l2_hot_combat_core::shots::ShotKind;

pub(crate) type Stock = HashMap<i64, Vec<(u32, i64)>>;

// Account for both reservations on individual stacks and open orders.
// Group the orders separately so multiple stacks cannot multiply the debt.
const STOCK_SQL: &str = "
SELECT w.clanId, w.selfId,
       MIN(SUM(MAX(0,w.amount-w.reservedAmount)), MAX(0,SUM(w.amount)-COALESCE((
         SELECT SUM(MAX(0,o.amount)) FROM clan_orders o
          WHERE o.clanId=w.clanId AND o.itemId=w.selfId AND o.status IN ('active','paused','blocked')
       ),0))) AS free
  FROM clan_warehouse_items w JOIN clans c ON c.id=w.clanId
 WHERE c.level>=1 AND c.dissolvingExpiryTime=0 AND w.enchant=0 AND w.petData IS NULL
   AND w.amount>0 AND w.selfId BETWEEN ?1 AND ?2 AND (?3 IS NULL OR w.clanId=?3)
 GROUP BY w.clanId,w.selfId HAVING free>0 ORDER BY w.clanId,w.selfId";

pub(in crate::persistence) fn free(db: &Connection, clan: i64, id: u32) -> io::Result<i64> {
    db.prepare_cached(STOCK_SQL)
        .map_err(sql_err)?
        .query_row(params![id, id, clan], |r| r.get(2))
        .optional()
        .map_err(sql_err)
        .map(|free| free.unwrap_or_default())
}

pub(crate) struct Refill {
    pub clan: i64,
    pub item: u32,
    pub held: i64,
    pub requested: i64,
}

pub(crate) struct Filled {
    pub items: Vec<(i64, ItemRecord)>,
    pub stack: ItemRecord,
    pub quantity: i64,
    pub remaining: i64,
}

fn shot(id: u32) -> bool {
    ShotKind::from_item_id(id as i32).is_some_and(|kind| kind.beginner_id() != Some(id as i32))
}

impl WorldStore {
    /// Use an index range for one catalog of stock instead of touching the
    /// warehouse once per active hunter. Query results are hints only.
    pub(crate) fn bot_clan_supplies(&self, lo: u32, hi: u32) -> io::Result<Stock> {
        let mut stock = Stock::new();
        let mut stmt = self.conn.prepare_cached(STOCK_SQL).map_err(sql_err)?;
        let rows = stmt
            .query_map(params![lo, hi, Option::<i64>::None], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, u32>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })
            .map_err(sql_err)?;
        for row in rows {
            let (clan, id, n) = row.map_err(sql_err)?;
            stock.entry(clan).or_default().push((id, n));
        }
        Ok(stock)
    }

    pub(crate) fn order_materials(&self, clan: i64) -> io::Result<HashMap<u32, i64>> {
        self.conn
            .prepare_cached(STOCK_SQL)
            .map_err(sql_err)?
            .query_map(params![1, i32::MAX, clan], |r| Ok((r.get(1)?, r.get(2)?)))
            .map_err(sql_err)?
            .collect::<Result<HashMap<_, _>, _>>()
            .map_err(sql_err)
    }

    pub(crate) fn clan_shot_stocks(&self) -> io::Result<Vec<(i64, u32, i64)>> {
        // Soulshots and Spiritshots are separate, contiguous C4 groups.
        let mut rows = Vec::new();
        for (a, b) in [(1463, 1467), (1835, 1835), (2509, 2514), (3947, 3952)] {
            for (clan, stock) in self.bot_clan_supplies(a, b)? {
                rows.extend(
                    stock
                        .into_iter()
                        .filter(|&(id, _)| shot(id))
                        .map(|(id, n)| (clan, id, n)),
                );
            }
        }
        rows.sort_unstable();
        Ok(rows)
    }

    pub(crate) fn fill_clan_shots(
        &mut self,
        row: &BotLifeRow,
        bag: bot_storage::Inventory<'_>,
        q: &Refill,
    ) -> io::Result<Filled> {
        let id = row.character_id;
        let now = row.updated_at;
        if !shot(q.item)
            || q.requested <= 0
            || q.held < 0
            || bag.owner != id
            || self.changed_combat_kits.contains(&id)
        {
            return Err(stale());
        }
        let (items,(stack,quantity,remaining))=self.with_bot_batch(std::slice::from_ref(row),&[],&[bag],|tx,world|{
            let w=world.ok_or_else(stale)?;
            let wire=w.item_wire.get(&q.item).filter(|v|v.stackable && v.class2!=3).ok_or_else(stale)?;
            let race=member(tx,q.clan,id)?;
            let (held,slots):(i64,usize)=tx.prepare_cached("SELECT COALESCE(SUM(CASE WHEN selfId=?2 AND equipped=0 AND petData IS NULL THEN amount ELSE 0 END),0),
                 COUNT(*) FROM items WHERE characterId=?1 AND selfId<>57 AND amount>0").map_err(sql_err)?
                .query_row(params![id,q.item],|r|Ok((r.get(0)?,r.get(1)?))).map_err(sql_err)?;
            if held!=q.held || (held==0 && slots>=tx_inventory_slot_limit(tx,id,race)?) {return Err(stale())}
            let available=free(tx,q.clan,q.item)?;
            let quantity=available.min(q.requested);
            if quantity<=0 || held>i64::from(i32::MAX)-quantity {return Err(stale())}
            take(tx,q.clan,q.item,quantity,now)?;
            let mut received=tx_add_item(tx,Some(w),id,AddItemSpec{
                self_id:q.item,name:wire.name.clone(),amount:quantity,enchant:0,slot:0,stackable:true
            })?;
            let stack=received.pop().ok_or_else(stale)?;
            let revision=deposits::next_revision(tx,q.clan,now)?;
            let key=format!("consumable:{id}:{revision}");
            Entry{clan:q.clan,key:&key,revision,now}.post(tx,id,q.item,quantity,"withdraw")?;
            Ok((stack,quantity,available-quantity))
        })?;
        Ok(Filled {
            items,
            stack,
            quantity,
            remaining,
        })
    }
}
