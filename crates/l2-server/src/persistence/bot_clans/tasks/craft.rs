//! One durable recipe attempt. The scroll, all materials, MP and success
//! roll are committed together, including an unsuccessful roll.
use super::supplies::{assigned, consume, deposit, log, verify};
use super::*;
use l2_items_core::recipe_items::RecipeEntry;
use std::collections::BTreeMap;
use warehouse::{Entry, deposits::next_revision};

pub(crate) struct Batch<'a> {
    pub owner: Owner,
    pub order: &'a Order,
    pub recipe: i32,
    pub customer: i64,
    pub smith: i64,
    pub known: bool,
    pub personal: BTreeMap<u32, i64>,
    pub roll: f64,
    pub now: i64,
}
pub(crate) struct Crafted {
    pub items: Vec<(i64, ItemRecord)>,
    pub made: i64,
}

pub(crate) fn materials(r: &RecipeEntry, learn: bool, batches: i64) -> BTreeMap<u32, i64> {
    let mut need = BTreeMap::<u32, i64>::new();
    for row in &r.materials {
        if row.self_id <= 0 || row.amount <= 0 {
            continue;
        }
        let qty = need.entry(row.self_id as u32).or_default();
        *qty = qty.saturating_add(i64::from(row.amount).saturating_mul(batches));
    }
    if learn {
        let qty = need.entry(r.recipe_item_id as u32).or_default();
        *qty = qty.saturating_add(1);
    }
    need
}

fn apply(tx: &Transaction<'_>, w: &LoadedWorldData, b: &Batch<'_>) -> io::Result<i64> {
    let o = b.order;
    let clan = o.clan_id;
    let r = w
        .recipe_by_id(b.recipe)
        .filter(|r| order_recipe(r))
        .ok_or_else(stale)?;
    let output = r.product_id as u32;
    verify(tx, b.owner, o, output)?;
    let work = &o.plan["craft"];
    if o.settings.strategy != Strategy::Craft
        || o.plan["kind"] != "craft"
        || work["nextRecipeId"] != r.recipe_id
        || work["customerId"] != b.customer
        || work["providerId"] != b.smith
        || !(0.0..1.0).contains(&b.roll)
    {
        return Err(stale());
    }
    assigned(tx, o, b.customer)?;
    assigned(tx, o, b.smith)?;
    let (class,level,skill,known):(u32,i32,Option<i32>,bool)=tx.prepare_cached("SELECT c.classId,c.level,
        (SELECT level FROM skills WHERE characterId=c.id AND selfId=172),
        EXISTS(SELECT 1 FROM character_recipes WHERE characterId=c.id AND recipeId=?2 AND type='dwarven')
        FROM characters c WHERE c.id=?1").map_err(sql_err)?
        .query_row(params![b.smith,r.recipe_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(sql_err)?;
    let rank = l2_items_core::store_craft::craft_level_for(
        true,
        skill,
        matches!(class, 56 | 57 | 118),
        level,
    );
    if rank < r.level || known != b.known {
        return Err(stale());
    }
    let now = b.now;
    let revision = next_revision(tx, clan, now)?;
    let key = format!("player-order:{}:craft:{revision}", o.id);
    let entry = Entry {
        clan,
        key: &key,
        revision,
        now,
    };
    for (id, n) in materials(r, !known, 1) {
        if matches!(id, 0 | 57) || n <= 0 {
            return Err(stale());
        }
        let personal = b.personal.get(&id).copied().unwrap_or(0);
        if !(0..=n).contains(&personal) {
            return Err(stale());
        }
        if personal > 0 {
            consume(tx, b.customer, id, personal)?;
        }
        let shared = n - personal;
        if shared > 0 {
            if warehouse::supplies::free(tx, clan, id)? < shared {
                return Err(stale());
            }
            take(tx, clan, id, shared, now)?;
            entry.post(tx, b.customer, id, shared, "withdraw")?;
        }
    }
    if !known {
        tx.prepare_cached(
            "INSERT INTO character_recipes(characterId,recipeId,type) VALUES(?,?,'dwarven')",
        )
        .map_err(sql_err)?
        .execute(params![b.smith, r.recipe_id])
        .map_err(sql_err)?;
    }
    let success = b.roll * 100. < f64::from(r.success_rate);
    let made = if success {
        i64::from(r.product_count)
    } else {
        0
    };
    if made > 0 {
        deposit(tx, w, clan, output, made, now)?;
        entry.post(tx, b.customer, output, made, "deposit")?;
    }
    log(
        tx,
        o,
        "player_order_craft",
        if success {
            "clan_craft_made"
        } else {
            "craft_failed"
        },
        json!({"orderId":o.id,"recipeId":r.recipe_id,"characterId":b.smith,"customerId":b.customer,"itemId":output,
            "amount":made,"learned":!known,"mp":r.mp_cost,"warehouseRevision":revision}),
        now,
    )?;
    Ok(made)
}

impl WorldStore {
    pub(crate) fn craft_order(
        &mut self,
        rows: &[BotLifeRow],
        bags: &[bot_storage::Inventory<'_>],
        batch: Batch<'_>,
    ) -> io::Result<Crafted> {
        if rows.len() != 1 + usize::from(batch.smith != batch.customer)
            || rows.len() != bags.len()
            || rows
                .first()
                .is_none_or(|r| r.character_id != batch.smith || !r.mp.is_finite() || r.mp < 0.)
            || rows.last().is_none_or(|r| r.character_id != batch.customer)
            || rows.iter().zip(bags).any(|(r, b)| {
                r.character_id != b.owner || self.changed_combat_kits.contains(&b.owner)
            })
        {
            return Err(stale());
        }
        let (items, made) = self.with_bot_batch(rows, &[], bags, |tx, w| {
            apply(tx, w.ok_or_else(stale)?, &batch)
        })?;
        if !batch.personal.is_empty() {
            self.changed_combat_kits.insert(batch.customer);
        }
        Ok(Crafted { items, made })
    }
}
