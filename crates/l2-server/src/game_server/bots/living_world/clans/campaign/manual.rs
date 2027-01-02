//! A player's farm order owns a real hunting party. Reuse the ordinary
//! campaign routes and hunting jobs. Keep the initial free stock, so
//! cancelling or restarting never turns an old personal item into a drop.
use super::*;
use crate::game_server::bots::chatter::adventurer;
use crate::persistence::bot_clans::tasks::{
    Order as Job,
    operation::{Delivery, Departure, Outcome},
};
mod select;

#[derive(Clone, Copy)]
pub(super) struct Rules {
    pub min: usize,
    pub max: usize,
    pub duration: i64,
    pub gap: i32,
}
impl Default for Rules {
    fn default() -> Self {
        Self {
            min: 3,
            max: 9,
            duration: 900_000,
            gap: 5,
        }
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world::clans) fn configure_fields(
        &mut self,
        c: &SimulationConfig,
    ) {
        let s = &c.clan_simulation;
        let max = if c.bot_population.background_party_enabled {
            s.operation_max_members.min(c.bot_population.party_max_size)
        } else {
            0
        };
        self.campaign.rules = Rules {
            min: s.operation_min_members.into(),
            max: max.into(),
            duration: c.clan_wars.operation_ms.max(60_000),
            gap: s.operation_max_target_level_gap,
        };
    }
    pub(in crate::game_server::bots::living_world::clans) fn field_limits(
        &self,
        clan: i64,
    ) -> Option<(usize, usize, i32)> {
        let r = self.campaign.rules;
        (r.max >= 2
            && !self.campaign.active.contains_key(&clan)
            && !self.campaign.waiting.contains(&clan))
        .then_some((r.min.max(2), r.max.min(9), r.gap))
    }
    pub(in crate::game_server::bots::living_world::clans) fn field_level_gap(&self) -> i32 {
        self.campaign.rules.gap
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub(super) struct Mission {
    key: String,
    order: i64,
    item: u32,
    start: Vec<Personal>,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
struct Personal {
    member: i64,
    held: i64,
    kills: u64,
}
fn personal(b: &BotState, item: u32) -> i64 {
    let carried = b.profile.as_ref().map_or(0, |p| {
        p.kit
            .items
            .iter()
            .filter(|i| i.self_id == item && i.enchant == 0 && !i.equipped)
            .map(|i| i.amount)
            .fold(0i64, i64::saturating_add)
    });
    carried.saturating_add(b.bag.amount(item)).max(0)
}
impl Mission {
    pub(super) fn valid(&self, op: &Order) -> bool {
        self.order > 0
            && self
                .key
                .starts_with(&format!("player-order:{}:field:", self.order))
            && !matches!(self.item, 0 | 57)
            && op.enemy.is_none()
            && op.members.len() == self.start.len()
            && self
                .start
                .iter()
                .zip(&op.members)
                .all(|(s, id)| s.member == *id && s.held >= 0)
    }
    fn matches(&self, op: &Order, o: &Job) -> bool {
        o.id == self.order
            && o.farm_item() == Some(self.item)
            && o.plan["spoilMemberId"]
                .as_i64()
                .is_none_or(|id| op.members.contains(&id))
            && o.plan["sourceSpotId"] == op.target.key
            && op.members.iter().all(|&m| o.settings.assigned(m))
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world::clans) fn recall_field(
        &mut self,
        clan: i64,
        now: i64,
    ) {
        let Some(mut op) = self.campaign.active.remove(&clan) else {
            return;
        };
        if op.task.is_some() && !op.returning {
            op.returning = true;
            self.store_order(&op);
            self.wake_order(clan);
            self.campaign.check = now;
        }
        self.campaign.active.insert(clan, op);
    }

    pub(in crate::game_server::bots::living_world::clans) fn review_field(
        &mut self,
        w: &LoadedWorldData,
        db: &mut WorldStore,
        owner: Owner,
        o: &Job,
        now: i64,
    ) -> io::Result<()> {
        let clan = o.clan_id;
        let Some(op) = self.campaign.active.get(&clan).filter(|op| !op.returning) else {
            return Ok(());
        };
        let Some(t) = &op.task else { return Ok(()) };
        if !db.field_reserved(clan, &t.key)? {
            self.recall_field(clan, now);
            return Ok(());
        }
        let mut valid = t.matches(op, o) && op.target.get(self).is_some();
        let mut deaths = 0i64;
        let mut wins = 0u64;
        let mut donors = Vec::new();
        for initial in &t.start {
            let Some(&i) = self.by_id.get(&initial.member) else {
                valid = false;
                continue;
            };
            let b = &self.bots[i];
            valid &=
                b.clan_id == clan && b.on_duty(&op.party) && b.party_id.as_ref() == Some(&op.party);
            deaths += i64::from(b.dead || b.hp <= 0.);
            wins = wins.max(b.kills.saturating_sub(initial.kills));
            if b.activity == "hunting"
                && b.phase == "cold"
                && !b.dead
                && b.hp > 0.
                && b.errand.is_none()
                && b.spot_id == op.target.key
                && !self.bot_visibility.is_pve_active(b.id)
                && !self.bot_visibility.is_retaliating(b.id)
                && self.owns_balances(b)
                && !self.is_trading(b.id)
                && personal(b, t.item) > initial.held
            {
                donors.push((i, initial.held));
            }
        }
        let losses = deaths as usize >= op.members.len().div_ceil(3);
        let expire = now >= op.expires;
        if valid && wins > 0 && !donors.is_empty() {
            // A simultaneous player deposit can already cover the order.
            let held = db.order_holdings(o, o.plan["delivery"]["kind"] == "best_upgrade")?;
            if held.amount.saturating_add(held.delivered) < o.settings.amount
                && (t.item == o.settings.item_id
                    || db.order_materials(clan)?.get(&t.item).copied().unwrap_or(0)
                        < o.plan["craft"]["materials"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .find(|m| m["selfId"] == t.item)
                            .and_then(|m| m["required"].as_i64())
                            .unwrap_or(0))
            {
                let rows: Vec<_> = donors
                    .iter()
                    .map(|&(i, _)| bot_life_row(&self.bots[i], now))
                    .collect();
                let bags: Vec<_> = donors
                    .iter()
                    .map(|&(i, _)| {
                        let b = &self.bots[i];
                        b.bag.changes(b.id)
                    })
                    .collect();
                let original: Vec<_> = donors.iter().map(|d| d.1).collect();
                let (items, n) = db.contribute_order_loot(
                    &rows,
                    &bags,
                    Delivery {
                        owner,
                        order: o,
                        key: &t.key,
                        party: &op.party,
                        wins: wins.min(i64::MAX as u64) as i64,
                        original: &original,
                        now,
                    },
                )?;
                self.accept_clan_batch(&rows, items);
                self.reload_committed_kits(w, db);
                self.work.clan_order_gathered += n as u64;
                return Ok(());
            }
        }
        if !valid || losses || expire {
            let outcome = if !valid {
                Outcome::Recall
            } else if losses || wins == 0 {
                Outcome::Failed
            } else {
                Outcome::Done
            };
            db.end_order_field(clan, &t.key, outcome, deaths, now)?;
            self.recall_field(clan, now);
        }
        Ok(())
    }

    pub(in crate::game_server::bots::living_world::clans) fn assign_field(
        &mut self,
        db: &mut WorldStore,
        owner: Owner,
        o: &Job,
        roster: &[i64],
        now: i64,
    ) -> io::Result<()> {
        if let Some(op) = self.campaign.active.get(&owner.clan) {
            if let Some(t) = &op.task
                && !op.returning
                && !t.matches(op, o)
            {
                self.recall_field(owner.clan, now);
            }
            return Ok(());
        }
        let Some(item) = o.farm_item() else {
            return Ok(());
        };
        let Some(spot) = o.plan["sourceSpotId"]
            .as_str()
            .and_then(|key| self.hunt_index.saved(&self.spots, key))
            .cloned()
            .filter(|s| o.plan["sourceId"] == s.npc_id)
        else {
            return Ok(());
        };
        let Some((members, displaced)) = self.field_members(o, roster, now) else {
            return Ok(());
        };
        let first = &self.bots[self.by_id[&members[0]]];
        let Some(origin) = self.hunt_index.saved(&self.spots, &first.spot_id) else {
            return Ok(());
        };
        let seq = self.party_seq.wrapping_add(1);
        let party = format!("native_party_{seq}");
        let key = format!("player-order:{}:field:{seq}:{now}", o.id);
        let start = members
            .iter()
            .map(|&member| {
                let b = &self.bots[self.by_id[&member]];
                Personal {
                    member,
                    held: personal(b, item),
                    kills: b.kills,
                }
            })
            .collect();
        let task = Mission {
            key: key.clone(),
            order: o.id,
            item,
            start,
        };
        let mut op = Order {
            clan: owner.clan,
            party: party.clone(),
            members,
            enemy: None,
            home: Destination::home(origin, loc(first)),
            target: Destination::home(&spot, Destination::center(&spot)),
            task: Some(task),
            started: now,
            expires: now,
            returning: false,
            quiet_since: None,
        };
        let mut stage = Vec::new();
        let mut arrive = now;
        for (rank, id) in op.members.iter().enumerate() {
            let i = self.by_id[id];
            let mut b = self.bots[i].clone();
            b.party_id = Some(op.party.clone());
            b.extra_stats.insert("nativePartySlot".into(), json!(rank));
            b.extra_stats.insert(DUTY.into(), json!(op.party));
            b.extra_stats.insert(ITEM.into(), json!(item));
            if let Some(h) = b.hunt.take() {
                h.release(&mut b);
            }
            b.kill_progress = 0.;
            b.order_wait_until_ms = 0;
            economy::travel_to_field(&mut b, &spot, now);
            let Some(trip) = b.errand.as_ref() else {
                return Ok(());
            };
            arrive = arrive.max(trip.due);
            stage.push((i, b));
        }
        op.expires = arrive.saturating_add(self.campaign.rules.duration);
        stage[0].1.extra_stats.insert(ORDER.into(), json!(&op));
        let rows: Vec<_> = stage.iter().map(|(_, b)| bot_life_row(b, now)).collect();
        let bags: Vec<_> = stage.iter().map(|(_, b)| b.bag.changes(b.id)).collect();
        let items = db.start_order_field(
            &rows,
            &bags,
            Departure {
                owner,
                order: o,
                key: &key,
                displaced: &displaced,
                now,
            },
        )?;
        self.disband_field_parties(&displaced, &op.members);
        for (i, b) in stage {
            self.bots[i] = b;
        }
        self.accept_clan_batch(&rows, items);
        self.party_seq = seq;
        let slot = self.parties.len();
        for &id in &op.members {
            self.party_slots.insert(id, slot);
        }
        self.parties.push(SimParty {
            id: party,
            members: op.members.clone(),
        });
        self.work.clan_order_expeditions += 1;
        self.campaign.active.insert(owner.clan, op);
        Ok(())
    }
}
