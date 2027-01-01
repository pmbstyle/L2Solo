//! A bounded price ring per item, one demand accumulator per town and
//! one private counter per trader. Dirty rows share the bot checkpoint
//! transaction. Replaying a batch cannot create a second sale.
use super::*;
pub(super) mod journal;
use l2_bot_economy_core::market_counters::{
    CounterKey, CounterSnapshotRow, ItemSnapshotRow, MarketCountersEngine, TownRateEntry,
    TownSnapshotRow, TradeDemandEngine, TradeDemandRow, TradeDemandTownRow, is_valid_town,
};
use serde::{Deserialize, Serialize};

pub(super) fn install(c: &Connection) -> rusqlite::Result<()> {
    journal::install(c)?;
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS bot_market_evidence(
        key TEXT PRIMARY KEY, value TEXT NOT NULL
    ) WITHOUT ROWID;",
    )
}

#[derive(Default)]
pub(crate) struct Batch {
    pub revision: u64,
    pub confirmed: Vec<(i64, u64)>,
    pub rows: Vec<Row>,
    pub own: Vec<(i64, CounterKey, u64)>,
}

type Demand = Option<(u64, Vec<(String, f64, f64, f64)>)>;

#[derive(Serialize, Deserialize)]
pub(crate) enum Row {
    // A fixed reserve can sell even before the first real board deal.
    Flow {
        key: String,
        flow: u64,
    },
    Supply {
        id: u32,
        demand: Demand,
    },
    Category {
        key: String,
        deals: u64,
        rate: f64,
        at: f64,
        index: f64,
        indexed: bool,
        movement: Option<f64>,
        towns: Vec<(String, f64, f64)>,
        flow: u64,
    },
    Item {
        id: u32,
        deals: u64,
        units: f64,
        prices: Vec<f64>,
        sellers: Vec<i64>,
        buyers: Vec<i64>,
        demand: Demand,
    },
}

impl Row {
    fn key(&self) -> String {
        match self {
            Row::Category { key, .. } | Row::Flow { key, .. } => format!("c:{key}"),
            Row::Item { id, .. } | Row::Supply { id, .. } => format!("i:{id}"),
        }
    }
    pub fn category(c: &MarketCountersEngine, key: CounterKey) -> Self {
        let Some(info) = c.counter_snapshot(key) else {
            return Self::Flow {
                key: key.as_str().into(),
                flow: c.flow_count(key),
            };
        };
        Self::Category {
            key: info.key,
            deals: info.deals,
            rate: info.rate,
            at: info.at,
            index: info.index,
            indexed: info.indexed,
            movement: info.move_rate,
            flow: c.flow_count(key),
            towns: c
                .town_snapshot(key)
                .into_iter()
                .flat_map(|t| t.entries)
                .map(|r| (r.town, r.rate, r.at))
                .collect(),
        }
    }
    pub fn item(c: &MarketCountersEngine, d: &TradeDemandEngine, id: u32) -> Self {
        let demand = d.row(id).map(|q| {
            (
                q.deals,
                q.towns
                    .into_iter()
                    .map(|r| (r.town, r.units, r.arrivals, r.at))
                    .collect(),
            )
        });
        let Some(info) = c.item_snapshot(id) else {
            return Self::Supply { id, demand };
        };
        Self::Item {
            id,
            deals: info.deals,
            units: info.units,
            prices: info.prices,
            sellers: info.sellers,
            buyers: info.buyers,
            demand,
        }
    }
    pub fn apply(self, c: &mut MarketCountersEngine, d: &mut TradeDemandEngine) {
        match self {
            Self::Category {
                key,
                deals,
                rate,
                at,
                index,
                indexed,
                movement,
                flow,
                towns,
            } => {
                let Some(k) = CounterKey::parse(&key) else {
                    return;
                };
                if !c.apply_counter_row(CounterSnapshotRow {
                    key: key.clone(),
                    deals,
                    rate,
                    at,
                    index,
                    indexed,
                    move_rate: movement,
                }) {
                    return;
                }
                c.set_flow(k, flow);
                c.apply_town_row(TownSnapshotRow {
                    key,
                    entries: towns
                        .into_iter()
                        .filter(|(town, rate, _)| is_valid_town(town) && *rate >= 0.)
                        .map(|(town, rate, at)| TownRateEntry { town, rate, at })
                        .collect(),
                });
            }
            Self::Item {
                id,
                deals,
                units,
                prices,
                sellers,
                buyers,
                demand,
            } => {
                if !c.apply_item_row(ItemSnapshotRow {
                    self_id: id,
                    deals,
                    units,
                    prices,
                    sellers,
                    buyers,
                }) {
                    return;
                }
                Self::apply_demand(id, demand, d);
            }
            Self::Flow { key, flow } => {
                if let Some(k) = CounterKey::parse(&key) {
                    c.set_flow(k, flow);
                }
            }
            Self::Supply { id, demand } => Self::apply_demand(id, demand, d),
        }
    }

    fn apply_demand(id: u32, demand: Demand, d: &mut TradeDemandEngine) {
        if let Some((deals, rows)) = demand {
            d.apply_row(TradeDemandRow {
                self_id: id,
                deals,
                towns: rows
                    .into_iter()
                    .map(|(town, units, arrivals, at)| TradeDemandTownRow {
                        town,
                        units,
                        arrivals,
                        at,
                    })
                    .collect(),
            });
        }
    }
}

impl Batch {
    pub fn empty(&self) -> bool {
        self.own.is_empty() && self.rows.is_empty() && self.confirmed.is_empty()
    }
    pub fn persist(&self, tx: &Transaction<'_>) -> io::Result<()> {
        if self.empty() {
            return Ok(());
        }
        journal::confirm(tx, &self.confirmed)?;
        let mut evidence = tx
            .prepare_cached(
                "INSERT INTO bot_market_evidence(key,value) VALUES (?1,?2)
            ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            )
            .map_err(sql_err)?;
        for row in &self.rows {
            evidence
                .execute(params![
                    row.key(),
                    serde_json::to_string(row).map_err(io::Error::other)?
                ])
                .map_err(sql_err)?;
        }
        // Durable bot_market_counts is shared with the JS world. Ignore
        // deleted owners and never let an older snapshot reduce experience.
        let mut counts = tx
            .prepare_cached(
                "INSERT INTO bot_market_counts(characterId,counter,deals)
            SELECT ?1,?2,?3 WHERE EXISTS(SELECT 1 FROM bot_life_state WHERE characterId=?1)
            ON CONFLICT(characterId,counter) DO UPDATE SET deals=MAX(deals,excluded.deals)",
            )
            .map_err(sql_err)?;
        for &(owner, key, n) in &self.own {
            counts
                .execute(params![owner, key.as_str(), n.min(i64::MAX as u64)])
                .map_err(sql_err)?;
        }
        Ok(())
    }
}

impl WorldStore {
    pub(crate) fn market_history(&self) -> io::Result<Batch> {
        let mut data = Batch::default();
        let mut rows = self
            .conn
            .prepare("SELECT key,value FROM bot_market_evidence")
            .map_err(sql_err)?;
        let mut it = rows.query([]).map_err(sql_err)?;
        while let Some(row) = it.next().map_err(sql_err)? {
            if let (Ok(key), Ok(value)) = (row.get::<_, String>(0), row.get::<_, String>(1))
                && let Ok(r) = serde_json::from_str::<Row>(&value)
                && r.key() == key
            {
                data.rows.push(r);
            }
        }
        let mut owners = self
            .conn
            .prepare("SELECT characterId,counter,deals FROM bot_market_counts WHERE deals>0")
            .map_err(sql_err)?;
        let mut it = owners.query([]).map_err(sql_err)?;
        while let Some(row) = it.next().map_err(sql_err)? {
            if let (Ok(id), Ok(key), Ok(n)) = (
                row.get::<_, i64>(0),
                row.get::<_, String>(1),
                row.get::<_, u64>(2),
            ) && let Some(counter) = CounterKey::parse(&key)
            {
                data.own.push((id, counter, n));
            }
        }
        Ok(data)
    }
}
