//! An order owns its copies across pauses and restarts. Delivery uses
//! the same swap transaction as the one-off C4 deposit.
use super::*;
use crate::persistence::bot_clans::tasks::Order;

impl LivingWorld {
    pub(in crate::game_server::bots::living_world::clans) fn deliver_order(
        &mut self,
        w: &LoadedWorldData,
        db: &mut WorldStore,
        owner: Owner,
        order: &Order,
        roster: &[i64],
        now: i64,
    ) -> io::Result<bool> {
        let item = order.settings.item_id;
        if owner.level < 1 || !economy::transferable(w, item) {
            return Ok(false);
        }
        let stock = db.order_holdings(order, true)?;
        if stock.delivered >= order.settings.amount {
            return Ok(false);
        }
        let Some(lot) = stock.lot else {
            return Ok(false);
        };
        let Some((wearer, slot, true)) =
            self.order_wearer(w, roster, owner.clan, item, lot.enchant)
        else {
            return Ok(false);
        };
        self.settle_gear(
            db,
            owner,
            Plan {
                wearer,
                slot,
                gain: 0.,
                lot,
                offer: None,
                release: Release::Order {
                    id: order.id,
                    revision: order.revision,
                    copy: stock.delivered,
                },
            },
            now,
        )?;
        self.work.clan_order_deliveries += 1;
        self.reload_committed_kits(w, db);
        Ok(true)
    }
}
