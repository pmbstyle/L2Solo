//! A direct_drop request is for a single wearable object. The promised
//! fee becomes unavailable on formation and is earned only on delivery.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::game_server::bots::living_world::parties) struct Help {
    payer_id: i64,
    item_id: u32,
    helper_ids: Vec<i64>,
    baseline_amount: i64,
    pub(in crate::game_server::bots::living_world::parties) fee: i64,
    pub(super) remaining: i64,
    status: String,
    paid: i64,
    refunded: i64,
    delivered: u8,
    count: u8,
}

pub(in crate::game_server::bots::living_world::parties) fn offer(
    l: &LivingWorld,
    ids: &[i64],
) -> Option<Option<Box<Help>>> {
    if !(2..=BACKGROUND_PARTY_LIMIT).contains(&ids.len())
        || ids.iter().enumerate().any(|(j, id)| {
            ids[..j].contains(id)
                || l.bots[l.by_id[id]].has_escrow()
                || l.is_trading(*id)
                || l.changing_kit(*id)
        })
    {
        return None;
    }
    let b = &l.bots[l.by_id[&ids[0]]];
    let Some(r) = b.extra_stats.get("partyRequest") else {
        return Some(None);
    };
    let h = &r["helpDeal"];
    if h.is_null() {
        return Some(None);
    }
    let fee = h["fee"].as_i64()?;
    let item = materials::number(&h["itemId"])?;
    if h["payerId"] != b.id
        || h["count"] != 1
        || fee <= 0
        || fee > i64::from(i32::MAX)
        || r["priority"] != "required"
        || r["itemId"] != item
        || r["targetId"] != item
        || !b.direct_hunt()
        || b.adena < fee
        || l.suppliers.help_budget(b, item)? < fee
    {
        return None;
    }
    Some(Some(Box::new(Help {
        payer_id: b.id,
        item_id: item,
        helper_ids: ids[1..].to_vec(),
        baseline_amount: objectives::owns(b, item),
        fee,
        remaining: fee,
        status: "funded".into(),
        paid: 0,
        refunded: 0,
        delivered: 0,
        count: 1,
    })))
}

impl BotState {
    pub(in crate::game_server::bots::living_world) fn promised(&self, item: u32) -> bool {
        self.terms()
            .and_then(|a| a.help.as_ref())
            .is_some_and(|h| h.remaining > 0 && h.item_id == item && h.payer_id == self.id)
    }
}

impl LivingWorld {
    /// An empty set is the common case. Work in original member order,
    /// never roster hash order. Only retained helpers share the remainder.
    pub(in crate::game_server::bots) fn settle_help(&mut self) {
        if self.gear_sponsors.is_empty() {
            return;
        }
        let mut ids = self.gear_sponsors.iter().copied().collect::<Vec<_>>();
        ids.sort_unstable();
        for id in ids {
            if self.settle_one(id) {
                self.gear_sponsors.remove(&id);
            }
        }
    }
    fn settle_one(&mut self, id: i64) -> bool {
        let Some(&slot) = self.by_id.get(&id) else {
            return true;
        };
        let b = &self.bots[slot];
        let Some(a) = b.agreement.as_ref() else {
            return true;
        };
        let Some(h) = a.help.as_deref() else {
            return true;
        };
        if h.remaining == 0 {
            return true;
        }
        if h.payer_id != id
            || h.count != 1
            || h.item_id == 0
            || h.baseline_amount < 0
            || h.status != "funded"
            || h.remaining != h.fee
            || h.paid != 0
            || h.refunded != 0
            || h.delivered != 0
            || !(1..=i64::from(i32::MAX)).contains(&h.fee)
            || h.helper_ids.len() >= BACKGROUND_PARTY_LIMIT
        {
            return true;
        }
        let roster = self.hunting_party(id).unwrap_or_default();
        let mut retained = [0usize; BACKGROUND_PARTY_LIMIT];
        let mut count = 0;
        if b.party_id.as_ref() == Some(&a.party_id) && roster.contains(&id) {
            for peer in &h.helper_ids {
                if let Some(&i) = self.by_id.get(peer)
                    && *peer != id
                    && roster.contains(peer)
                    && self.bots[i].party_id.as_ref() == Some(&a.party_id)
                    && !retained[..count].contains(&i)
                {
                    retained[count] = i;
                    count += 1;
                }
            }
        }
        let delivered = objectives::owns(b, h.item_id) > h.baseline_amount;
        if count > 0 && !delivered && b.direct_hunt() {
            return false;
        }
        let fee = h.remaining;
        let pay = count > 0 && delivered;
        let item = h.item_id;
        let mut credits = [0i64; BACKGROUND_PARTY_LIMIT];
        if pay {
            for (n, &i) in retained[..count].iter().enumerate() {
                credits[n] = fee / count as i64 + i64::from((n as i64) < fee % count as i64);
                if self.bots[i].adena > i64::from(i32::MAX) - credits[n] {
                    return false;
                }
            }
        } else if b.adena > i64::from(i32::MAX) - fee {
            return false;
        }
        // Everything above is validation. No yielding between the debit,
        // physical pickup, credits and their shared checkpoint revision.
        let b = &mut self.bots[slot];
        let paid = b
            .agreement
            .as_mut()
            .expect("party agreement is active")
            .help
            .as_mut()
            .expect("party assistance is active");
        paid.remaining = 0;
        if pay {
            paid.paid = fee;
            paid.status = "completed".into();
            paid.delivered = 1;
            economy::consume_gear_fee(b, item, fee);
            self.work.gear_hunt_paid += fee as u64;
            for (j, &i) in retained[..count].iter().enumerate() {
                self.bots[i].adena += credits[j];
                self.link_snapshot(self.bots[i].id);
            }
        } else {
            paid.status = "cancelled".into();
            paid.refunded = fee;
            b.adena += fee;
            self.work.gear_hunt_refunds += fee as u64;
        }
        self.link_snapshot(id);
        true
    }
}
