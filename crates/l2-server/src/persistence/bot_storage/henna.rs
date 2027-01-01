//! A symbol, the currency and the dyes (including a clan contribution)
//! commit with the same bot life row. Never spend the player's item 57
//! balance instead of the authoritative bot wallet.
use super::*;
use l2_c4_rules_core::henna::{HENNA_EQUIP_DYE_COUNT, HENNA_MAX_SLOTS};

pub(crate) type Slots = [Option<i32>; HENNA_MAX_SLOTS];
pub(crate) const REQUIRED: i64 = HENNA_EQUIP_DYE_COUNT as i64;

pub(crate) struct Draw {
    pub symbol: i32,
    pub maker: u32,
    pub before: Slots,
    pub index: usize,
    pub wallet: i64,
    pub clan: i64,
    pub from_clan: i64,
}

fn stale() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "invalid or outdated symbol order",
    )
}

fn read_slots(db: &Connection, id: i64) -> io::Result<Slots> {
    let mut stmt = db
        .prepare_cached("SELECT slot,symbolId FROM character_hennas WHERE characterId=?")
        .map_err(sql_err)?;
    let rows = stmt
        .query_map([id], |r| Ok((r.get::<_, i32>(0)?, r.get::<_, i32>(1)?)))
        .map_err(sql_err)?;
    let mut slots = Slots::default();
    for r in rows {
        let (n, s) = r.map_err(sql_err)?;
        *slots
            .get_mut(n.saturating_sub(1) as usize)
            .ok_or_else(stale)? = Some(s);
    }
    Ok(slots)
}

impl WorldStore {
    pub(crate) fn bot_symbols(&self) -> io::Result<HashMap<i64, Slots>> {
        let mut rows = HashMap::<i64, Slots>::new();
        let mut stmt = self.conn.prepare_cached(
          "SELECT h.characterId,h.slot,h.symbolId FROM character_hennas h JOIN bot_life_state b ON b.characterId=h.characterId WHERE h.slot BETWEEN 1 AND 3").map_err(sql_err)?;
        let source = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, usize>(1)?,
                    r.get::<_, i32>(2)?,
                ))
            })
            .map_err(sql_err)?;
        for row in source {
            let (id, n, s) = row.map_err(sql_err)?;
            rows.entry(id).or_default()[n - 1] = Some(s);
        }
        Ok(rows)
    }

    pub(crate) fn draw_bot_symbol(
        &mut self,
        row: BotLifeRow,
        bag: Inventory<'_>,
        d: Draw,
    ) -> io::Result<()> {
        let owner = row.character_id;
        let class = row.class_id;
        let paid = d.wallet.checked_sub(row.adena).ok_or_else(stale)?;
        let now = row.updated_at;
        if row.adena < 0
            || paid < 0
            || row.hp <= 0.
            || bag.owner != owner
            || !bag.items.is_empty()
            || !bag.objects.is_empty()
            || !bag.storage.is_empty()
            || !bag.recipes.is_empty()
            || !bag.souls.is_empty()
            || !(0..=REQUIRED).contains(&d.from_clan)
            || d.before.get(d.index) != Some(&None)
            || d.before.contains(&Some(d.symbol))
        {
            return Err(stale());
        }
        self.with_bot_batch(&[row], &[], &[bag], |tx, world| {
            let w = world.ok_or_else(stale)?;
            let symbol = w.henna_by_symbol.get(&d.symbol).ok_or_else(stale)?;
            let dye = symbol.dye_item_id as u32;
            if symbol.price != paid
                || read_slots(tx, owner)? != d.before
                || !w
                    .henna_trees_by_class
                    .get(&class)
                    .is_some_and(|tree| tree.contains(&d.symbol))
                || !w.npc_templates.get(&d.maker).is_some_and(|npc| {
                    npc.title.eq_ignore_ascii_case("Symbol Maker")
                        || npc.kind.eq_ignore_ascii_case("SymbolMaker")
                })
            {
                return Err(stale());
            }
            if d.from_clan > 0 {
                d.withdraw(tx, owner, class, dye, now)?;
            }
            if d.from_clan < REQUIRED {
                tx_debit_by_self_id(tx, owner, dye, REQUIRED - d.from_clan)?;
            }
            tx.execute(
                "INSERT INTO character_hennas(characterId,slot,symbolId) VALUES(?,?,?)",
                params![owner, d.index as i32 + 1, d.symbol],
            )
            .map_err(sql_err)?;
            Ok(())
        })?;
        Ok(())
    }
}

impl Draw {
    fn withdraw(
        &self,
        tx: &Transaction<'_>,
        owner: i64,
        class: i32,
        dye: u32,
        now: i64,
    ) -> io::Result<()> {
        let member: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM characters WHERE id=? AND clanId=? AND classId=?)",
                params![owner, self.clan, class],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        let free = bot_clans::warehouse::supplies::free(tx, self.clan, dye)?;
        let held: i64 = tx
            .query_row(
                "SELECT COALESCE(SUM(amount),0) FROM items
             WHERE characterId=? AND selfId=? AND equipped=0 AND petData IS NULL",
                params![owner, dye],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if !member || free < self.from_clan || held != REQUIRED - self.from_clan {
            return Err(stale());
        }
        bot_clans::take(tx, self.clan, dye, self.from_clan, now)?;
        bot_clans::ledger(
            tx,
            self.clan,
            owner,
            dye,
            self.from_clan,
            "withdraw",
            &format!("henna:{owner}:{}:{now}", self.symbol),
            now,
        )?;
        Ok(())
    }
}
