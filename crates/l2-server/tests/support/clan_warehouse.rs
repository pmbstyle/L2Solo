//! Compare stopped worlds across a live reboot. The simulation resumes before
//! the observer is ready, so warehouse changes must match newly committed trades.
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};

const ADENA: i64 = 57;

#[derive(Debug, PartialEq)]
struct Entry {
    id: i64,
    clan: i64,
    item: i64,
    amount: i64,
    operation: String,
}

#[derive(Debug, Default)]
pub struct Warehouse {
    pub rows: i64,
    pub adena: i64,
    pub duplicate_adena_stacks: usize,
    stock: BTreeMap<(i64, i64, i32), i64>,
    ledger: Vec<Entry>,
}

impl Warehouse {
    pub fn read(conn: &Connection) -> rusqlite::Result<Self> {
        let mut result = Self::default();
        let mut adena_clans = BTreeSet::new();
        let mut duplicates = BTreeSet::new();
        let mut stmt = conn.prepare(
            "SELECT w.clanId, w.selfId, w.enchant, w.amount FROM clan_warehouse_items w
             JOIN clans c ON c.id = w.clanId JOIN characters ch ON ch.id = c.leaderId
             WHERE ch.username LIKE 'bot\\_%' ESCAPE '\\' AND w.amount > 0",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let key = (row.get(0)?, row.get(1)?, row.get(2)?);
            let amount: i64 = row.get(3)?;
            result.rows += 1;
            *result.stock.entry(key).or_default() += amount;
            if key.1 == ADENA {
                result.adena += amount;
                if !adena_clans.insert(key.0) {
                    duplicates.insert(key.0);
                }
            }
        }
        result.duplicate_adena_stacks = duplicates.len();
        // IDs order commits even when switching from the accelerated clock to 1x.
        result.ledger = conn.prepare(
            "SELECT l.id, l.clanId, l.selfId, l.amount, l.operation FROM clan_warehouse_ledger l
             JOIN clans c ON c.id = l.clanId JOIN characters ch ON ch.id = c.leaderId
             WHERE ch.username LIKE 'bot\\_%' ESCAPE '\\' ORDER BY l.id",
        )?.query_map([], |r| Ok(Entry {
            id: r.get(0)?, clan: r.get(1)?, item: r.get(2)?, amount: r.get(3)?, operation: r.get(4)?,
        }))?.collect::<rusqlite::Result<_>>()?;
        Ok(result)
    }

    pub fn check_reboot(&self, after: &Self, failures: &mut Vec<String>) {
        if after.duplicate_adena_stacks != 0 {
            failures.push(format!(
                "CWH: {} clans with duplicate Adena stacks after reboot",
                after.duplicate_adena_stacks
            ));
        }
        let Some(entries) = after.ledger.strip_prefix(self.ledger.as_slice()) else {
            failures.push("CWH: pre-reboot ledger was truncated or changed".into());
            return;
        };
        let mut flows = BTreeMap::<(i64, i64), Flow>::new();
        for e in entries {
            let flow = flows.entry((e.clan, e.item)).or_default();
            match e.operation.as_str() {
                "deposit" | "clan_dues" | "clan_proof" | "hall_refund" | "castle_tax" => {
                    flow.credit += e.amount
                }
                "withdraw"
                | "clan_level"
                | "clan_gear_compensation"
                | "hall_bid"
                | "hall_rent"
                | "hall_upgrade"
                | "hall_services"
                | "castle_garrison" => flow.debit += e.amount,
                _ => failures.push(format!("CWH: unknown ledger entry {e:?}")),
            }
        }
        // The ledger has no enchant column. Bound gains and losses separately
        // so changing an item's enchant cannot cancel out with no exchange.
        let keys: BTreeSet<_> = self.stock.keys().chain(after.stock.keys()).collect();
        for key in keys {
            let delta = after.stock.get(key).copied().unwrap_or(0)
                - self.stock.get(key).copied().unwrap_or(0);
            let flow = flows.entry((key.0, key.1)).or_default();
            flow.gained += delta.max(0);
            flow.lost += (-delta).max(0);
        }
        for ((clan, item), flow) in flows {
            if flow.gained > flow.credit
                || flow.lost > flow.debit
                || flow.gained - flow.lost != flow.credit - flow.debit
            {
                failures.push(format!(
                    "CWH: unexplained reboot change for clan {clan} item {item}: {flow:?}"
                ));
            }
        }
        if !entries.is_empty() {
            println!("CWH transactions during reboot: {entries:?}");
        }
    }
}

#[derive(Default, Debug)]
struct Flow {
    credit: i64,
    debit: i64,
    gained: i64,
    lost: i64,
}

#[test]
fn only_matching_ledger_entries_explain_reboot_changes() {
    let mut before = Warehouse::default();
    before.stock.insert((1, ADENA, 0), 10_000);
    before.stock.insert((1, 123, 3), 1);
    let mut after = Warehouse {
        stock: before.stock.clone(),
        ..Default::default()
    };
    let valid = |after: &Warehouse| {
        let mut failures = Vec::new();
        before.check_reboot(after, &mut failures);
        failures.is_empty()
    };
    assert!(valid(&after));
    after.stock.insert((1, ADENA, 0), 8_240);
    assert!(!valid(&after));
    after.ledger.push(Entry {
        id: 1,
        clan: 2,
        item: ADENA,
        amount: 1_760,
        operation: "clan_gear_compensation".into(),
    });
    assert!(!valid(&after));
    after.ledger[0].clan = 1;
    assert!(valid(&after));
    after.stock.insert((1, ADENA, 0), 8_239);
    assert!(!valid(&after));
    after.stock.insert((1, ADENA, 0), 8_240);
    after.stock.remove(&(1, 123, 3));
    after.stock.insert((1, 123, 0), 1);
    assert!(!valid(&after));
}
