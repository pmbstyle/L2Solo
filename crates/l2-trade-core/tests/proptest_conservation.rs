#![forbid(unsafe_code)]

//! Property-based conservation suite for `l2-trade-core::conservation`.
//!
//! Simulates arbitrary sequences of P2P trades, private store sells (including
//! Package Sell bundles), private store buys, and personal/clan warehouse
//! deposits and withdrawals across 3 players, proving after every single step:
//! 1. Total Adena across all players plus burned warehouse fees is strictly invariant.
//! 2. Total quantity of every item across all inventories and warehouses is strictly invariant.
//! 3. All balances stay within `[0, MAX_ADENA]` / `[0, MAX_STACK]`.
//! 4. Rejected operations leave state bit-for-bit unchanged.
//!
//! Default case count is `proptest`'s 256 (`< 1s` in CI); set `PROPTEST_CASES` to scale up.

use std::collections::BTreeMap;

use l2_trade_core::conservation::{
    checked_adena_sum, checked_line_total, checked_stack_delta, checked_warehouse_deposit_fee,
    clan_warehouse_access_allowed, is_sell_store_wire_type, package_sell_request_valid,
    sell_store_wire_type, MAX_ADENA, MAX_STACK,
};
use proptest::prelude::*;

const NUM_PLAYERS: usize = 3;
const ITEM_IDS: [u32; 3] = [1, 1060, 1835];
const CLAN_PRIV_VIEW_WH: i32 = 0x04;
const WH_FEE_PER_SLOT: i64 = 30;

fn fuzz_config() -> ProptestConfig {
    ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PlayerState {
    adena: i64,
    items: BTreeMap<u32, i64>,
    private_wh: BTreeMap<u32, i64>,
    is_leader: bool,
    clan_privileges: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct EconomyWorld {
    players: [PlayerState; NUM_PLAYERS],
    clan_wh: BTreeMap<u32, i64>,
    clan_level: i32,
    burned_fees: i64,
}

impl EconomyWorld {
    fn total_adena_with_fees(&self) -> i128 {
        self.players
            .iter()
            .map(|p| i128::from(p.adena))
            .sum::<i128>()
            + i128::from(self.burned_fees)
    }

    fn total_item_count(&self, item_id: u32) -> i128 {
        let mut total = i128::from(*self.clan_wh.get(&item_id).unwrap_or(&0));
        for p in &self.players {
            total += i128::from(*p.items.get(&item_id).unwrap_or(&0));
            total += i128::from(*p.private_wh.get(&item_id).unwrap_or(&0));
        }
        total
    }

    fn assert_bounds(&self) {
        assert!(self.burned_fees >= 0 && self.burned_fees <= MAX_ADENA);
        for p in &self.players {
            assert!(p.adena >= 0 && p.adena <= MAX_ADENA);
            for &amt in p.items.values() {
                assert!(amt >= 0 && amt <= MAX_STACK);
            }
            for &amt in p.private_wh.values() {
                assert!(amt >= 0 && amt <= MAX_STACK);
            }
        }
        for &amt in self.clan_wh.values() {
            assert!(amt >= 0 && amt <= MAX_STACK);
        }
    }

    fn apply_p2p_trade(
        &mut self,
        a: usize,
        b: usize,
        a_adena: i64,
        b_adena: i64,
        a_item: (u32, i64),
        b_item: (u32, i64),
        cancelled: bool,
    ) -> Result<(), &'static str> {
        if cancelled {
            return Err("cancelled");
        }
        if a == b || a >= NUM_PLAYERS || b >= NUM_PLAYERS {
            return Err("invalid_pair");
        }
        if a_adena < 0 || b_adena < 0 || a_adena > self.players[a].adena || b_adena > self.players[b].adena {
            return Err("invalid_adena");
        }
        let a_after_out = self.players[a].adena - a_adena;
        let b_after_out = self.players[b].adena - b_adena;
        let a_new_adena = checked_adena_sum(a_after_out, b_adena).ok_or("adena_overflow_a")?;
        let b_new_adena = checked_adena_sum(b_after_out, a_adena).ok_or("adena_overflow_b")?;

        let (aid, a_qty) = a_item;
        let (bid, b_qty) = b_item;
        if a_qty < 0 || b_qty < 0 {
            return Err("negative_qty");
        }
        let mut next = self.clone();
        if a_qty > 0 {
            let src = *next.players[a].items.get(&aid).unwrap_or(&0);
            let dst = *next.players[b].items.get(&aid).unwrap_or(&0);
            let (ns, nd) = checked_stack_delta(src, a_qty, dst).ok_or("item_a_invalid")?;
            next.players[a].items.insert(aid, ns);
            next.players[b].items.insert(aid, nd);
        }
        if b_qty > 0 {
            let src = *next.players[b].items.get(&bid).unwrap_or(&0);
            let dst = *next.players[a].items.get(&bid).unwrap_or(&0);
            let (ns, nd) = checked_stack_delta(src, b_qty, dst).ok_or("item_b_invalid")?;
            next.players[b].items.insert(bid, ns);
            next.players[a].items.insert(bid, nd);
        }
        next.players[a].adena = a_new_adena;
        next.players[b].adena = b_new_adena;
        *self = next;
        Ok(())
    }

    fn apply_private_store_sell(
        &mut self,
        seller: usize,
        buyer: usize,
        package_sale: bool,
        offer_lines: &[(u32, i64, i64)],
        req_count: usize,
        req_qty_0: i64,
    ) -> Result<(), &'static str> {
        if seller == buyer || seller >= NUM_PLAYERS || buyer >= NUM_PLAYERS || offer_lines.is_empty() {
            return Err("invalid_store");
        }
        let wire_type = sell_store_wire_type(package_sale);
        assert!(is_sell_store_wire_type(wire_type));
        let take_len = req_count.min(offer_lines.len());
        if take_len == 0 {
            return Err("empty_req");
        }
        let mut next = self.clone();
        let mut grand_total: i64 = 0;
        for (idx, &(item_id, offered_qty, price)) in offer_lines.iter().take(take_len).enumerate() {
            let req_amt = if idx == 0 { req_qty_0 } else { offered_qty };
            if !package_sell_request_valid(package_sale, offer_lines.len(), take_len, offered_qty, req_amt) {
                return Err("package_mismatch");
            }
            let line_total = checked_line_total(req_amt, price).ok_or("line_overflow")?;
            grand_total = checked_adena_sum(grand_total, line_total).ok_or("total_overflow")?;
            let src = *next.players[seller].items.get(&item_id).unwrap_or(&0);
            let dst = *next.players[buyer].items.get(&item_id).unwrap_or(&0);
            let (ns, nd) = checked_stack_delta(src, req_amt, dst).ok_or("item_invalid")?;
            next.players[seller].items.insert(item_id, ns);
            next.players[buyer].items.insert(item_id, nd);
        }
        if grand_total > next.players[buyer].adena {
            return Err("not_enough_adena");
        }
        let new_seller_adena =
            checked_adena_sum(next.players[seller].adena, grand_total).ok_or("seller_overflow")?;
        next.players[buyer].adena -= grand_total;
        next.players[seller].adena = new_seller_adena;
        *self = next;
        Ok(())
    }

    fn apply_private_store_buy(
        &mut self,
        buyer: usize,
        seller: usize,
        item_id: u32,
        wanted_qty: i64,
        price: i64,
        sell_qty: i64,
    ) -> Result<(), &'static str> {
        if buyer == seller || buyer >= NUM_PLAYERS || seller >= NUM_PLAYERS {
            return Err("invalid_store");
        }
        if wanted_qty <= 0 || sell_qty <= 0 || sell_qty > wanted_qty || price <= 0 {
            return Err("invalid_qty_or_price");
        }
        let total = checked_line_total(sell_qty, price).ok_or("line_overflow")?;
        if total > self.players[buyer].adena {
            return Err("not_enough_adena");
        }
        let new_seller_adena =
            checked_adena_sum(self.players[seller].adena, total).ok_or("seller_overflow")?;
        let src = *self.players[seller].items.get(&item_id).unwrap_or(&0);
        let dst = *self.players[buyer].items.get(&item_id).unwrap_or(&0);
        let (ns, nd) = checked_stack_delta(src, sell_qty, dst).ok_or("item_invalid")?;
        self.players[buyer].adena -= total;
        self.players[seller].adena = new_seller_adena;
        self.players[seller].items.insert(item_id, ns);
        self.players[buyer].items.insert(item_id, nd);
        Ok(())
    }

    fn apply_wh_deposit(
        &mut self,
        actor: usize,
        clan: bool,
        item_id: u32,
        qty: i64,
    ) -> Result<(), &'static str> {
        if actor >= NUM_PLAYERS {
            return Err("invalid_actor");
        }
        if clan
            && !clan_warehouse_access_allowed(
                self.clan_level,
                self.players[actor].is_leader,
                self.players[actor].clan_privileges,
                CLAN_PRIV_VIEW_WH,
            )
        {
            return Err("denied");
        }
        let fee = checked_warehouse_deposit_fee(1, WH_FEE_PER_SLOT).ok_or("fee_overflow")?;
        if self.players[actor].adena < fee {
            return Err("not_enough_fee");
        }
        let new_burned = checked_adena_sum(self.burned_fees, fee).ok_or("fee_sum_overflow")?;
        let src = *self.players[actor].items.get(&item_id).unwrap_or(&0);
        let dst = if clan {
            *self.clan_wh.get(&item_id).unwrap_or(&0)
        } else {
            *self.players[actor].private_wh.get(&item_id).unwrap_or(&0)
        };
        let (ns, nd) = checked_stack_delta(src, qty, dst).ok_or("item_invalid")?;
        self.players[actor].adena -= fee;
        self.burned_fees = new_burned;
        self.players[actor].items.insert(item_id, ns);
        if clan {
            self.clan_wh.insert(item_id, nd);
        } else {
            self.players[actor].private_wh.insert(item_id, nd);
        }
        Ok(())
    }

    fn apply_wh_withdraw(
        &mut self,
        actor: usize,
        clan: bool,
        item_id: u32,
        qty: i64,
    ) -> Result<(), &'static str> {
        if actor >= NUM_PLAYERS {
            return Err("invalid_actor");
        }
        if clan
            && !clan_warehouse_access_allowed(
                self.clan_level,
                self.players[actor].is_leader,
                self.players[actor].clan_privileges,
                CLAN_PRIV_VIEW_WH,
            )
        {
            return Err("denied");
        }
        let src = if clan {
            *self.clan_wh.get(&item_id).unwrap_or(&0)
        } else {
            *self.players[actor].private_wh.get(&item_id).unwrap_or(&0)
        };
        let dst = *self.players[actor].items.get(&item_id).unwrap_or(&0);
        let (ns, nd) = checked_stack_delta(src, qty, dst).ok_or("item_invalid")?;
        if clan {
            self.clan_wh.insert(item_id, ns);
        } else {
            self.players[actor].private_wh.insert(item_id, ns);
        }
        self.players[actor].items.insert(item_id, nd);
        Ok(())
    }
}

#[derive(Clone, Debug)]
enum Op {
    P2pTrade {
        a: usize,
        b: usize,
        a_adena: i64,
        b_adena: i64,
        a_item_idx: usize,
        a_qty: i64,
        b_item_idx: usize,
        b_qty: i64,
        cancelled: bool,
    },
    SellStore {
        seller: usize,
        buyer: usize,
        package_sale: bool,
        qty1: i64,
        price1: i64,
        qty2: i64,
        price2: i64,
        req_count: usize,
        req_qty_0: i64,
    },
    BuyStore {
        buyer: usize,
        seller: usize,
        item_idx: usize,
        wanted_qty: i64,
        price: i64,
        sell_qty: i64,
    },
    WhDeposit {
        actor: usize,
        clan: bool,
        item_idx: usize,
        qty: i64,
    },
    WhWithdraw {
        actor: usize,
        clan: bool,
        item_idx: usize,
        qty: i64,
    },
    ToggleClanPriv {
        actor: usize,
        grant: bool,
    },
}

fn arb_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (0usize..NUM_PLAYERS, 0usize..NUM_PLAYERS, -5i64..500, -5i64..500, 0usize..3, -2i64..15, 0usize..3, -2i64..15, any::<bool>())
            .prop_map(|(a, b, a_adena, b_adena, a_item_idx, a_qty, b_item_idx, b_qty, cancelled)| Op::P2pTrade {
                a, b, a_adena, b_adena, a_item_idx, a_qty, b_item_idx, b_qty, cancelled
            }),
        (0usize..NUM_PLAYERS, 0usize..NUM_PLAYERS, any::<bool>(), 0i64..12, -5i64..300, 0i64..12, -5i64..300, 0usize..3, -1i64..14)
            .prop_map(|(seller, buyer, package_sale, qty1, price1, qty2, price2, req_count, req_qty_0)| Op::SellStore {
                seller, buyer, package_sale, qty1, price1, qty2, price2, req_count, req_qty_0
            }),
        (0usize..NUM_PLAYERS, 0usize..NUM_PLAYERS, 0usize..3, -1i64..12, -5i64..300, -1i64..14)
            .prop_map(|(buyer, seller, item_idx, wanted_qty, price, sell_qty)| Op::BuyStore {
                buyer, seller, item_idx, wanted_qty, price, sell_qty
            }),
        (0usize..NUM_PLAYERS, any::<bool>(), 0usize..3, -1i64..12)
            .prop_map(|(actor, clan, item_idx, qty)| Op::WhDeposit { actor, clan, item_idx, qty }),
        (0usize..NUM_PLAYERS, any::<bool>(), 0usize..3, -1i64..12)
            .prop_map(|(actor, clan, item_idx, qty)| Op::WhWithdraw { actor, clan, item_idx, qty }),
        (0usize..NUM_PLAYERS, any::<bool>())
            .prop_map(|(actor, grant)| Op::ToggleClanPriv { actor, grant }),
    ]
}

fn arb_world() -> impl Strategy<Value = EconomyWorld> {
    (
        prop::collection::vec(0i64..5_000, NUM_PLAYERS),
        prop::collection::vec(prop::collection::vec(0i64..30, ITEM_IDS.len()), NUM_PLAYERS),
        prop::collection::vec(0i64..20, ITEM_IDS.len()),
        0i32..3,
    )
        .prop_map(|(adenas, invs, cwh, clan_level)| {
            let mk_player = |idx: usize| PlayerState {
                adena: adenas[idx],
                items: ITEM_IDS
                    .iter()
                    .enumerate()
                    .map(|(j, &id)| (id, invs[idx][j]))
                    .collect(),
                private_wh: BTreeMap::new(),
                is_leader: idx == 0,
                clan_privileges: if idx == 0 || idx == 1 {
                    CLAN_PRIV_VIEW_WH
                } else {
                    0
                },
            };
            EconomyWorld {
                players: [mk_player(0), mk_player(1), mk_player(2)],
                clan_wh: ITEM_IDS
                    .iter()
                    .enumerate()
                    .map(|(j, &id)| (id, cwh[j]))
                    .collect(),
                clan_level,
                burned_fees: 0,
            }
        })
}

proptest! {
    #![proptest_config(fuzz_config())]

    #[test]
    fn random_economy_ops_strictly_conserve_adena_and_items(
        mut world in arb_world(),
        ops in prop::collection::vec(arb_op(), 1..40),
    ) {
        let initial_adena = world.total_adena_with_fees();
        let initial_items: BTreeMap<u32, i128> = ITEM_IDS
            .iter()
            .map(|&id| (id, world.total_item_count(id)))
            .collect();
        world.assert_bounds();

        for op in ops {
            let snapshot = world.clone();
            let res: Result<(), &'static str> = match op {
                Op::P2pTrade {
                    a, b, a_adena, b_adena, a_item_idx, a_qty, b_item_idx, b_qty, cancelled,
                } => world.apply_p2p_trade(
                    a,
                    b,
                    a_adena,
                    b_adena,
                    (ITEM_IDS[a_item_idx], a_qty),
                    (ITEM_IDS[b_item_idx], b_qty),
                    cancelled,
                ),
                Op::SellStore {
                    seller, buyer, package_sale, qty1, price1, qty2, price2, req_count, req_qty_0,
                } => {
                    let lines = [(ITEM_IDS[0], qty1, price1), (ITEM_IDS[2], qty2, price2)];
                    world.apply_private_store_sell(seller, buyer, package_sale, &lines, req_count, req_qty_0)
                }
                Op::BuyStore { buyer, seller, item_idx, wanted_qty, price, sell_qty } => {
                    world.apply_private_store_buy(buyer, seller, ITEM_IDS[item_idx], wanted_qty, price, sell_qty)
                }
                Op::WhDeposit { actor, clan, item_idx, qty } => {
                    world.apply_wh_deposit(actor, clan, ITEM_IDS[item_idx], qty)
                }
                Op::WhWithdraw { actor, clan, item_idx, qty } => {
                    world.apply_wh_withdraw(actor, clan, ITEM_IDS[item_idx], qty)
                }
                Op::ToggleClanPriv { actor, grant } => {
                    world.players[actor].clan_privileges = if grant { CLAN_PRIV_VIEW_WH } else { 0 };
                    Ok(())
                }
            };
            if res.is_err() {
                prop_assert_eq!(&world, &snapshot, "rejected op must not mutate state");
            }
            world.assert_bounds();
            prop_assert_eq!(
                world.total_adena_with_fees(),
                initial_adena,
                "Adena + fees conservation violated"
            );
            for &id in &ITEM_IDS {
                prop_assert_eq!(
                    world.total_item_count(id),
                    initial_items[&id],
                    "item {} conservation violated",
                    id
                );
            }
        }
    }
}
