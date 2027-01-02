use super::*;

fn changed(ids: &mut Vec<i64>, id: i64) {
    if !ids.contains(&id) {
        ids.push(id);
    }
}

pub(super) fn apply(
    tx: &Transaction<'_>,
    q: &mut Quest,
    edits: &Changes,
    bot: &mut Option<BotLifeRow>,
    sync: &mut Vec<i64>,
) -> io::Result<Result<(), &'static str>> {
    if edits.cleanup {
        let mut del = tx
            .prepare_cached(
                "DELETE FROM items WHERE id=? AND selfId IN
            (3832,3833,3834,3835,3837,3872,3873,3874,3889) RETURNING characterId",
            )
            .map_err(sql_err)?;
        for &object in &q.item_object_ids {
            if let Some(id) = del
                .query_row([object], |r| r.get(0))
                .optional()
                .map_err(sql_err)?
            {
                changed(sync, id);
            }
        }
        return Ok(Ok(()));
    }
    // Keep identically named items from other attempts and ordinary drops.
    // JS mints one unstacked object at a time, even for stackable herbs.
    for line in edits.items.iter().filter(|i| i.amount < 0) {
        let n = -line.amount;
        if line.id == 57 {
            if let Some(b) = bot.as_mut() {
                if b.character_id != line.owner || b.adena < n {
                    return Ok(Err("chest_retry_costs_10000_adena"));
                }
                b.adena -= n;
            } else {
                let held:i64=tx.query_row("SELECT COALESCE(SUM(amount),0) FROM items
                    WHERE characterId=? AND selfId=57 AND amount>0 AND equipped=0 AND petData IS NULL",
                    [line.owner],|r|r.get(0)).map_err(sql_err)?;
                if held < n {
                    return Ok(Err("chest_retry_costs_10000_adena"));
                }
                tx_debit_by_self_id(tx, line.owner, 57, n)?;
            }
        } else {
            let mut rest = n;
            let mut take = tx
                .prepare_cached(
                    "DELETE FROM items WHERE id=? AND characterId=? AND selfId=?
                AND amount=1 AND equipped=0 AND petData IS NULL",
                )
                .map_err(sql_err)?;
            for &object in &q.item_object_ids {
                rest -= take
                    .execute(params![object, line.owner, line.id])
                    .map_err(sql_err)? as i64;
                if rest == 0 {
                    break;
                }
            }
            if rest != 0 {
                return Ok(Err("missing_item"));
            }
        }
        changed(sync, line.owner);
    }
    for line in edits.items.iter().filter(|i| i.amount > 0) {
        let Some(&(_, name)) = ALLIANCE_ITEMS.iter().find(|(id, _)| *id == line.id) else {
            return Ok(Err("invalid_quest_item"));
        };
        let created = tx_add_item(
            tx,
            None,
            line.owner,
            AddItemSpec {
                self_id: line.id,
                name: name.into(),
                amount: line.amount,
                enchant: 0,
                slot: 0,
                stackable: false,
            },
        )?;
        q.item_object_ids.extend(created.iter().map(|it| it.id));
        changed(sync, line.owner);
    }
    Ok(Ok(()))
}
