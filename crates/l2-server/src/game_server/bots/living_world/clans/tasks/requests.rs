//! Observer payload validation. Progress revisions may race an open editor.
//! Retain deliveries and spending on edit and compare ALL editable settings.
use super::*;
use crate::observer::orders::Request;
use l2_clan_core::player_orders::{MAX_PRICE, Settings, Strategy};

fn error(code: &str) -> Value {
    json!({"ok":false,"code":code})
}
fn input(
    q: &Value,
    old: Option<&Order>,
    w: &LoadedWorldData,
    roster: &[i64],
    preview: bool,
) -> Result<Settings, &'static str> {
    let prev = old.map(|o| &o.settings);
    let id = match q.get("itemId") {
        None => prev.map(|p| p.item_id),
        Some(n) => n.as_u64().and_then(|v| u32::try_from(v).ok()),
    }
    .ok_or("invalid_clan_order_item")?;
    if prev.is_some_and(|p| p.item_id != id) {
        return Err("invalid_clan_order_edit");
    }
    let item = w.item_wire.get(&id).ok_or("invalid_clan_order_item")?;
    let default_price = ((item.price.floor() as i64).max(1).saturating_mul(2)).min(MAX_PRICE);
    let amount = match q.get("amount") {
        Some(n) => n.as_i64(),
        None => prev.map(|p| p.amount),
    }
    .ok_or("invalid_clan_order_amount")?;
    let strategy = if preview {
        Strategy::Craft
    } else {
        match q.get("strategy") {
            None => prev.map_or(Strategy::Auto, |p| p.strategy),
            Some(s) => Strategy::parse(s.as_str().unwrap_or(""))?,
        }
    };
    let price = match q.get("maxUnitPrice") {
        None => prev.map_or(default_price, |p| p.max_unit_price),
        Some(Value::Null) => default_price,
        Some(n) => n.as_i64().ok_or("invalid_clan_order_price")?,
    };
    let budget = match q.get("budget") {
        Some(n) => n.as_i64().ok_or("invalid_clan_order_price")?,
        None => prev.map_or(0, |p| p.budget),
    };
    let member_ids = match q.get("memberIds") {
        Some(v) => serde_json::from_value::<Vec<i64>>(v.clone())
            .map_err(|_| "invalid_clan_order_members")?,
        None => prev
            .map(|p| {
                if p.member_ids.is_empty() {
                    roster.to_vec()
                } else {
                    p.member_ids.clone()
                }
            })
            .unwrap_or_default(),
    };
    if prev.is_some() && member_ids.is_empty() {
        return Err("invalid_clan_order_members");
    }
    let mut settings = Settings {
        item_id: id,
        amount,
        strategy,
        max_unit_price: price,
        budget,
        member_ids,
    };
    settings.validate(
        roster,
        old.map_or(0, |o| o.spent),
        preview || strategy != Strategy::Craft || craft::recipes(w, id).next().is_some(),
    )?;
    Ok(settings)
}

fn same_settings(o: &Order, q: &Value) -> bool {
    let Some(snapshot) = q.get("expectedSettings") else {
        return false;
    };
    let Ok(mut settings) = serde_json::from_value::<Settings>(snapshot.clone()) else {
        return false;
    };
    settings.member_ids.sort_unstable();
    settings.member_ids.dedup();
    settings == o.settings
        && (snapshot["paused"] == true || snapshot["status"] == "paused") == o.paused()
}
fn revision(o: &Order, change: Change, body: &Value) -> bool {
    let Some(rev) = body.get("revision") else {
        return change != Change::Edit;
    };
    let Some(n) = rev.as_i64() else {
        return false;
    };
    n == o.revision || (change == Change::Edit && n > 0 && n < o.revision && same_settings(o, body))
}

impl LivingWorld {
    pub(super) fn handle_order(
        &mut self,
        w: &LoadedWorldData,
        db: &mut WorldStore,
        cmd: Request,
        now: i64,
    ) -> io::Result<Value> {
        let Request {
            clan,
            id,
            change,
            body,
        } = cmd;
        let Some(owner) = db.order_owner(clan)? else {
            return Ok(error("target_not_player_managed"));
        };
        let roster = db.task_members(clan)?;
        let previous = db.current_order(clan)?;
        let Some(change) = change else {
            let s = match input(&body, None, w, &roster, true) {
                Ok(s) => s,
                Err(code) => return Ok(error(code)),
            };
            let plan = self.craft_plan(w, db, clan, &s, s.amount, &roster, now)?;
            return Ok(json!({"ok":true,"plan":plan}));
        };
        let mut o = if change == Change::Create {
            let settings = match input(&body, None, w, &roster, false) {
                Ok(s) => s,
                Err(code) => return Ok(error(code)),
            };
            Order {
                id: 0,
                clan_id: clan,
                revision: 0,
                kind: "gather_item",
                status: "active".into(),
                item_name: w.item_wire[&settings.item_id].name.clone(),
                settings,
                spent: 0,
                plan: Value::Null,
                reason_code: String::new(),
                created_at: now,
                updated_at: now,
                resolved_at: None,
            }
        } else {
            let Some(current) = previous.as_ref().filter(|o| id == Some(o.id)) else {
                return Ok(error("clan_order_not_active"));
            };
            if !revision(current, change, &body) {
                return Ok(
                    json!({"ok":false,"code":"clan_order_revision_conflict","revision":current.revision}),
                );
            }
            if change == Change::Pause && current.paused() {
                return Ok(json!({"ok":true,"idempotent":true,"order":current}));
            }
            let mut updated = current.clone();
            if change == Change::Edit {
                updated.settings = match input(&body, Some(current), w, &roster, false) {
                    Ok(s) => s,
                    Err(code) => return Ok(error(code)),
                };
            }
            updated
        };
        let mut goal = if change == Change::Cancel {
            o.status = "cancelled".into();
            o.reason_code = change.reason().into();
            Value::Null
        } else {
            self.evaluate_order(w, db, &mut o, &roster, change, now)?
        };
        db.save_order(owner, previous.as_ref(), &mut o, &mut goal, change, now)?;
        if let Some(prior) = previous.as_ref() {
            self.recall_order(prior, &roster, now);
        }
        self.finance.tasks.wake(clan);
        self.work.clan_order_commands += 1;
        Ok(json!({"ok":true,"order":o,"goal":goal}))
    }
}
