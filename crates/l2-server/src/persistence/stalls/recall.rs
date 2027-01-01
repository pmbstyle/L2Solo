//! Recall a dynamic adventurer from a private store. The order may race a
//! purchase, so compare every remaining line before releasing any stock.
use super::*;

pub(crate) struct Recall<'a> {
    pub owner: i64,
    pub clan: i64,
    pub commander: i64,
    pub wallet: i64,
    pub shop: i64,
    pub kind: u8,
    pub revision: u64,
    pub escrow: i64,
    pub lines: &'a [AfkTradeLineRow],
}

impl WorldStore {
    pub(crate) fn recall_private_store(
        &mut self,
        request: Recall<'_>,
        now: i64,
    ) -> io::Result<(i64, Vec<ItemRecord>)> {
        let Recall {
            owner,
            clan,
            commander,
            wallet,
            shop,
            kind,
            revision,
            escrow,
            lines,
        } = request;
        let cap = i64::from(i32::MAX);
        let cash = wallet
            .checked_add(escrow)
            .filter(|v| (0..=cap).contains(v))
            .ok_or_else(unavailable)?;
        if owner == commander
            || clan <= 0
            || !matches!(kind, 1 | 3)
            || wallet < 0
            || escrow < 0
            || (kind == 1 && escrow != 0)
            || revision == 0
        {
            return Err(unavailable());
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[owner])?;
        let allowed: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM clans k
            JOIN characters captain ON captain.id=k.leaderId AND captain.clanId=k.id
            JOIN characters c ON c.clanId=k.id
            JOIN bot_life_state b ON b.characterId=c.id
            WHERE k.id=? AND k.leaderId=? AND c.id=? AND k.dissolvingExpiryTime=0)",
                params![clan, commander, owner],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if !allowed {
            return Err(unavailable());
        }
        let changed=tx.execute("UPDATE afk_trade_shops SET status='closed',closedAt=?1,updatedAt=?1,
            escrowAdena=0,revision=revision+1 WHERE id=?2 AND ownerId=?3 AND kind='shop' AND status='active'
            AND storeType=?4 AND revision=?5 AND escrowAdena=?6 AND NOT EXISTS(
            SELECT 1 FROM afk_trade_shops s WHERE s.ownerId=?3 AND s.status='active' AND s.id<>?2)",
            params![now,shop,owner,kind,revision,escrow]).map_err(sql_err)?;
        if changed != 1 {
            return Err(unavailable());
        }

        let mut pending = 0_i64;
        let mut received = Vec::new();
        for line in lines.iter().filter(|a| a.count > 0) {
            if line.shop_id != shop
                || matches!(line.self_id, 0 | 57 | 5789 | 5790)
                || line.count > line.initial_count
                || line.count > cap
                || line.price <= 0
                || line.enchant < 0
                || (kind == 1 && !line.stackable && line.count != 1)
            {
                return Err(unavailable());
            }
            if tx.execute("UPDATE afk_trade_lines SET count=0 WHERE id=? AND shopId=? AND count=? AND selfId=?
                AND price=? AND enchant=? AND slot=? AND stackable=? AND petData IS NULL AND sourceObjectId IS ?",
                params![line.id,shop,line.count,line.self_id,line.price,line.enchant,line.slot,line.stackable,line.source_object_id])
                .map_err(sql_err)?!=1 {
                return Err(unavailable());
            }
            if kind == 1 {
                received.extend(tx_add_item(
                    &tx,
                    self.world_data.as_deref(),
                    owner,
                    AddItemSpec {
                        self_id: line.self_id,
                        name: line.name.clone(),
                        amount: line.count,
                        enchant: i16::try_from(line.enchant).map_err(|_| unavailable())?,
                        slot: line.slot,
                        stackable: line.stackable,
                    },
                )?);
            } else {
                pending = line
                    .price
                    .checked_mul(line.count)
                    .and_then(|v| v.checked_add(pending))
                    .ok_or_else(unavailable)?;
            }
        }
        let extra: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM afk_trade_lines WHERE shopId=? AND count<>0)",
                [shop],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if extra || pending != escrow {
            return Err(unavailable());
        }
        if tx
            .execute(
                "UPDATE bot_life_state SET adena=?,activity='hunting',updatedAt=?
            WHERE characterId=? AND activity='merchant'",
                params![cash, now, owner],
            )
            .map_err(sql_err)?
            != 1
        {
            return Err(unavailable());
        }
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&owner);
        Ok((cash, received))
    }
}
