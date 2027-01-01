//! A C4 castle and its clan warehouse share one SQLite transaction. Decisions
//! about an autonomous lord always use current characters and membership.
use super::*;
use l2_siege_core::tax::{MAX_ADENA, STARTING_TAX_PCT};
use serde_json::{Value, json};

const RESERVE: i64 = 10_000;
const HOUR: i64 = 3_600_000;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Settlement {
    pub treasury: i64,
    pub tax: i64,
    pub review_at: i64,
}

fn read(tx: &Transaction<'_>, castle: u32, owner: i64) -> io::Result<Value> {
    let raw: Option<String> = tx
        .prepare_cached("SELECT state FROM castle_sieges WHERE castleId=?")
        .map_err(sql_err)?
        .query_row([castle], |r| r.get(0))
        .optional()
        .map_err(sql_err)?;
    let Some(raw) = raw else { return Err(stale()) };
    let state: Value =
        serde_json::from_str(&raw).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if !state.is_object()
        || state
            .get("ownerClanId")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            != owner
        || owner < 0
        || state
            .get("residence")
            .is_some_and(|r| !r.is_object() && !r.is_null())
    {
        return Err(stale());
    }
    Ok(state)
}
pub(super) fn save(tx: &Transaction<'_>, castle: u32, state: &Value) -> io::Result<()> {
    let changed = tx
        .prepare_cached("UPDATE castle_sieges SET state=? WHERE castleId=?")
        .map_err(sql_err)?
        .execute(params![state.to_string(), castle])
        .map_err(sql_err)?;
    if changed != 1 {
        return Err(stale());
    }
    Ok(())
}

struct Lord {
    leader: i64,
    generated: bool,
}

fn lord(tx: &Transaction<'_>, owner: i64) -> io::Result<Option<Lord>> {
    // The garrison accepts a full bot clan, including named static bots.
    // Tax automation is limited to generated lords, never craft services.
    tx.prepare_cached("SELECT c.leaderId,
        ((lower(COALESCE(life.accountName,'')) GLOB 'bot_pop_*' OR lower(COALESCE(life.accountName,'')) GLOB 'bot_scale_*'
          OR lower(m.username) GLOB 'bot_pop_*' OR lower(m.username) GLOB 'bot_scale_*'
          OR COALESCE(json_extract(life.statsJson,'$.generatedCold'),0)=1)
         AND lower(m.username) NOT GLOB 'bot_craft_*'
         AND lower(COALESCE(life.accountName,'')) NOT GLOB 'bot_craft_*'
         AND COALESCE(json_extract(life.statsJson,'$.craftStationId'),'') IN ('',0)
         AND COALESCE(json_extract(life.statsJson,'$.craftShop'),'') IN ('',0))
        FROM clans c JOIN characters m ON m.id=c.leaderId AND m.clanId=c.id
        JOIN clan_simulation_clans s ON s.clanId=c.id AND s.mode='autonomous'
        LEFT JOIN bot_life_state life ON life.characterId=m.id
        WHERE c.id=? AND c.dissolvingExpiryTime=0 AND NOT EXISTS (
            SELECT 1 FROM characters p LEFT JOIN bot_life_state b ON b.characterId=p.id
            WHERE p.clanId=c.id AND COALESCE(NULLIF(b.accountName,''),p.username,'') NOT GLOB 'bot_*'
            AND COALESCE(json_extract(b.statsJson,'$.generatedCold'),0)<>1
        )").map_err(sql_err)?.query_row([owner], |r| Ok(Lord{leader:r.get(0)?, generated:r.get(1)?})).optional().map_err(sql_err)
}

fn record(
    tx: &Transaction<'_>,
    owner: i64,
    leader: i64,
    castle: u32,
    qty: i64,
    operation: &str,
    now: i64,
) -> io::Result<()> {
    let revision = super::warehouse::revision(tx, owner, now)?;
    tx.execute("INSERT INTO clan_warehouse_ledger(clanId,characterId,selfId,amount,operation,resolveKey,warehouseRevision,createdAt)
            VALUES(?,?,57,?,?,?,?,?)", params![owner,leader,qty,operation,format!("castle:{castle}:{revision}"),revision,now]).map_err(sql_err)?;
    Ok(())
}

impl WorldStore {
    /// Initialize a lord once, then sweep only the spendable excess each hour.
    /// Read the actual treasury inside the transaction, not a cached quote.
    pub(crate) fn settle_castle(
        &mut self,
        castle: u32,
        owner: i64,
        now: i64,
    ) -> io::Result<Option<Settlement>> {
        if owner <= 0 {
            return Err(stale());
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let mut state = read(&tx, castle, owner)?;
        if active(&state, now) {
            return Ok(None);
        }
        let (mut tax, mut treasury) = decode_residence_finance(&state);
        let finance = state.pointer("/residence/botFinance");
        let same = finance.and_then(|a| a["owner"].as_i64()) == Some(owner);
        if same
            && let Some(until) = finance.and_then(|a| a["settleAt"].as_i64())
            && until > now
        {
            return Ok(Some(Settlement {
                treasury,
                tax,
                review_at: until,
            }));
        }
        let Some(lord) = lord(&tx, owner)?.filter(|l| l.generated) else {
            if finance.is_some() {
                state["residence"]
                    .as_object_mut()
                    .ok_or_else(stale)?
                    .remove("botFinance");
                save(&tx, castle, &state)?;
                tx.commit().map_err(sql_err)?;
            }
            return Ok(None);
        };
        if same && treasury > RESERVE {
            let held: i64 = tx
                .query_row(
                    "SELECT COALESCE(SUM(amount),0) FROM clan_warehouse_items
                WHERE clanId=? AND selfId=57 AND enchant=0 AND petData IS NULL",
                    [owner],
                    |r| r.get(0),
                )
                .map_err(sql_err)?;
            let qty = (treasury - RESERVE).min(MAX_ADENA.saturating_sub(held));
            if qty > 0 {
                credit(&tx, None, owner, qty, now)?;
                record(&tx, owner, lord.leader, castle, qty, "castle_tax", now)?;
                treasury -= qty;
            }
        } else if !same {
            tax = STARTING_TAX_PCT;
        }
        let review_at = now.saturating_add(HOUR);
        state["residence"]["tax"] = tax.into();
        state["residence"]["treasury"] = treasury.into();
        state["residence"]["botFinance"] = json!({"owner":owner,"settleAt":review_at});
        save(&tx, castle, &state)?;
        tx.commit().map_err(sql_err)?;
        Ok(Some(Settlement {
            treasury,
            tax,
            review_at,
        }))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SiegeWindow {
    pub castle: u32,
    pub owner: i64,
    pub starts_at: i64,
    pub ends_at: i64,
}

fn active(s: &Value, now: i64) -> bool {
    s.get("siegeWindow").is_some_and(|w| {
        w["startsAt"].as_i64().is_some_and(|t| t <= now)
            && w["endsAt"].as_i64().is_some_and(|t| t > now)
    }) || s.get("battle").is_some_and(Value::is_object)
        && s["endsAt"].as_i64().is_none_or(|t| t > now)
}

impl WorldStore {
    pub(crate) fn active_siege_windows(
        &self,
        now: i64,
    ) -> io::Result<Vec<(SiegeWindow, Option<battle::Battle>)>> {
        let mut q = self
            .conn
            .prepare_cached("SELECT castleId,state FROM castle_sieges")
            .map_err(sql_err)?;
        let mut rows = q.query([]).map_err(sql_err)?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().map_err(sql_err)? {
            let Ok(s) = serde_json::from_str::<Value>(&row.get::<_, String>(1).map_err(sql_err)?)
            else {
                continue;
            };
            let w = &s["siegeWindow"];
            let (Some(starts_at), Some(ends_at)) = (w["startsAt"].as_i64(), w["endsAt"].as_i64())
            else {
                continue;
            };
            if starts_at <= now && now < ends_at {
                let window = SiegeWindow {
                    castle: row.get(0).map_err(sql_err)?,
                    owner: s["ownerClanId"].as_i64().unwrap_or(0),
                    starts_at,
                    ends_at,
                };
                let field = w.get("field").and_then(|v| {
                    serde_json::from_value(v.clone())
                        .map_err(|e| {
                            eprintln!("l2-server: invalid field for castle {}: {e}", window.castle)
                        })
                        .ok()
                });
                out.push((window, field));
            }
        }
        Ok(out)
    }

    /// Reserve the native roster once for the whole window. A persisted null
    /// is a decision too. A later deposit or change of owner cannot buy a retry.
    pub(crate) fn begin_castle_defense(
        &mut self,
        window: SiegeWindow,
        fee: Option<i64>,
        now: i64,
    ) -> io::Result<(bool, i64)> {
        let SiegeWindow {
            castle,
            owner,
            starts_at,
            ends_at,
        } = window;
        if starts_at > now || now >= ends_at || castle == 0 || owner < 0 {
            return Err(stale());
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        if owner == 0 {
            tx.execute("INSERT INTO castle_sieges(castleId,state) VALUES(?,'{}') ON CONFLICT(castleId) DO NOTHING",[castle]).map_err(sql_err)?;
        }
        let mut state = read(&tx, castle, owner)?;
        let (_, mut treasury) = decode_residence_finance(&state);
        let current = &state["siegeWindow"];
        if current["startsAt"].as_i64() == Some(starts_at) {
            let free = owner == 0 && current["owner"].as_i64() == Some(0);
            let paid = current["garrisonFee"].as_i64().is_some_and(|p| p > 0);
            return Ok((
                (free || paid)
                    && current["owner"].as_i64() == Some(owner)
                    && current["captured"] != true,
                treasury,
            ));
        }
        if current["endsAt"].as_i64().is_some_and(|t| t > now) {
            return Err(stale());
        }
        let legacy = state
            .get("battle")
            .filter(|_| state["startsAt"].as_i64() == Some(starts_at));
        let imported = legacy.is_some_and(Value::is_object);
        let captured = legacy.is_some_and(|b| b["captured"] == true)
            || state.get("battleEndsAt").and_then(Value::as_i64) == Some(ends_at);
        let prior = legacy.and_then(|b| b.get("garrisonFee"));
        let mut paid = None;
        if owner > 0 && !captured {
            if let Some(previous) = prior.filter(|x| x.as_i64() != Some(0)) {
                paid = previous.as_i64().filter(|&p| p > 0);
            } else if let Some(fee) = fee.filter(|f| (1..=MAX_ADENA).contains(f))
                && let Some(lord) = lord(&tx, owner)?
                && (prior.is_none() || !lord.generated)
            {
                let from_treasury = fee.min(treasury);
                let remaining = fee - from_treasury;
                if remaining == 0 || available(&tx, owner, 57)? >= remaining {
                    if remaining > 0 {
                        take(&tx, owner, 57, remaining, now)?;
                        record(
                            &tx,
                            owner,
                            lord.leader,
                            castle,
                            remaining,
                            "castle_garrison",
                            now,
                        )?;
                    }
                    treasury -= from_treasury;
                    state["residence"]["treasury"] = treasury.into();
                    paid = Some(fee);
                }
            }
        }
        // Only a live JS battle with the same start time can contribute
        // orders. Old parties must not inherit orders from a previous siege.
        if !imported {
            state
                .as_object_mut()
                .ok_or_else(stale)?
                .remove("playerPlans");
        }
        state["siegeWindow"] = json!({"startsAt":starts_at,"endsAt":ends_at,"owner":owner,"captured":captured,"garrisonFee":paid});
        save(&tx, castle, &state)?;
        tx.commit().map_err(sql_err)?;
        Ok(((owner == 0 || paid.is_some()) && !captured, treasury))
    }
}
