//! Settle a clan purchase directly into the shared warehouse. The
//! seller's escrow, the member's wallet, stock and spent counter have a
//! single commit point, even when the buyer was walking during a save.
use super::supplies::{assigned, deposit, log, verify};
use super::*;
use warehouse::{Entry, deposits::next_revision};

pub(crate) struct Purchase<'a> {
    pub owner: Owner,
    pub order: &'a Order,
    pub amount: i64,
    pub price: i64,
    pub buyer: i64,
    pub seller: i64,
    pub now: i64,
    pub left: i64,
    pub counter: Option<(i64, i64, u64)>,
}
pub(crate) struct Sold {
    pub items: Vec<(i64, ItemRecord)>,
    pub shop: Option<(u64, bool)>,
}

impl WorldStore {
    pub(crate) fn purchase_for_order(
        &mut self,
        rows: &[BotLifeRow; 2],
        bags: &[bot_storage::Inventory<'_>; 2],
        p: Purchase<'_>,
    ) -> io::Result<Sold> {
        if p.left < 0
            || p.buyer == p.seller
            || p.buyer != rows[0].character_id
            || p.seller != rows[1].character_id
            || rows.iter().zip(bags).any(|(r, b)| {
                r.character_id != b.owner || self.changed_combat_kits.contains(&b.owner)
            })
        {
            return Err(stale());
        }
        let o = p.order;
        let q = &o.settings;
        let clan = o.clan_id;
        let payment = p
            .amount
            .checked_mul(p.price)
            .filter(|n| *n > 0 && *n <= i64::from(i32::MAX))
            .ok_or_else(stale)?;
        if !q.strategy.advertises()
            || o.plan["kind"] != "market"
            || p.amount <= 0
            || p.price <= 0
            || p.price > q.max_unit_price
            || p.amount > i64::from(i32::MAX)
            || payment > q.payable(o.spent, rows[0].adena)
        {
            return Err(stale());
        }
        let (items,shop)=self.with_bot_batch(rows,&[],bags,|tx,w|{
            let w=w.ok_or_else(stale)?;
            let wire=w.item_wire.get(&q.item_id).ok_or_else(stale)?;
            let remaining=verify(tx,p.owner,o,q.item_id)?;
            if p.amount>remaining || (!wire.stackable && p.amount>1){return Err(stale());}
            assigned(tx,o,p.buyer)?;
            let sale=if let Some((shop,line,revision))=p.counter{
                let s=ColdAfkSellSettlement{shop_id:shop,line_id:line,owner_id:p.seller,buyer_id:p.buyer,new_count:p.left,
                    adena:payment,expected_revision:revision,buyer_adena_snapshot:None,seller_adena_snapshot:None,now_ms:p.now};
                let Some((revision,filled,award))=Self::cold_sale_in(tx,&s)? else{return Err(stale());};
                if award.enchant!=0 || award.amount!=p.amount||award.self_id!=q.item_id || award.stackable!=wire.stackable{return Err(stale());}
                Some((revision,filled))
            }else{
                let updated=tx.prepare_cached("UPDATE bot_life_state SET adena=adena-?2 WHERE characterId=?1 AND adena>=?2").map_err(sql_err)?
                    .execute(params![p.buyer,payment]).map_err(sql_err)?;
                let credited=tx.prepare_cached("UPDATE bot_life_state SET adena=adena+?2,
                    statsJson=json_set(statsJson,'$.nativeMarketStock',?3),activity=CASE WHEN ?3=0 THEN 'hunting' ELSE activity END
                    WHERE characterId=?1 AND activity='merchant' AND adena BETWEEN 0 AND 2147483647-?2
                    AND COALESCE(json_extract(statsJson,'$.nativeMarketStock'),?4)=?4").map_err(sql_err)?
                    .execute(params![p.seller,payment,p.left,p.left.saturating_add(p.amount)]).map_err(sql_err)?;
                if updated!=1||credited!=1{return Err(stale());}
                None
            };
            let changed=tx.prepare_cached("UPDATE clan_orders SET spent=spent+?3,updatedAt=?4
                WHERE id=?1 AND revision=?2 AND spent=?5 AND status='active' AND (budget=0 OR spent+?3<=budget)")
                .map_err(sql_err)?.execute(params![o.id,o.revision,payment,p.now,o.spent]).map_err(sql_err)?;
            if changed!=1{return Err(stale());}
            deposit(tx,w,clan,q.item_id,p.amount,p.now)?;
            let revision=next_revision(tx,clan,p.now)?;
            let key=format!("player-order:{}:purchase:{revision}",o.id);
            Entry{clan,key:&key,revision,now:p.now}.post(tx,p.buyer,q.item_id,p.amount,"deposit")?;
            log(tx,o,"player_order_purchase","market_purchase",json!({"orderId":o.id,"characterId":p.buyer,"sellerId":p.seller,
                "itemId":q.item_id,"amount":p.amount,"price":p.price,"spent":payment}),p.now)?;
            Ok(sale)
        })?;
        Ok(Sold { items, shop })
    }
}
