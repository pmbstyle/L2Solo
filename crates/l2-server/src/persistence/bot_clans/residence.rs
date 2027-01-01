//! Automated residence expenses. Reservations in the warehouse and quoted
//! progression purchases both take priority over optional hall expenditure.
use super::*;
use crate::data_loader::ClanHallDef;
use l2_clan_core::{
    clan_hall::{ClanHallBidInput, clan_hall_auction_end, clan_hall_bid_allowed},
    residence::{Functions, Valuation},
};
const DAY: i64 = 86_400;
const WEEK: i64 = DAY * 7;

impl ClanHallRow {
    pub(crate) fn functions(&self) -> Functions {
        Functions {
            support: self.support_level,
            hp: self.hp_level,
            mp: self.mp_level,
            exp: self.exp_level,
            teleport: self.teleport_level,
            item: self.item_level,
        }
    }
    pub(crate) fn install(&mut self, f: Functions) {
        self.support_level = f.support;
        self.hp_level = f.hp;
        self.mp_level = f.mp;
        self.exp_level = f.exp;
        self.teleport_level = f.teleport;
        self.item_level = f.item;
    }
}

pub(super) fn spendable(tx: &Transaction<'_>, o: Owner) -> io::Result<i64> {
    if o.level < 2 {
        return Ok(0);
    }
    let protected: i64 = tx
        .prepare_cached(
            "SELECT CASE WHEN json_extract(stateJson,'$.goal.type') IN ('level','item')
        AND COALESCE(json_extract(stateJson,'$.goal.status'),'')<>'completed'
        THEN CAST(MAX(0,COALESCE(json_extract(stateJson,'$.goal.budget'),0),
         COALESCE(json_extract(stateJson,'$.goal.target.maxPrice'),0),
         COALESCE(json_extract(stateJson,'$.goal.plan.maxPrice'),0),
         COALESCE(json_extract(stateJson,'$.goal.plan.market.price'),0)) AS INTEGER) ELSE 0 END
        FROM clan_simulation_clans WHERE clanId=?",
        )
        .map_err(sql_err)?
        .query_row([o.clan], |r| r.get(0))
        .map_err(sql_err)?;
    Ok(available(tx, o.clan, 57)?
        .saturating_sub(protected.max(0))
        .max(0))
}

fn charge(
    tx: &Transaction<'_>,
    o: Owner,
    row: &ClanHallRow,
    amount: i64,
    kind: &str,
    now: i64,
) -> io::Result<()> {
    if amount == 0 {
        return Ok(());
    }
    take(tx, o.clan, 57, amount, now)?;
    let key = format!("hall:{}:{}:{now}", row.hall_id, row.round);
    ledger(tx, o.clan, o.leader, 57, amount, kind, &key, now)
}

fn save_goal(tx: &Transaction<'_>, o: Owner, goal: serde_json::Value, now: i64) -> io::Result<()> {
    tx.prepare_cached("UPDATE clan_simulation_clans SET stateJson=json_set(stateJson,'$.nativeHallGoal',json(?1)),
        updatedAt=?2 WHERE clanId=?3 AND json_extract(stateJson,'$.nativeHallGoal') IS NOT json(?1)")
        .map_err(sql_err)?.execute(params![goal.to_string(),now,o.clan]).map_err(sql_err)?;
    Ok(())
}

impl WorldStore {
    pub(crate) fn clan_allows_simulation(&self, clan: i64) -> bool {
        self.conn
            .prepare_cached(
                "SELECT NOT EXISTS(SELECT 1 FROM clan_simulation_clans
            WHERE clanId=? AND mode<>'autonomous')",
            )
            .and_then(|mut s| s.query_row([clan], |r| r.get(0)))
            .unwrap_or(false)
    }

    pub(crate) fn plan_bot_hall_bid(
        &mut self,
        o: Owner,
        row: &ClanHallRow,
        price: Valuation,
        now: i64,
    ) -> io::Result<i64> {
        let tx = self.conn.unchecked_transaction().map_err(sql_err)?;
        o.authorize(&tx, now)?;
        if self.clan_hall_by_id(row.hall_id).as_ref() != Some(row)
            || row.owner_clan_id != 0
            || row.state != 1
            || row.auction_end_at <= now / 1000
            || price.minimum < row.minimum_bid
            || price.reserve < 0
            || tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM clan_hall_bids WHERE clanId=?1)
            OR EXISTS(SELECT 1 FROM clan_halls WHERE ownerClanId=?1)",
                    [o.clan],
                    |r| r.get::<_, bool>(0),
                )
                .map_err(sql_err)?
        {
            return Err(stale());
        }
        let free = spendable(&tx, o)?;
        let (amount, target) = price.offer(free);
        if !clan_hall_bid_allowed(&ClanHallBidInput {
            level: i64::from(o.level),
            has_clan: true,
            is_leader: true,
            dissolving: false,
            already_owns: false,
            auction_open: true,
            amount,
            minimum: row.minimum_bid,
            previous: 0,
        }) {
            return Err(stale());
        }
        let funded = free.saturating_sub(amount) >= price.reserve;
        if funded {
            charge(&tx, o, row, amount, "hall_bid", now)?;
            tx.execute("INSERT INTO clan_hall_bids(hallId,clanId,amount,placedAt,paidFromWarehouse) VALUES(?,?,?,?,1)",
                params![row.hall_id,o.clan,amount,now/1000]).map_err(sql_err)?;
        }
        save_goal(
            &tx,
            o,
            serde_json::json!({"hall":row.hall_id,"round":row.round,"bid":amount,
            "target":if funded{0}else{target},"status":if funded{"bidding"}else{"saving"}}),
            now,
        )?;
        tx.commit().map_err(sql_err)?;
        Ok(if funded { amount } else { 0 })
    }

    pub(crate) fn upgrade_bot_hall(
        &mut self,
        o: Owner,
        row: &ClanHallRow,
        def: &ClanHallDef,
        wanted: Functions,
        now: i64,
    ) -> io::Result<Option<ClanHallRow>> {
        let tx = self.conn.unchecked_transaction().map_err(sql_err)?;
        o.authorize(&tx, now)?;
        if self.clan_hall_by_id(row.hall_id).as_ref() != Some(row)
            || row.owner_clan_id != o.clan
            || row.hall_id != def.id
            || row.state != 0
            || row.rent_due_at <= now / 1000
            || row.service_due_at <= now / 1000
        {
            return Err(stale());
        }
        let installed = row.functions();
        let next = installed.next(wanted);
        let upgrades = next.unwrap_or(installed);
        let activation = (upgrades.daily() - installed.daily()).max(0);
        let reserve = upgrades.reserve(def.weekly_rent);
        let can_pay = next.is_some() && spendable(&tx, o)?.saturating_sub(activation) >= reserve;
        let update = if can_pay {
            charge(&tx, o, row, activation, "hall_upgrade", now)?;
            let mut owned = row.clone();
            owned.install(upgrades);
            tx_upsert_clan_hall(&tx, &owned)?;
            Some(owned)
        } else {
            None
        };
        save_goal(
            &tx,
            o,
            serde_json::json!({"hall":row.hall_id,"round":row.round,
            "target":if can_pay{reserve}else{reserve.saturating_add(activation)},
            "status":if can_pay||next.is_none(){"maintaining"}else{"saving_upgrade"}}),
            now,
        )?;
        tx.commit().map_err(sql_err)?;
        Ok(update)
    }

    // Billing still follows the recorded owner when NPC planning is paused.
    // A missing or human account returns None for the normal player path.
    pub(crate) fn bill_bot_hall(
        &mut self,
        row: &ClanHallRow,
        def: &ClanHallDef,
        now: i64,
    ) -> io::Result<Option<ClanHallRow>> {
        let sec = now / 1000;
        let Some(o) = self
            .conn
            .prepare_cached(
                "SELECT c.leaderId,c.level FROM clans c
            JOIN clan_simulation_clans s ON s.clanId=c.id AND s.mode='autonomous'
            JOIN bot_life_state b ON b.characterId=c.leaderId
            WHERE c.id=?",
            )
            .map_err(sql_err)?
            .query_row([row.owner_clan_id], |r| {
                Ok(Owner {
                    clan: row.owner_clan_id,
                    leader: r.get(0)?,
                    level: r.get(1)?,
                })
            })
            .optional()
            .map_err(sql_err)?
        else {
            return Ok(None);
        };
        let tx = self.conn.unchecked_transaction().map_err(sql_err)?;
        o.authorize(&tx, now)?;
        if self.clan_hall_by_id(row.hall_id).as_ref() != Some(row)
            || row.hall_id != def.id
            || row.state != 0
        {
            return Err(stale());
        }
        let mut h = row.clone();
        let mut money = spendable(&tx, o)?;
        let weekly = def.weekly_rent.max(0);
        if h.rent_due_at > 0 && h.rent_due_at <= sec {
            let periods = 1 + (sec - h.rent_due_at) / WEEK;
            let rent = weekly.saturating_mul(periods);
            if money >= rent {
                charge(&tx, o, &h, rent, "hall_rent", now)?;
                money -= rent;
                h.rent_due_at = h.rent_due_at.saturating_add(periods * WEEK);
                h.next_rent_retry_at = 0;
                h.cost_fail = 0;
            } else if periods > 1 {
                h = ClanHallRow {
                    hall_id: h.hall_id,
                    state: 1,
                    minimum_bid: def.minimum_bid,
                    auction_end_at: clan_hall_auction_end(sec, 7),
                    round: h.round.saturating_add(1),
                    ..Default::default()
                };
            } else {
                h.next_rent_retry_at = sec
                    .saturating_add(DAY)
                    .min(h.rent_due_at.saturating_add(WEEK));
                h.cost_fail = 1;
            }
        }
        if h.owner_clan_id > 0 && h.service_due_at > 0 && h.service_due_at <= sec {
            let periods = 1 + (sec - h.service_due_at) / DAY;
            let fee = h.functions().daily().saturating_mul(periods);
            if fee > 0 && money.saturating_sub(fee) < weekly.saturating_mul(2) {
                h.install(Functions::default());
            } else {
                charge(&tx, o, &h, fee, "hall_services", now)?;
            }
            h.service_due_at = h.service_due_at.saturating_add(periods * DAY);
        }
        tx_upsert_clan_hall(&tx, &h)?;
        tx.commit().map_err(sql_err)?;
        Ok(Some(h))
    }
}
