//! JS-compatible playerPlans are scoped to one battle. A transfer updates
//! every affected castle under one write lock and preserves unrelated
//! finance, ownership, registrations, and other clans' orders.
use super::*;
use castle::SiegeWindow;
use l2_siege_core::{
    orders::{Kind, Order, Plan, Scope},
    rules::MIN_CLAN_LEVEL,
};
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Clone, Debug)]
pub(crate) struct Saved {
    pub window: SiegeWindow,
    original: Plan,
    pub plan: Plan,
}
impl Saved {
    pub fn changed(&self) -> bool {
        self.plan != self.original
    }
    pub fn accept(&mut self) {
        self.original.clone_from(&self.plan);
    }
}

fn authority(db: &Connection, clan: i64, leader: i64) -> io::Result<bool> {
    db.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM clans k JOIN characters c
        ON c.id=k.leaderId AND c.clanId=k.id WHERE k.id=? AND c.id=?
        AND k.level>=? AND k.dissolvingExpiryTime=0)",
    )
    .map_err(sql_err)?
    .query_row(params![clan, leader, MIN_CLAN_LEVEL], |r| r.get(0))
    .map_err(sql_err)
}

fn scopes(value: &Value, seen: &mut HashSet<Scope>) -> io::Result<Vec<Scope>> {
    value
        .as_array()
        .ok_or_else(stale)?
        .iter()
        .map(|v| {
            v.as_str()
                .and_then(Scope::parse)
                .filter(|s| seen.insert(*s))
                .ok_or_else(stale)
        })
        .collect()
}

fn number(x: &Value) -> Option<u32> {
    u32::try_from(x.as_u64()?).ok()
}

fn decode(s: &Value, leader: i64, defending: bool) -> io::Result<Plan> {
    let mut plan = Plan {
        leader,
        defending,
        ..Default::default()
    };
    if s.is_null()
        || s["leaderId"].as_i64() != Some(leader)
        || s["side"].as_str().unwrap_or("attacker")
            != if defending { "defender" } else { "attacker" }
    {
        return Ok(plan);
    }
    plan.sequence = number(&s["sequence"]).unwrap_or_default();
    let mut seen = HashSet::new();
    let mut ids = HashSet::new();
    for o in s["active"].as_array().ok_or_else(stale)? {
        let id = number(&o["id"])
            .filter(|&i| i > 0 && ids.insert(i))
            .ok_or_else(stale)?;
        let kind = o["kind"].as_str().and_then(Kind::parse).ok_or_else(stale)?;
        let target = o["target"].as_str().ok_or_else(stale)?.to_owned();
        let groups = scopes(&o["groups"], &mut seen)?;
        if groups.is_empty() {
            return Err(stale());
        }
        let person = |key: &str| number(&o[key]).filter(|i| *i != 0).map(i64::from);
        let (engineer, backup) = if kind == Kind::Golem {
            let a = person("engineer").ok_or_else(stale)?;
            let b = person("backup");
            if b == Some(a) {
                return Err(stale());
            }
            (Some(a), b)
        } else {
            (None, None)
        };
        plan.sequence = plan.sequence.max(id);
        plan.active.push(Order {
            id,
            kind,
            target,
            groups,
            engineer,
            backup,
        });
    }
    if !s["pendingReleases"].is_null() {
        plan.pending_releases = scopes(&s["pendingReleases"], &mut seen)?;
    }
    Ok(plan)
}
fn encode(p: &Plan) -> Value {
    let keys = |groups: &[Scope]| groups.iter().map(|s| s.key()).collect::<Vec<_>>();
    let active:Vec<_>=p.active.iter().map(|o|{
        let mut v=json!({"id":o.id,"run":o.id,"kind":o.kind.name(),"target":o.target,"groups":keys(&o.groups)});
        if o.kind==Kind::Golem{
            v["engineer"]=json!(o.engineer);
            v["backup"]=json!(o.backup);
        }
        v
    }).collect();
    let mut v = json!({"leaderId":p.leader,"side":if p.defending{"defender"}else{"attacker"},"sequence":p.sequence,"active":active});
    if !p.pending_releases.is_empty() {
        v["pendingReleases"] = json!(keys(&p.pending_releases));
    }
    v
}

fn state(db: &Connection, w: SiegeWindow, now: i64) -> io::Result<Value> {
    if !(w.starts_at..w.ends_at).contains(&now) {
        return Err(stale());
    }
    let raw: String = db
        .prepare_cached("SELECT state FROM castle_sieges WHERE castleId=?")
        .map_err(sql_err)?
        .query_row([w.castle], |r| r.get(0))
        .map_err(sql_err)?;
    let v: Value =
        serde_json::from_str(&raw).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let window = &v["siegeWindow"];
    if window["startsAt"].as_i64() != Some(w.starts_at)
        || window["endsAt"].as_i64() != Some(w.ends_at)
        || v["ownerClanId"].as_i64().unwrap_or(0) != w.owner
        || !matches!(
            v.get("playerPlans"),
            None | Some(Value::Null | Value::Object(_))
        )
    {
        return Err(stale());
    }
    Ok(v)
}

// Reading a page should not wait for the population writer. All changes
// still re-check authority, window and old plan in the write transaction.
pub(crate) struct OrderReader<'a>(&'a Connection);

impl InventoryReader {
    pub(crate) fn siege_reader(&self) -> OrderReader<'_> {
        OrderReader(&self.conn)
    }
}

impl OrderReader<'_> {
    pub(crate) fn siege_commander(&self, clan: i64, leader: i64) -> io::Result<bool> {
        authority(self.0, clan, leader)
    }
    pub(crate) fn siege_orders(
        &self,
        w: SiegeWindow,
        clan: i64,
        leader: i64,
        defending: bool,
        now: i64,
    ) -> io::Result<Saved> {
        let v = state(self.0, w, now)?;
        let plan = decode(&v["playerPlans"][clan.to_string()], leader, defending)?;
        Ok(Saved {
            window: w,
            original: plan.clone(),
            plan,
        })
    }
}

impl WorldStore {
    pub(crate) fn siege_reader(&self) -> OrderReader<'_> {
        OrderReader(&self.conn)
    }

    pub(crate) fn save_siege_orders(
        &mut self,
        clan: i64,
        leader: i64,
        changes: &[Saved],
        now: i64,
    ) -> io::Result<()> {
        if changes.iter().all(|u| !u.changed()) {
            return Ok(());
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        if !authority(&tx, clan, leader)? {
            return Err(stale());
        }
        let key = clan.to_string();
        for u in changes.iter().filter(|u| u.changed()) {
            let mut v = state(&tx, u.window, now)?;
            if u.plan.leader != leader
                || u.plan.defending != u.original.defending
                || decode(&v["playerPlans"][&key], leader, u.plan.defending)? != u.original
            {
                return Err(stale());
            }
            v["playerPlans"][&key] = encode(&u.plan);
            castle::save(&tx, u.window.castle, &v)?;
        }
        tx.commit().map_err(sql_err)
    }
}

/// Once ownership flips, do not let an old attacking plan resume if the
/// castle is lost again later in the same two-hour window. Other attackers
/// keep their orders.
pub(crate) fn on_capture(
    state: &mut serde_json::Map<String, Value>,
    owner: i64,
    former: &[i64],
    original: Option<i64>,
) {
    use l2_siege_core::rules::{SiegeSide, side};
    let Some(mut plans) = state.remove("playerPlans") else {
        return;
    };
    if let Some(rows) = plans.as_object_mut() {
        let regs = state.get("registrations").and_then(Value::as_array);
        rows.retain(|key, p| {
            let Ok(clan) = key.parse::<i32>() else {
                return false;
            };
            let registration = regs
                .and_then(|regs| {
                    regs.iter()
                        .find(|r| r["clanId"].as_i64() == Some(i64::from(clan)))
                })
                .and_then(|r| r["side"].as_str());
            let next = side(
                owner as i32,
                clan,
                registration,
                true,
                original.unwrap_or(0) as i32,
                former.contains(&i64::from(clan)),
            );
            let before = if p["side"] == "defender" {
                SiegeSide::Defender
            } else {
                SiegeSide::Attacker
            };
            next == Some(before)
        });
    }
    state.insert("playerPlans".into(), plans);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_retires_only_plans_that_no_longer_match_the_new_side() {
        let mut state = json!({"registrations":[{"clanId":10,"side":"attacker"},{"clanId":11,"side":"attacker"},{"clanId":12,"side":"defender"}],
          "playerPlans":{"10":{},"11":{"side":"attacker"},"12":{"side":"defender"},"13":{"side":"defender"}}});
        on_capture(state.as_object_mut().unwrap(), 10, &[13], Some(13));
        assert_eq!(state["playerPlans"], json!({"11":{"side":"attacker"}}));
    }
    #[test]
    fn legacy_attack_side_and_pending_release_load_without_authorizing_duplicates() {
        let mut v = json!({"leaderId":12,"sequence":1,"active":[{"id":2,"kind":"golem","groups":["p1","main"],"target":"door-19210001","engineer":3,"backup":4}],"pendingReleases":["p2"]});
        let plan = decode(&v, 12, false).unwrap();
        assert_eq!(plan.pending_releases, [Scope(2)]);
        assert_eq!(plan.sequence, 2);
        assert_eq!(plan.assigned(Scope::MAIN).unwrap().engineer, Some(3));
        assert_eq!(decode(&encode(&plan), 12, false).unwrap(), plan);
        assert!(decode(&v, 13, false).unwrap().active.is_empty());
        assert!(decode(&v, 12, true).unwrap().active.is_empty());
        v["pendingReleases"] = json!(["p1"]);
        assert!(decode(&v, 12, false).is_err());
    }
}
