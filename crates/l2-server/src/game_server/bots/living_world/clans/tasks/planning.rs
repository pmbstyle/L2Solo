use super::*;
use crate::persistence::bot_clans::tasks::Holdings;
use l2_clan_core::player_orders::Progress;

impl LivingWorld {
    // Assignment chooses who works. A piece can benefit any member in the
    // clan, including an unassigned healer. Compare real equipment first,
    // then wait for the winner to leave combat, party or trade.
    pub(in crate::game_server::bots::living_world::clans) fn order_wearer(
        &self,
        w: &LoadedWorldData,
        roster: &[i64],
        clan: i64,
        id: u32,
        enchant: i16,
    ) -> Option<(usize, i32, bool)> {
        roster
            .iter()
            .filter_map(|m| {
                let &i = self.by_id.get(m)?;
                let b = &self.bots[i];
                if b.clan_id != clan || !adventurer(b) {
                    return None;
                }
                let (slot, gain) = b.clan_fit(w, id, enchant)?;
                let ready =
                    b.phase == "cold" && b.party_id.is_none() && self.free_for_gear(b, clan);
                Some((i, slot, ready, gain))
            })
            .max_by(|a, b| {
                a.3.total_cmp(&b.3)
                    .then_with(|| self.bots[b.0].id.cmp(&self.bots[a.0].id))
            })
            .map(|(i, slot, ready, _)| (i, slot, ready))
    }

    fn delivery(
        &self,
        w: &LoadedWorldData,
        o: &Order,
        stock: &Holdings,
        roster: &[i64],
        gear: bool,
    ) -> (Progress, Value) {
        let progress = o
            .settings
            .progress(stock.amount, gear.then_some(stock.delivered));
        let next = if gear && !progress.completed() {
            self.order_wearer(
                w,
                roster,
                o.clan_id,
                o.settings.item_id,
                stock.lot.map_or(0, |l| l.enchant),
            )
        } else {
            None
        };
        let recipient = next.map(|(i, _, _)| {
            let b = &self.bots[i];
            json!({"memberId":b.id,"memberName":b.name,"role":b.role,"level":b.level})
        });
        let status = if progress.completed() {
            "delivered"
        } else if gear && next.is_none() {
            "blocked"
        } else if gear && stock.amount > 0 {
            if stock.free == 0 {
                "reserved"
            } else if next.is_some_and(|(_, _, ready)| ready) {
                "ready"
            } else {
                "waiting_member"
            }
        } else {
            "collecting"
        };
        (
            progress,
            json!({"kind":if gear{"best_upgrade"}else{"clan_warehouse"},"status":status,
            "warehouseAmount":stock.amount,"deliveredAmount":progress.credited,
            "recipients":stock.recipients,"nextRecipient":recipient}),
        )
    }

    pub(super) fn evaluate_order(
        &self,
        w: &LoadedWorldData,
        db: &WorldStore,
        o: &mut Order,
        roster: &[i64],
        change: Change,
        now: i64,
    ) -> io::Result<Value> {
        let q = &o.settings;
        let clan = o.clan_id;
        let id = q.item_id;
        let gear = economy::transferable(w, id);
        let stock = db.order_holdings(o, gear)?;
        let (progress, delivery) = self.delivery(w, o, &stock, roster, gear);
        let members: Vec<_> = roster
            .iter()
            .copied()
            .filter(|id| q.assigned(*id))
            .collect();
        let prefer_farm =
            change == Change::Replan && q.strategy == Strategy::Auto && o.plan["kind"] == "market";
        let has_buyer = progress.missing > 0
            && !prefer_farm
            && self.order_buyer(o, &members, progress.missing).is_some();
        let spot = if progress.missing > 0
            && !has_buyer
            && matches!(q.strategy, Strategy::Auto | Strategy::Farm)
        {
            self.source_for_order(w, id, &members, true)
        } else {
            None
        };
        let recipient = &delivery["nextRecipient"];
        let route = progress.choose(
            q.strategy,
            !gear || !recipient.is_null(),
            has_buyer,
            spot.is_some(),
        );
        let mut plan = json!({"kind":route.kind(),"reasonCode":route.reason(),"selectedAt":now});
        match route {
            Route::Farm => farm::target(&mut plan, spot.expect("farm plan has a hunting spot")),
            Route::Market(_) => {
                plan["maxUnitPrice"] = q.max_unit_price.into();
                plan["budget"] = q.budget.into();
            }
            Route::Craft => {
                plan = self.craft_plan(w, db, clan, q, progress.missing, &members, now)?
            }
            _ => {}
        }
        let mut target = json!({"itemId":id,"itemName":o.item_name});
        if !recipient.is_null() {
            target["memberId"] = recipient["memberId"].clone();
            target["memberName"] = recipient["memberName"].clone();
            target["memberLevel"] = recipient["level"].clone();
        }
        if !plan["sourceId"].is_null() {
            target["npcId"] = plan["sourceId"].clone();
            target["npcName"] = plan["sourceName"].clone();
            target["sourceLevel"] = plan["sourceLevel"].clone();
        }
        plan["delivery"] = delivery;
        let paused = change == Change::Pause || (change == Change::Edit && o.paused());
        let status = if change == Change::Pause {
            "paused"
        } else if progress.completed() {
            "completed"
        } else if paused {
            "paused"
        } else if plan["kind"] == "prepare" && plan["reasonCode"] != "warehouse_delivery_pending" {
            "blocked"
        } else {
            "active"
        };
        // Stable reviews must not generate a new revision at each simulation poll.
        if change == Change::Refresh && !o.plan["selectedAt"].is_null() {
            plan["selectedAt"] = o.plan["selectedAt"].clone();
            if plan != o.plan {
                plan["selectedAt"] = now.into();
            }
        }
        o.status = status.into();
        o.plan = plan;
        o.reason_code = o.plan["reasonCode"].as_str().unwrap_or("").into();
        Ok(
            json!({"type":"item","controlledBy":"player","target":target,"required":q.amount,
            "progress":progress.credited,"plan":o.plan,"policy":{"strategy":q.strategy,
                "maxUnitPrice":q.max_unit_price,"budget":q.budget,"spent":o.spent},
            "assignedMemberIds":members,"partyId":null,"catastrophicFailures":0,
            "status":if status=="active"{"executing"}else{status},
            "reasonCodes":[o.reason_code],"createdAt":o.created_at,"updatedAt":now}),
        )
    }
}
