//! A service spell is a single exchange. Persist the recipient's post-cast
//! effect store, the exact offered stack and the bot's wallet in the same
//! transaction. Never transfer an inventory stack to a bot as well.
use super::*;

pub(crate) struct SupportPayment<'a> {
    pub customer: i64,
    pub seller: i64,
    pub adena_stack: Option<i64>,
    pub price: i64,
    pub next_mp: f64,
    pub effects: &'a str,
}

impl WorldStore {
    pub(crate) fn settle_support(
        &mut self,
        sale: SupportPayment<'_>,
    ) -> io::Result<Vec<ItemRecord>> {
        let SupportPayment {
            customer,
            seller,
            adena_stack,
            price,
            next_mp,
            effects,
        } = sale;
        let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "expired support payment");
        if customer == seller
            || !(0..=i64::from(i32::MAX)).contains(&price)
            || !next_mp.is_finite()
            || next_mp < 0.
        {
            return Err(invalid());
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[customer, seller])?;
        if price > 0 {
            let object = adena_stack.ok_or_else(invalid)?;
            let changed=tx.execute(
                "UPDATE items SET amount=amount-?3 WHERE characterId=?1 AND id=?2 AND selfId=57 \
                 AND equipped=0 AND petData IS NULL AND amount>?3",params![customer,object,price]
            ).map_err(sql_err)?;
            if changed == 0
                && tx
                    .execute(
                        "DELETE FROM items WHERE characterId=?1 AND id=?2 AND selfId=57 \
                 AND equipped=0 AND petData IS NULL AND amount=?3",
                        params![customer, object, price],
                    )
                    .map_err(sql_err)?
                    != 1
            {
                return Err(invalid());
            }
        }
        // Pending field sales can be waiting for their linked checkpoint.
        // Apply the same increment to both durable and live revisions.
        if tx
            .execute(
                "UPDATE bot_life_state SET adena=adena+?1,mp=?2 WHERE characterId=?3 \
             AND adena BETWEEN 0 AND 2147483647-?1",
                params![price, next_mp, seller],
            )
            .map_err(sql_err)?
            != 1
            || tx
                .execute(
                    "UPDATE characters SET effects=?1 WHERE id=?2",
                    params![effects, customer],
                )
                .map_err(sql_err)?
                != 1
        {
            return Err(invalid());
        }
        let items = if price > 0 {
            Self::items_in(&tx, self.world_data.as_deref(), customer)?
        } else {
            Vec::new()
        };
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&customer);
        self.pending.remove(&seller);
        Ok(items)
    }
}
