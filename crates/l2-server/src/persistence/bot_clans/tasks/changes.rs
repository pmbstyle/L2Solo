//! Order, order-owned work, public demand and the visible goal move in one
//! transaction. Never cancel a warehouse deposit, siege or unrelated action.
use super::*;

impl WorldStore {
    pub(crate) fn task_members(&self, clan: i64) -> io::Result<Vec<i64>> {
        members(&self.conn, clan)
    }

    pub(crate) fn save_order(
        &mut self,
        owner: Owner,
        previous: Option<&Order>,
        order: &mut Order,
        goal: &mut Value,
        change: Change,
        now: i64,
    ) -> io::Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let clan = owner.clan;
        if order.clan_id != clan
            || managed(&tx, clan)?
                .is_none_or(|o| o.leader != owner.leader || o.level != owner.level)
        {
            return Err(stale());
        }
        let open = current(&tx, clan)?;
        let version = |o: &Order| (o.id, o.revision, o.spent);
        if open.as_ref().map(version) != previous.map(version) {
            return Err(stale());
        }
        let roster = members(&tx, clan)?;
        let q = &order.settings;
        if matches!(change, Change::Create | Change::Edit)
            && q.member_ids.iter().any(|id| !roster.contains(id))
        {
            return Err(stale());
        }
        let assignments = json!(q.member_ids).to_string();
        let new = change == Change::Create;
        let reason = if new && open.is_some() {
            "player_order_replaced"
        } else {
            change.reason()
        };
        order.updated_at = now;
        order.resolved_at = (!order.active()).then_some(now);
        if new {
            tx.prepare_cached("UPDATE clan_orders SET status='cancelled',reasonCode='player_order_replaced',updatedAt=?1,resolvedAt=?1
                WHERE clanId=?2 AND status IN ('active','paused','blocked')").map_err(sql_err)?.execute(params![now,clan]).map_err(sql_err)?;
            order.revision = tx
                .prepare_cached(
                    "SELECT COALESCE(MAX(revision),0)+1 FROM clan_orders WHERE clanId=?",
                )
                .map_err(sql_err)?
                .query_row([clan], |r| r.get(0))
                .map_err(sql_err)?;
            tx.prepare_cached("INSERT INTO clan_orders(clanId,revision,kind,status,itemId,itemName,amount,strategy,maxUnitPrice,budget,
                memberIdsJson,planJson,reasonCode,createdAt,updatedAt,resolvedAt)
                VALUES(?,?,'gather_item',?,?,?,?,?,?,?,?,?,?,?,?,?)").map_err(sql_err)?
                .execute(params![clan,order.revision,order.status,q.item_id,order.item_name,q.amount,q.strategy.as_str(),
                    q.max_unit_price,q.budget,assignments,order.plan.to_string(),order.reason_code,now,now,order.resolved_at]).map_err(sql_err)?;
            order.id = tx.last_insert_rowid();
        } else {
            let existing = open.as_ref().ok_or_else(stale)?;
            if version(existing) != version(order) || q.item_id != existing.settings.item_id {
                return Err(stale());
            }
            order.revision = existing.revision.checked_add(1).ok_or_else(stale)?;
            let updated=tx.prepare_cached("UPDATE clan_orders SET revision=?, status=?,amount=?,strategy=?,maxUnitPrice=?,budget=?,
                memberIdsJson=?,planJson=?,reasonCode=?,updatedAt=?,resolvedAt=? WHERE id=? AND clanId=? AND revision=?").map_err(sql_err)?
                .execute(params![order.revision,order.status,q.amount,q.strategy.as_str(),q.max_unit_price,q.budget,
                    assignments,order.plan.to_string(),order.reason_code,now,order.resolved_at,order.id,clan,existing.revision]).map_err(sql_err)?;
            if updated != 1 {
                return Err(stale());
            }
        }
        operation::transition(&tx, previous, order, goal, change, now)?;
        if !goal.is_null() {
            goal["orderId"] = order.id.into();
            goal["orderRevision"] = order.revision.into();
            if q.strategy == Strategy::Craft {
                goal["goalKey"] = format!("player-order:{}:craft", order.id).into();
            }
        }
        tx.prepare_cached(
            "INSERT INTO clan_simulation_clans(clanId,mode,createdAt,updatedAt)
            VALUES(?1,'player_managed',?2,?2) ON CONFLICT(clanId) DO NOTHING",
        )
        .map_err(sql_err)?
        .execute(params![clan, now])
        .map_err(sql_err)?;
        tx.prepare_cached("UPDATE clan_simulation_clans SET stateJson=json_set(stateJson,
            '$.mode','player_managed','$.leaderId',?2,'$.memberIds',json(?3),'$.goal',json(?4),'$.updatedAt',?5),
            updatedAt=?5 WHERE clanId=?1 AND mode='player_managed'").map_err(sql_err)?
            .execute(params![clan,owner.leader,json!(roster).to_string(),goal.to_string(),now]).map_err(sql_err)?;
        actions(&tx, order, change, reason)?;
        demand(&tx, order)?;
        let event = if order.status == "completed" {
            "player_order_completed"
        } else {
            change.reason()
        };
        tx.prepare_cached("INSERT INTO clan_goal_events(clanId,eventType,goalType,plan,reasonCode,payloadJson,occurredAt)
            VALUES(?,?,'item',?,?,?,?)").map_err(sql_err)?.execute(params![clan,event,order.plan["kind"].as_str().unwrap_or(""),
                order.reason_code,goal.to_string(),now]).map_err(sql_err)?;
        tx.commit().map_err(sql_err)
    }
}

fn members(c: &Connection, clan: i64) -> io::Result<Vec<i64>> {
    c.prepare_cached(
        "SELECT m.id FROM characters m JOIN bot_life_state b ON b.characterId=m.id
        WHERE m.clanId=? ORDER BY m.id",
    )
    .map_err(sql_err)?
    .query_map([clan], |r| r.get(0))
    .map_err(sql_err)?
    .collect::<Result<Vec<_>, _>>()
    .map_err(sql_err)
}

fn actions(tx: &Transaction<'_>, o: &Order, change: Change, reason: &str) -> io::Result<()> {
    let clan = o.clan_id;
    let now = o.updated_at;
    tx.prepare_cached("UPDATE clan_actions SET status=?1, reasonCode=?2,updatedAt=?3,resolvedAt=?3,leaseUntil=NULL
        WHERE clanId=?4 AND actionKey GLOB ?5 AND status IN ('pending','running')").map_err(sql_err)?
        .execute(params![if o.status=="completed"&&change!=Change::Create{"succeeded"}else{"cancelled"},
            reason,now,clan,format!("clan:{clan}:order:*")]).map_err(sql_err)?;
    let automatic = !o.active();
    let (action, why) = if automatic {
        (
            "goal_plan",
            if o.status == "completed" {
                "player_order_completed"
            } else {
                "player_order_cancelled"
            },
        )
    } else if o.paused() || (o.status == "blocked" && o.settings.strategy != Strategy::Craft) {
        return Ok(());
    } else {
        let act = match o.plan["kind"].as_str() {
            Some("farm") => "party",
            Some("market") => "market",
            _ => "goal_plan",
        };
        (act, change.reason())
    };
    let suffix = if automatic { "automatic" } else { action };
    let key = format!("clan:{clan}:order:{}:r{}:{suffix}", o.id, o.revision);
    let payload = json!({"orderId":o.id,"orderRevision":o.revision,"reason":why,"control":if automatic{"automatic"}else{"player"}});
    tx.prepare_cached("INSERT INTO clan_actions(clanId,actionKey,actionType,priority,availableAt,payloadJson,reasonCode,createdAt,updatedAt)
        VALUES(?1,?2,?3,80,?4,?5,?6,?4,?4)").map_err(sql_err)?
        .execute(params![clan,key,action,now,payload.to_string(),why]).map_err(sql_err)?;
    Ok(())
}

fn demand(tx: &Transaction<'_>, o: &Order) -> io::Result<()> {
    let clan = o.clan_id;
    let q = &o.settings;
    let now = o.updated_at;
    let key = format!("player-order:{}:{}", o.id, q.item_id);
    let remaining = o.remaining();
    tx.prepare_cached("UPDATE clan_market_demands SET status=CASE WHEN goalKey=?1 AND ?2 THEN 'fulfilled' ELSE 'cancelled' END,updatedAt=?3
        WHERE clanId=?4 AND goalKey GLOB 'player-order:*' AND status='open'").map_err(sql_err)?
        .execute(params![key,o.status=="completed" || (o.active()&&remaining==0),now,clan]).map_err(sql_err)?;
    if !q.strategy.advertises() || !o.active() || o.paused() || remaining <= 0 {
        return Ok(());
    }
    tx.prepare_cached("INSERT INTO clan_market_demands(clanId,itemId,amount,maxPrice,goalKey,status,createdAt,updatedAt)
        VALUES(?1,?2,?3,?4,?5,'open',?6,?6) ON CONFLICT(clanId,itemId,goalKey)
        DO UPDATE SET amount=excluded.amount,maxPrice=excluded.maxPrice,status='open',updatedAt=excluded.updatedAt").map_err(sql_err)?
        .execute(params![clan,q.item_id,remaining,q.max_unit_price,key,now]).map_err(sql_err)?;
    Ok(())
}
