//! Private stores move goods into escrow before publishing any line.
//! The seller and the buyer stay in the same SQLite transaction even
//! when a visitor buys from the one-line storefront during setup.
use super::*;
#[cfg(feature = "bots")]
mod recall;
#[cfg(feature = "bots")]
pub(crate) use recall::Recall;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Source {
    /// An existing unequipped, unbound item, by object id.
    Bag(i64),
    /// A shop purchase made on opening, at this unit cost.
    Vendor(i64),
    /// Migrate a finite lot from a previous server revision.
    Prepaid,
}

fn unavailable() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "private merchant stock is no longer available",
    )
}

pub(super) fn reserve(
    tx: &Transaction<'_>,
    world: Option<&LoadedWorldData>,
    spec: &NewAfkTradeShopSpec,
    sources: &[Source],
) -> io::Result<()> {
    let id = spec.owner_id;
    if spec.store_type != 1 || sources.len() != spec.lines.len() {
        return Err(unavailable());
    }
    let active: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM afk_trade_shops WHERE ownerId=?1 AND status='active')",
            [id],
            |r| r.get(0),
        )
        .map_err(sql_err)?;
    if active {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "bot already runs a store",
        ));
    }
    move_stock(tx, world, spec, sources)
}

fn move_stock(
    tx: &Transaction<'_>,
    world: Option<&LoadedWorldData>,
    spec: &NewAfkTradeShopSpec,
    sources: &[Source],
) -> io::Result<()> {
    let id = spec.owner_id;
    for (line, &source) in spec.lines.iter().zip(sources) {
        if matches!(line.self_id, 0 | 57 | 5789 | 5790)
            || line.count < 1
            || (!line.stackable && line.count != 1)
        {
            return Err(unavailable());
        }
        match source {
            Source::Bag(object) => {
                let ok: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM items WHERE id=?1 AND characterId=?2
                    AND selfId=?3 AND equipped=0 AND petData IS NULL AND enchant=?4 AND amount>=?5)",
                    params![object,id,line.self_id,line.enchant,line.count],
                    |r|r.get(0)
                ).map_err(sql_err)?;
                if !ok {
                    return Err(unavailable());
                }
                tx_consume_item(tx, world, id, object, line.count, line.stackable)?;
            }
            Source::Vendor(cost) => {
                if cost < 1 || line.price < cost || line.enchant != 0 {
                    return Err(unavailable());
                }
                let amount = line.count.checked_mul(cost).ok_or_else(unavailable)?;
                let changed = tx.execute(
                    "UPDATE bot_life_state SET adena=adena-?1 WHERE characterId=?2 AND adena>=?1",
                    params![amount,id],
                ).map_err(sql_err)?;
                if changed != 1 {
                    return Err(unavailable());
                }
            }
            Source::Prepaid => {
                if sources.len() != 1
                    || line.enchant != 0
                    || tx
                        .execute(
                            "UPDATE bot_life_state
                    SET statsJson=json_set(statsJson,'$.nativeMarketStock',0)
                    WHERE characterId=?1 AND activity='merchant'
                    AND json_extract(statsJson,'$.nativeMarketStock')=?2",
                            params![id, line.count],
                        )
                        .map_err(sql_err)?
                        != 1
                {
                    return Err(unavailable());
                }
            }
        }
    }
    Ok(())
}

impl WorldStore {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn buy_merchant_lot(
        &mut self,
        buyer: i64,
        owner: i64,
        held: i64,
        price: i64,
        cash: i64,
        grant: AddItemSpec,
        now: i64,
    ) -> io::Result<()> {
        if buyer == owner
            || matches!(grant.self_id, 0 | 57 | 5789 | 5790)
            || grant.enchant != 0
            || price < 1
            || grant.amount < 1
            || grant.amount > held
        {
            return Err(unavailable());
        }
        let total = grant.amount.checked_mul(price).ok_or_else(unavailable)?;
        let after = cash
            .checked_add(total)
            .filter(|v| *v <= i64::from(i32::MAX))
            .ok_or_else(unavailable)?;
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[buyer, owner])?;
        let race = tx
            .query_row("SELECT race FROM characters WHERE id=?1", [buyer], |r| {
                r.get(0)
            })
            .map_err(sql_err)?;
        let slots = tx_inventory_slot_limit(&tx, buyer, race)?;
        let left = held - grant.amount;
        // A pre-migration save can lack the opening lot. Its first fill
        // materializes the old remaining quantity, never a new order.
        let n=tx.execute("UPDATE bot_life_state SET adena=?1,updatedAt=?2,
            statsJson=json_set(statsJson,'$.nativeMarketStock',?3),
            activity=CASE WHEN ?3=0 THEN 'resting' ELSE activity END WHERE characterId=?4 AND activity='merchant'
            AND COALESCE(json_extract(statsJson,'$.nativeMarketStock'),?5)=?5
            AND NOT EXISTS(SELECT 1 FROM afk_trade_shops WHERE ownerId=?4 AND status='active')",
            params![after,now,left,owner,held]).map_err(sql_err)?;
        if n != 1 {
            return Err(unavailable());
        }
        tx_consume_item_across_stacks(&tx, buyer, l2_world_data::ADENA_ITEM_ID, total)?;
        tx_add_item(&tx, self.world_data.as_deref(), buyer, grant)?;
        let used: i64 = tx
            .query_row(
                "SELECT count(*) FROM items WHERE characterId=?1",
                [buyer],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if used as usize > slots {
            return Err(io::Error::other("visitor inventory is full"));
        }
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&buyer);
        self.pending.remove(&owner);
        Ok(())
    }
}

pub(super) fn insert_lines(
    tx: &Transaction<'_>,
    shop_id: i64,
    spec: &NewAfkTradeShopSpec,
    sources: Option<&[Source]>,
    now_ms: i64,
) -> io::Result<Vec<AfkTradeLineRow>> {
    let mut lines = Vec::with_capacity(spec.lines.len());
    for (index, line) in spec.lines.iter().enumerate() {
        let source_object_id = match sources.and_then(|v| v.get(index)) {
            Some(Source::Bag(id)) => Some(*id),
            _ => None,
        };
        let stackable_i64 = i64::from(line.stackable);
        tx.execute(
            "INSERT INTO afk_trade_lines (
                     shopId, sourceObjectId, selfId, name, count, initialCount,
                     price, enchant, slot, stackable, createdAt, updatedAt
                 ) VALUES (
                     ?1, ?10, ?2, ?3, ?4, ?4,
                     ?5, ?6, ?7, ?8, ?9, ?9
                 )",
            params![
                shop_id,
                i64::from(line.self_id),
                line.name,
                line.count,
                line.price,
                line.enchant,
                line.slot,
                stackable_i64,
                now_ms,
                source_object_id,
            ],
        )
        .map_err(sql_err)?;
        let line_id = tx.last_insert_rowid();
        lines.push(AfkTradeLineRow {
            id: line_id,
            shop_id,
            source_object_id,
            self_id: line.self_id,
            name: line.name.clone(),
            count: line.count,
            initial_count: line.count,
            price: line.price,
            enchant: line.enchant,
            slot: line.slot,
            stackable: line.stackable,
        });
    }

    Ok(lines)
}

impl WorldStore {
    /// A seated dealer keeps unsold rows and their object ids. A failed
    /// append (including a stale revision) leaves the inventory intact.
    pub(crate) fn replenish_dealer(
        &mut self,
        shop_id: i64,
        revision: u64,
        spec: &NewAfkTradeShopSpec,
        sources: &[Source],
        now: i64,
    ) -> io::Result<Vec<AfkTradeLineRow>> {
        let expected = i64::try_from(revision).map_err(|_| unavailable())?;
        if spec.store_type != 1
            || spec.lines.is_empty()
            || sources.len() != spec.lines.len()
            || !sources.iter().all(|s| matches!(s, Source::Bag(_)))
        {
            return Err(unavailable());
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[spec.owner_id])?;
        let changed = tx
            .execute(
                "UPDATE afk_trade_shops SET revision=revision+1,updatedAt=?1
            WHERE id=?2 AND ownerId=?3 AND revision=?4 AND status='active'
            AND kind='shop' AND storeType=1 AND packageSale=0",
                params![now, shop_id, spec.owner_id, expected],
            )
            .map_err(sql_err)?;
        if changed != 1 {
            return Err(unavailable());
        }
        tx.execute(
            "DELETE FROM afk_trade_lines WHERE shopId=?1 AND count=0",
            [shop_id],
        )
        .map_err(sql_err)?;
        let mut ids = tx
            .prepare("SELECT selfId FROM afk_trade_lines WHERE shopId=?1")
            .map_err(sql_err)?
            .query_map([shop_id], |r| r.get::<_, u32>(0))
            .map_err(sql_err)?
            .collect::<Result<std::collections::HashSet<_>, _>>()
            .map_err(sql_err)?;
        if ids.len() + spec.lines.len() > 20
            || spec.lines.iter().any(|r| {
                !ids.insert(r.self_id)
                    || !(1..=i32::MAX as i64).contains(&r.price)
                    || r.stackable
                    || r.enchant != 0
            })
        {
            return Err(unavailable());
        }
        move_stock(&tx, self.world_data.as_deref(), spec, sources)?;
        let added = insert_lines(&tx, shop_id, spec, Some(sources), now)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&spec.owner_id);
        Ok(added)
    }
}

pub(crate) struct Delivery {
    pub seller: i64,
    pub wallet: i64,
    pub buyer: i64,
    pub shop: i64,
    pub revision: u64,
    pub line: i64,
    pub id: u32,
    pub object: i64,
    pub count: i64,
    pub price: i64,
    pub filled: bool,
}

impl WorldStore {
    pub(crate) fn deliver_to_buy_shop(&mut self, d: Delivery, now: i64) -> io::Result<u64> {
        let total = d.count.checked_mul(d.price).ok_or_else(unavailable)?;
        self.settle_buy_store(
            d.seller,
            d.buyer,
            d.shop,
            d.revision,
            total,
            total,
            0,
            &[(d.line, d.count)],
            &[(d.object, d.id, 0, d.count, true)],
            d.filled,
            now,
            Some(d.wallet),
        )
    }
}
