//! A store settlement commits independently of the simulation checkpoint.
//! Save the sale facts beside its wallet changes. Only a checkpoint that
//! includes this exact observation may remove it, even if the same stall
//! has traded again. Recovery never pays, delivers, or reopens a stall.
use super::*;

pub(super) fn install(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS bot_market_pending(
            line INTEGER NOT NULL, revision INTEGER NOT NULL,
            seller INTEGER NOT NULL, buyer INTEGER NOT NULL,
            owner INTEGER NOT NULL, item INTEGER NOT NULL,
            units INTEGER NOT NULL, price INTEGER NOT NULL, enchant INTEGER NOT NULL,
            town TEXT NOT NULL, at INTEGER NOT NULL, UNIQUE(line,revision)
        );",
    )
}

pub(crate) struct Sale {
    pub line: i64,
    pub revision: u64,
    pub seller: i64,
    pub buyer: i64,
    pub owner: i64,
    pub item: u32,
    pub units: i64,
    pub price: i64,
    pub enchant: i32,
    pub town: String,
    pub at: i64,
}

// Called after updating the shop revision and before committing the transfer.
// A packet can debit a single line from several source inventory objects.
pub(in crate::persistence) fn record(
    tx: &Transaction<'_>,
    shop: i64,
    seller: i64,
    buyer: i64,
    debits: &[(i64, i64)],
    now: i64,
) -> io::Result<()> {
    let mut insert=tx.prepare_cached(
        "INSERT INTO bot_market_pending(line,revision,seller,buyer,owner,item,units,price,enchant,town,at)
        SELECT l.id,s.revision,?3,?4,s.ownerId,l.selfId,?5,l.price,l.enchant,COALESCE(s.town,''),?6
        FROM afk_trade_lines l JOIN afk_trade_shops s ON s.id=l.shopId
        WHERE s.id=?1 AND l.id=?2
        ON CONFLICT(line,revision) DO UPDATE SET units=units+excluded.units"
    ).map_err(sql_err)?;
    for &(line, units) in debits {
        if insert
            .execute(params![shop, line, seller, buyer, units, now])
            .map_err(sql_err)?
            != 1
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "missing settled market line",
            ));
        }
    }
    Ok(())
}

impl WorldStore {
    pub(crate) fn pending_market_sales(&self) -> io::Result<Vec<Sale>> {
        let mut read = self
            .conn
            .prepare(
                "SELECT line,revision,seller,buyer,owner,item,units,price,enchant,town,at
              FROM bot_market_pending ORDER BY rowid",
            )
            .map_err(sql_err)?;
        read.query_map([], |r| {
            Ok(Sale {
                line: r.get(0)?,
                revision: r.get(1)?,
                seller: r.get(2)?,
                buyer: r.get(3)?,
                owner: r.get(4)?,
                item: r.get(5)?,
                units: r.get(6)?,
                price: r.get(7)?,
                enchant: r.get(8)?,
                town: r.get(9)?,
                at: r.get(10)?,
            })
        })
        .map_err(sql_err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(sql_err)
    }
}

pub(super) fn confirm(tx: &Transaction<'_>, sales: &[(i64, u64)]) -> io::Result<()> {
    if sales.is_empty() {
        return Ok(());
    }
    let mut remove = tx
        .prepare_cached("DELETE FROM bot_market_pending WHERE line=?1 AND revision=?2")
        .map_err(sql_err)?;
    for &(line, revision) in sales {
        remove.execute(params![line, revision]).map_err(sql_err)?;
    }
    Ok(())
}
