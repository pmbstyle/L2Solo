//! Moving to another funded step after a receipt. Rows store cumulative
//! amounts and the rooted packet keeps the keys in a separate tail.
use crate::price_belief as price;

/// The receipt has already been debited from its own row. Release any
/// unused fare on that row only. Keep all other bids and their identities.
pub fn retire(packet: &[f64], item: u32, reserve_used: f64) -> Option<Vec<f64>> {
    let (mut header, mut rows) = price::decode_money_packet(packet)?;
    if !reserve_used.is_finite()
        || !(0.0..=header.refill_reserve).contains(&reserve_used)
        || item == 0
        || rows.len() > price::MONEY_ROWS
        || !price::is_rooted(packet)
        || !header.money_price.is_finite()
        || header.money_price <= 0.
    {
        return None;
    }
    let mut before = 0.;
    let mut release = None;
    for r in &mut rows {
        if r.item_id == 0 || r.root_id == 0 || r.cumulative < before || !r.cumulative.is_finite() {
            return None;
        }
        let charge = r.cumulative - before;
        before = r.cumulative;
        if r.item_id == item && release.replace(charge).is_some() {
            return None;
        }
        r.cumulative -= release.unwrap_or(0.);
    }
    release?;
    rows.retain(|r| r.item_id != item);
    header.refill_reserve -= reserve_used;
    let mut result = price::encode_money_header(header);
    for r in &rows {
        result.extend_from_slice(&[r.ratio, r.cumulative, f64::from(r.item_id)]);
    }
    if !rows.is_empty() {
        result.extend(rows.iter().map(|r| f64::from(r.root_id)));
        result.extend_from_slice(&[rows.len() as f64, price::MONEY_ROOTED]);
    }
    Some(result)
}

#[derive(Clone, Copy)]
pub struct Bid<'a> {
    pub key: &'a str,
    pub item: u32,
    pub ratio: f64,
    pub charge: f64,
    pub later: bool,
}

impl Bid<'_> {
    /// Check ownership of a funded row or add a deferred tier at the end.
    /// Neither a later tier nor a changed fare may eat another reservation.
    pub fn start(self, packet: &[f64], wallet: f64) -> Option<Vec<f64>> {
        let rows = price::funded_rows(packet);
        let total = if rows == 0 {
            0.
        } else {
            price::funded_cumulative(packet, rows - 1)?
        };
        let reserve = price::refill_reserve(packet)?;
        if self.item == 0
            || self.key.is_empty()
            || !(self.ratio > 0. && self.ratio.is_finite())
            || !(self.charge.is_finite() && self.charge >= 0.)
            || !(wallet.is_finite() && wallet >= total + reserve)
        {
            return None;
        }
        let mut result = packet.to_vec();
        if self.later {
            if rows >= price::MONEY_ROWS
                || price::item_row(packet, self.item).is_some()
                || wallet < total + reserve + self.charge
            {
                return None;
            }
            price::add_funded(
                &mut result,
                self.ratio,
                total + self.charge,
                self.item,
                price::MONEY_ROWS,
                Some(self.key),
            );
        } else {
            let row = price::item_row(packet, self.item)?;
            let preceding = if row == 0 {
                0.
            } else {
                price::funded_cumulative(packet, row - 1)?
            };
            if price::funded_root(packet, row) != price::root_id(self.key)
                || price::funded_cumulative(packet, row)? - preceding < self.charge
            {
                return None;
            }
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_receipt_compacts_both_parallel_arrays_and_can_only_release_its_own_funds() {
        let mut p = vec![1000., 0.001, 100., 0.];
        for (id, total, key) in [
            (10, 70., "power:10"),
            (11, 75., "stock:shots"),
            (12, 125., "power:12"),
        ] {
            price::add_funded(&mut p, 0.1, total, id, 8, Some(key));
        }
        assert!(retire(&p, 10, 101.).is_none());
        assert!(retire(&p, 99, 0.).is_none());
        let q = retire(&p, 11, 60.).unwrap();
        assert_eq!(price::funded_rows(&q), 2);
        assert_eq!(price::funded_cumulative(&q, 1), Some(120.));
        assert_eq!(price::funded_root(&q, 1), price::root_id("power:12"));
        assert_eq!(price::refill_reserve(&q), Some(40.));
        let mut bid = Bid {
            item: 12,
            key: "power:12",
            ratio: 0.1,
            charge: 50.,
            later: false,
        };
        assert_eq!(bid.start(&q, 160.).unwrap(), q);
        bid.charge = 51.;
        assert!(bid.start(&q, 500.).is_none());
        bid.later = true;
        assert!(bid.start(&q, 500.).is_none());
        bid.item = 13;
        bid.key = "power:13";
        assert!(bid.start(&q, 210.).is_none());
        let next = bid.start(&q, 211.).unwrap();
        assert_eq!(price::funded_root(&next, 2), price::root_id("power:13"));
        assert_eq!(price::funded_cumulative(&next, 2), Some(171.));
    }
}
