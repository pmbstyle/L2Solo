//! The planner may yield to HTTP. It never owns a clan across that wait.
//! The next projection starts from the current ledger. The final transaction
//! still checks the leader, roster, player order and the state it read.
use super::*;
use l2_clan_core::strategy_equip as policy;
use rusqlite::TransactionBehavior;
use serde_json::Value;

pub(crate) struct Input {
    pub state: Value,
    pub wallet: i64,
    pub contributed: i64,
    raw: String,
}

pub(crate) fn install(c: &Connection) -> rusqlite::Result<()> {
    const HISTORY: &str = include_str!("../../../../../database/sql/history.sql");
    let start = HISTORY
        .find("CREATE TABLE IF NOT EXISTS clan_goal_events (")
        .expect("clan history");
    let end = HISTORY
        .find("CREATE TABLE IF NOT EXISTS clan_actions (")
        .expect("clan actions");
    c.execute_batch(&HISTORY[start..end])
}

fn owned(state: &Value) -> bool {
    let order = &state["goal"];
    state.is_object()
        && state.get("mode").is_none_or(|v| v == "autonomous")
        && !(order["controlledBy"] == "player" && order["status"] != "completed")
}

pub(crate) fn state_json(c: &Connection, clan: i64) -> io::Result<String> {
    c.prepare_cached("SELECT stateJson FROM clan_simulation_clans WHERE clanId=?")
        .and_then(|mut s| s.query_row([clan], |r| r.get(0)).optional())
        .map_err(sql_err)
        .map(|v| v.unwrap_or_else(|| "{}".to_owned()))
}

pub(crate) fn roster_matches(c: &Connection, clan: i64, members: &[i64]) -> io::Result<bool> {
    let mut stmt = c
        .prepare_cached("SELECT id FROM characters WHERE clanId=? ORDER BY id")
        .map_err(sql_err)?;
    let mut expected = members.to_vec();
    expected.sort_unstable();
    let mut roster = stmt.query([clan]).map_err(sql_err)?;
    for id in expected {
        let Some(row) = roster.next().map_err(sql_err)? else {
            return Ok(false);
        };
        if row.get::<_, i64>(0).map_err(sql_err)? != id {
            return Ok(false);
        }
    }
    Ok(roster.next().map_err(sql_err)?.is_none())
}

impl Input {
    pub(crate) fn previous(&self) -> Option<&Value> {
        let s = &self.state["strategy"];
        (s["version"] == 1
            && s["objective"]
                .as_str()
                .and_then(policy::label_for)
                .is_some())
        .then_some(s)
    }
}

impl WorldStore {
    /// Called once at boot, including when the provider has been disabled.
    pub(crate) fn saved_bot_strategies(&self) -> io::Result<Vec<(i64, Value)>> {
        let mut q = self
            .conn
            .prepare_cached(
                "SELECT clanId,stateJson FROM clan_simulation_clans
            WHERE mode='autonomous' AND json_extract(stateJson,'$.strategy.version')=1",
            )
            .map_err(sql_err)?;
        let mut out = vec![];
        let mut rows = q.query([]).map_err(sql_err)?;
        while let Some(row) = rows.next().map_err(sql_err)? {
            let raw: String = row.get(1).map_err(sql_err)?;
            if let Ok(mut state) = serde_json::from_str::<Value>(&raw)
                && owned(&state)
                && state["strategy"]["objective"]
                    .as_str()
                    .and_then(policy::label_for)
                    .is_some()
            {
                out.push((row.get(0).map_err(sql_err)?, state["strategy"].take()));
            }
        }
        Ok(out)
    }

    pub(crate) fn strategy_input(
        &self,
        owner: Owner,
        members: &[i64],
    ) -> io::Result<Option<Input>> {
        let c = &self.conn;
        if !owner.valid(c)? || !roster_matches(c, owner.clan, members)? {
            return Ok(None);
        }
        let raw = state_json(c, owner.clan)?;
        let state = serde_json::from_str(&raw).map_err(|_| stale())?;
        if !owned(&state) {
            return Ok(None);
        }
        Ok(Some(Input {
            state,
            raw,
            wallet: available(c, owner.clan, 57)?,
            contributed: if owner.level < 2 { paid(c, owner)? } else { 0 },
        }))
    }

    pub(crate) fn save_bot_strategy(
        &mut self,
        owner: Owner,
        members: &[i64],
        expected: &Input,
        strategy: &Value,
        finished: Option<&Value>,
        now: i64,
    ) -> io::Result<bool> {
        let objective = strategy["objective"].as_str().ok_or_else(stale)?;
        let payload = strategy.to_string();
        if strategy["version"] != 1
            || policy::label_for(objective).is_none()
            || payload.len() > 12000
            || !owned(&expected.state)
        {
            return Err(stale());
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        owner.authorize(&tx, now)?;
        if state_json(&tx, owner.clan)? != expected.raw
            || !roster_matches(&tx, owner.clan, members)?
            || expected.wallet != available(&tx, owner.clan, 57)?
            || owner.level < 2 && expected.contributed != paid(&tx, owner)?
        {
            return Err(stale());
        }
        let previous = &expected.state["strategy"];
        let changed = previous["objective"] != strategy["objective"]
            || previous["selectedAt"] != strategy["selectedAt"];
        let mut state = expected.state.clone();
        if changed {
            for key in [
                "goal",
                "productionGoal",
                "recruitmentDemand",
                "recruitmentScan",
            ] {
                // A completed player order stays available for the player's history.
                if state[key]["controlledBy"] != "player" {
                    state[key] = Value::Null;
                }
            }
        }
        state["strategy"] = strategy.clone();
        state["updatedAt"] = now.into();
        tx.prepare_cached(
            "UPDATE clan_simulation_clans SET stateJson=?,updatedAt=? WHERE clanId=?",
        )
        .and_then(|mut s| s.execute(params![state.to_string(), now, owner.clan]))
        .map_err(sql_err)?;
        let event = |kind: &str, s: &Value| -> io::Result<()> {
            tx.prepare_cached("INSERT INTO clan_goal_events(clanId,eventType,goalType,plan,reasonCode,payloadJson,occurredAt)
                VALUES(?,?,'strategy',?,?,?,?)").and_then(|mut q|q.execute(params![owner.clan,kind,
                s["objective"].as_str().unwrap_or_default(),s["reason"].as_str().unwrap_or_default(),s.to_string(),now])).map_err(sql_err)?;
            Ok(())
        };
        if previous["status"] != "completed"
            && let Some(old) = finished.filter(|s| s["status"] == "completed")
        {
            event("strategy_completed", old)?;
        }
        if changed {
            event("strategy_selected", strategy)?;
        }
        tx.commit().map_err(sql_err)?;
        Ok(changed)
    }
}
