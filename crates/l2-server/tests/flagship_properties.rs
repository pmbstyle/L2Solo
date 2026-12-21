//! North Star §4.D Flagship property tests (deterministic exhaustive boundary sweeps).
//!
//! 1. Death/EXP non-exploit: composing `l2_c4_rules_core::death_exp_loss` with
//!    `l2_cold_world_core::resurrect::DeathEntitlement::restore` never increases EXP
//!    and enforces single-use entitlement consumption.
//! 2. NPC economy no-arbitrage: `npc_buy_price(base) <= display_price_at_rate(base, tax)`
//!    for all positive base prices and `tax in 0..=25`, strictly `<` for `base >= 2`.
//! 3. Conservation invariants across `transfer_adena`, `split_stack`, `merge_stacks`,
//!    `warehouse_deposit`, `warehouse_withdraw`, and `apply_enchant`.

use l2_c4_rules_core::{death_exp_loss, npc_buy_price};
use l2_cold_world_core::resurrect::DeathEntitlement;
use l2_economy_verified::{
    apply_enchant, merge_stacks, split_stack, transfer_adena, warehouse_deposit,
    warehouse_withdraw, EnchantOutcome, WarehouseState, MAX_ADENA, MAX_STACK,
};
use l2_siege_core::tax::display_price_at_rate;

#[test]
fn flagship_death_exp_non_exploit_property() {
    let intervals = [0u64, 1, 295, 10_000, 1_000_000, 100_000_000_000, 900_000_000_000_000];
    let bps_samples = [0u32, 100, 175, 250, 400, 700, 1_000, 10_000, 10_001];
    let recovery_pcts = [-10.0f64, 0.0, 25.5, 50.0, 69.6, 100.0, 150.0, f64::NAN, f64::INFINITY];

    for &interval in &intervals {
        for &bps in &bps_samples {
            let Some(raw_loss) = death_exp_loss(interval, bps) else {
                assert!(bps > 10_000, "unexpected None for bps={bps}, interval={interval}");
                continue;
            };
            assert!(raw_loss <= interval);
            for &exp_before in &[0u64, raw_loss / 2, raw_loss, raw_loss.saturating_add(500)] {
                let lost = exp_before.min(raw_loss);
                let after_death = exp_before - lost;
                for &pct in &recovery_pcts {
                    let mut ent = DeathEntitlement::pending(exp_before as i64, lost as i64);
                    let restored = ent
                        .restore(after_death as i64, pct)
                        .expect("pending entitlement must restore once");
                    assert!(
                        restored.total_exp <= exp_before as i64,
                        "death+resurrect gained EXP: before={exp_before} lost={lost} pct={pct} after={}",
                        restored.total_exp
                    );
                    assert!(
                        ent.restore(restored.total_exp, pct).is_none(),
                        "death entitlement must be single-use"
                    );
                }
            }
        }
    }
}

#[test]
fn flagship_npc_economy_no_arbitrage_property() {
    for base in 1i64..=10_000 {
        let vendor_buy = npc_buy_price(base);
        for tax_pct in [0i64, 5, 10, 15, 25] {
            let shop_sell = display_price_at_rate(base, tax_pct);
            assert!(
                vendor_buy <= shop_sell,
                "arbitrage at base={base} tax={tax_pct}: vendor_buy={vendor_buy} > shop_sell={shop_sell}"
            );
            if base >= 2 {
                assert!(
                    vendor_buy < shop_sell,
                    "expected strict sink at base={base} tax={tax_pct}: vendor_buy={vendor_buy} shop_sell={shop_sell}"
                );
            }
        }
    }
    assert_eq!(npc_buy_price(0), 0);
    assert_eq!(npc_buy_price(-100), 0);
    assert_eq!(npc_buy_price(1), 1);
    assert_eq!(npc_buy_price(2600), 1300);
}

#[test]
fn flagship_conservation_invariants_across_economy_ops() {
    // Adena transfer conservation & overflow refusal.
    for &(from, to, amt) in &[
        (1000u64, 500u64, 250u64),
        (1000, MAX_ADENA - 10, 10),
        (MAX_ADENA, 0, MAX_ADENA),
    ] {
        let pair = transfer_adena(from, to, amt).expect("valid transfer");
        assert_eq!(pair.from_adena + pair.to_adena, from + to);
    }
    assert!(transfer_adena(100, 0, 101).is_none());
    assert!(transfer_adena(100, MAX_ADENA, 1).is_none());

    // Stack split & merge conservation.
    let split = split_stack(500, 123).expect("valid split");
    assert_eq!(split.first + split.second, 500);
    assert!(split_stack(100, 101).is_none());

    let merged = merge_stacks(MAX_STACK - 10, 50, MAX_STACK).expect("valid partial merge");
    assert_eq!(merged.first, MAX_STACK);
    assert_eq!(merged.second, 40);
    assert_eq!(merged.first + merged.second, (MAX_STACK - 10) + 50);

    // Warehouse deposit / withdraw conservation (including fee accounting).
    let st = WarehouseState {
        inv_adena: 1000,
        wh_adena: 200,
        inv_item: 500,
        wh_item: 100,
    };
    let after_dep = warehouse_deposit(st, 250, 30).expect("valid deposit");
    assert_eq!(after_dep.inv_adena + after_dep.wh_adena + 30, st.inv_adena + st.wh_adena);
    assert_eq!(after_dep.inv_item + after_dep.wh_item, st.inv_item + st.wh_item);
    assert!(warehouse_deposit(st, 250, 1001).is_none());
    assert!(warehouse_deposit(st, 501, 30).is_none());

    let after_wd = warehouse_withdraw(after_dep, 350).expect("valid withdraw");
    assert_eq!(after_wd.inv_item + after_wd.wh_item, st.inv_item + st.wh_item);
    assert_eq!(after_wd.inv_item, 600);
    assert_eq!(after_wd.wh_item, 0);
    assert!(warehouse_withdraw(after_dep, 351).is_none());

    // Enchant state transitions consume scroll cleanly and never invent items.
    let ok = apply_enchant(2, 3, 50, false, false).expect("safe enchant");
    assert_eq!(ok, EnchantOutcome { level: 3, broken: false });
    let blessed_fail = apply_enchant(4, 3, 50, false, true).expect("blessed fail");
    assert_eq!(blessed_fail, EnchantOutcome { level: 0, broken: false });
    let normal_break = apply_enchant(4, 3, 50, false, false).expect("normal break");
    assert_eq!(normal_break, EnchantOutcome { level: 0, broken: true });
}
