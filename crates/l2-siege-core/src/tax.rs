//! Pure integer C4 castle shop tax and treasury distribution rules.
//!
//! Mirrors the pre-cutover L2Solo JS `Siege/CastleFinance.js` and
//! `Siege/CastleServices.js` tax path: the displayed buy-list price adds a
//! per-item floor tax, the purchase charge adds one aggregate floor tax, and
//! the tax is split between the selling castle and the Aden castle when Aden
//! has an owner. All arithmetic is integer Adena.

/// C4 signed 32-bit wire protocol Adena cap (`0x7fff_ffff`).
pub const MAX_ADENA: i64 = 2_147_483_647;
/// `CastleFinance.STARTING_TAX`; also the no-Strife tax ceiling.
pub const STARTING_TAX_PCT: i64 = 15;
/// `SevenSigns.taxLimit() = [15, 5, 25][strife()]` (none / Dusk / Dawn).
pub const TAX_LIMIT_BY_STRIFE: [i64; 3] = [15, 5, 25];
/// Castle id 5 is Aden in the C4 castle catalog.
pub const ADEN_CASTLE_ID: u32 = 5;
/// `castle_tax_income` keeps 24 * 60 one-minute buckets.
pub const TAX_INCOME_DAY_MINUTES: i64 = 24 * 60;
/// One `castle_tax_income` bucket is one wall-clock minute.
pub const TAX_INCOME_MINUTE_MS: i64 = 60_000;

/// Seven Signs Strife tax ceiling in percent: 15 when no cabal controls the
/// Strife seal, 5 for Dusk and 25 for Dawn (`SevenSigns.taxLimit`).
#[inline]
pub fn tax_limit_pct(strife: u8) -> i64 {
    match strife {
        1 => 5,
        2 => 25,
        _ => 15,
    }
}

/// Effective tax percentage: `min(max(tax, 0), max(tax_limit, 0))`.
/// Valid C4 data already stores `tax <= tax_limit`; the clamp keeps malformed
/// persisted or caller-supplied percentages from producing negative tax.
#[inline]
pub fn effective_tax_pct(tax_pct: i64, tax_limit_pct: i64) -> i64 {
    tax_pct.max(0).min(tax_limit_pct.max(0))
}

/// Tax on an already-effective percentage. Non-positive prices never produce
/// tax; the rate is bounded to 0..=100 so the result never exceeds the price.
#[inline]
pub fn tax_quote_at_rate(price: i64, rate_pct: i64) -> i64 {
    if price <= 0 {
        return 0;
    }
    let rate = rate_pct.clamp(0, 100);
    ((i128::from(price) * i128::from(rate)) / 100) as i64
}

/// `CastleFinance.taxQuote`: `floor(price * min(tax, taxLimit) / 100)`.
#[inline]
pub fn tax_quote(price: i64, tax_pct: i64, tax_limit_pct: i64) -> i64 {
    tax_quote_at_rate(price, effective_tax_pct(tax_pct, tax_limit_pct))
}

/// Displayed buy-list price using an already-effective rate.
#[inline]
pub fn display_price_at_rate(base_price: i64, rate_pct: i64) -> i64 {
    base_price.saturating_add(tax_quote_at_rate(base_price, rate_pct))
}

/// Aggregate taxed purchase charge: `subtotal + floor(subtotal * rate / 100)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PurchaseCharge {
    pub tax: i64,
    pub charge: i64,
}

/// Aggregate purchase charge with the C4/JS `MAX_ADENA` bound on both the
/// subtotal and the charge (`CastleServices.purchaseTaxedShop`).
#[inline]
pub fn purchase_charge(subtotal: i64, tax_pct: i64, tax_limit_pct: i64) -> Option<PurchaseCharge> {
    if !(0..=MAX_ADENA).contains(&subtotal) {
        return None;
    }
    let tax = tax_quote(subtotal, tax_pct, tax_limit_pct);
    let charge = subtotal.checked_add(tax)?;
    if charge > MAX_ADENA {
        return None;
    }
    Some(PurchaseCharge { tax, charge })
}

/// Credits `amount` into a castle treasury capped at `MAX_ADENA`.
/// Returns `(new_treasury, credited)`; `None` when nothing is credited (the
/// JS `credit` helper returns false and leaves the treasury unchanged).
#[inline]
pub fn credit_treasury(current: i64, amount: i64) -> Option<(i64, i64)> {
    if !(0..=MAX_ADENA).contains(&current) || amount < 0 {
        return None;
    }
    let credited = amount.min(MAX_ADENA - current);
    if credited <= 0 {
        return None;
    }
    Some((current + credited, credited))
}

/// Snapshot of the castle shop tax quote taken when the buy list is opened.
/// `rate` is the effective percentage (`min(tax, taxLimit)`), equal to
/// `CastleServices.shopTaxes(...).rate = taxQuote(siege, 100)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShopTaxQuote {
    pub castle_id: u32,
    pub owner_clan_id: i64,
    pub rate: i64,
}

/// Computes the current shop tax quote from a castle territory. A quote exists
/// only when the castle has a real owner and a non-zero effective tax rate,
/// matching `CastleServices.shopTaxes` returning null for ownerless/no-tax
/// castles.
#[inline]
pub fn shop_tax_quote(
    castle_id: u32,
    owner_clan_id: Option<i64>,
    tax_pct: i64,
    tax_limit_pct: i64,
) -> Option<ShopTaxQuote> {
    let owner = owner_clan_id?;
    if owner <= 0 {
        return None;
    }
    let rate = effective_tax_pct(tax_pct, tax_limit_pct);
    if rate <= 0 {
        return None;
    }
    Some(ShopTaxQuote {
        castle_id,
        owner_clan_id: owner,
        rate,
    })
}

/// Quote invalidation predicate: an open buy list is stale when the current
/// quote differs from the snapshot. `CastleServices.purchaseTaxedShop` rejects
/// owner changes and effective-rate changes, and the untaxed path rejects a
/// shop that has become taxed.
#[inline]
pub fn quote_changed(previous: Option<&ShopTaxQuote>, current: Option<&ShopTaxQuote>) -> bool {
    previous != current
}

/// Castle finance snapshot needed for a tax distribution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CastleFinance {
    pub castle_id: u32,
    pub owner_clan_id: Option<i64>,
    pub tax_pct: i64,
    pub treasury: i64,
}

/// Result of distributing `tax` Adena into castle treasuries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaxDistribution {
    /// Tax redirected to Aden (`0` unless another owned castle is selling).
    pub tribute: i64,
    /// Amount credited to the selling castle's treasury (after tribute/cap).
    pub seller_credit: i64,
    /// New selling-castle treasury.
    pub seller_treasury: i64,
    /// Amount credited to Aden's treasury (after cap); `0` when no tribute.
    pub aden_credit: i64,
    /// New Aden treasury (`0` when no Aden snapshot was supplied).
    pub aden_treasury: i64,
}

/// Distributes `tax` Adena into castle treasuries using the C4 residence
/// tax-complement (`sysget_rate`) and parent tribute schedule (`tribute_rate`):
/// `gross = trunc(tax * max(0, 100 - sysget_rate) / 100)`. When the selling
/// castle has a parent castle in `C4_CASTLE_TAX_SCHEDULES` and the supplied
/// parent snapshot matches that parent castle and has an owner,
/// `tribute = trunc(gross * tribute_rate / 100)` is routed to the parent
/// treasury and the seller keeps `gross - tribute`. Does not use the parent
/// castle's `tax_pct` or `tax_limit_pct` (the latter is validated non-negative).
/// Each treasury is capped independently at `MAX_ADENA`; capped excess is not
/// redirected. Returns `None` for malformed negative/over-cap inputs.
pub fn distribute_tax(
    seller: CastleFinance,
    aden: Option<CastleFinance>,
    tax_limit_pct: i64,
    tax: i64,
) -> Option<TaxDistribution> {
    if !(0..=MAX_ADENA).contains(&seller.treasury)
        || !(0..=MAX_ADENA).contains(&tax)
        || tax_limit_pct < 0
    {
        return None;
    }
    if let Some(a) = aden {
        if !(0..=MAX_ADENA).contains(&a.treasury) {
            return None;
        }
    }
    let parent_owned = aden.is_some_and(|a| {
        a.castle_id != seller.castle_id
            && a.owner_clan_id.is_some_and(|owner| owner > 0)
            && castle_tax_schedule(seller.castle_id)
                .is_some_and(|s| s.parent_castle_id == a.castle_id)
    });
    let split = match compute_castle_tax_report(seller.castle_id, tax, parent_owned) {
        Some(s) => s,
        None => residence_reporter_split(tax, 0, 0, 0),
    };
    let tribute = split.parent_tribute;
    let seller_share = split.child_temporary_income;
    let (seller_treasury, seller_credit) = match credit_treasury(seller.treasury, seller_share) {
        Some((treasury, credited)) => (treasury, credited),
        None => (seller.treasury, 0),
    };
    let aden_initial = aden.map(|a| a.treasury).unwrap_or(0);
    let (aden_treasury, aden_credit) = if tribute > 0 {
        match credit_treasury(aden_initial, tribute) {
            Some((treasury, credited)) => (treasury, credited),
            None => (aden_initial, 0),
        }
    } else {
        (aden_initial, 0)
    };
    Some(TaxDistribution {
        tribute,
        seller_credit,
        seller_treasury,
        aden_credit,
        aden_treasury,
    })
}

/// Residence tax reporter split (`shop.castle_tax`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResidenceReporterSplit {
    pub gross: i64,
    pub parent_tribute: i64,
    pub child_temporary_income: i64,
    pub parent_income: i64,
    pub reported_to_parent: bool,
}

/// Splits tax income using the C4 residence tax-complement and parent tribute rates:
/// `gross = floor(n_tax * (100 - complement) / 100)`. When `parent_id > 0`,
/// `parent_tribute = floor(gross * tribute_rate / 100)` is reported to the parent.
#[inline]
pub fn residence_reporter_split(
    n_tax: i64,
    residence_tax_complement: i64,
    parent_id: i64,
    tribute_rate: i64,
) -> ResidenceReporterSplit {
    let complement = residence_tax_complement.clamp(0, 100);
    let trib_rate = tribute_rate.clamp(0, 100);
    let safe_tax = n_tax.max(0);
    let gross = ((i128::from(safe_tax) * i128::from(100 - complement)) / 100) as i64;
    if parent_id > 0 {
        let parent_tribute = ((i128::from(gross) * i128::from(trib_rate)) / 100) as i64;
        ResidenceReporterSplit {
            gross,
            parent_tribute,
            child_temporary_income: gross - parent_tribute,
            parent_income: parent_tribute,
            reported_to_parent: true,
        }
    } else {
        ResidenceReporterSplit {
            gross,
            parent_tribute: 0,
            child_temporary_income: gross,
            parent_income: 0,
            reported_to_parent: false,
        }
    }
}

/// C4 residence tax-complement and parent tribute rate per castle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CastleTaxSchedule {
    pub castle_id: u32,
    pub sysget_rate: i64,
    pub parent_castle_id: u32,
    pub tribute_rate: i64,
}

/// Canonical C4 (7 castles) tax-complement and Aden tribute schedule.
/// Matches `shop.castle_tax` (`residence-tax-complement-audit`).
pub const C4_CASTLE_TAX_SCHEDULES: &[CastleTaxSchedule] = &[
    CastleTaxSchedule { castle_id: 1, sysget_rate: 40, parent_castle_id: ADEN_CASTLE_ID, tribute_rate: 25 },
    CastleTaxSchedule { castle_id: 2, sysget_rate: 40, parent_castle_id: ADEN_CASTLE_ID, tribute_rate: 25 },
    CastleTaxSchedule { castle_id: 3, sysget_rate: 75, parent_castle_id: ADEN_CASTLE_ID, tribute_rate: 50 },
    CastleTaxSchedule { castle_id: 4, sysget_rate: 40, parent_castle_id: ADEN_CASTLE_ID, tribute_rate: 25 },
    CastleTaxSchedule { castle_id: 5, sysget_rate: 40, parent_castle_id: 0, tribute_rate: 0 },
    CastleTaxSchedule { castle_id: 6, sysget_rate: 0,  parent_castle_id: ADEN_CASTLE_ID, tribute_rate: 25 },
    CastleTaxSchedule { castle_id: 7, sysget_rate: 40, parent_castle_id: ADEN_CASTLE_ID, tribute_rate: 25 },
];

/// Returns the C4 tax-complement/tribute schedule for `castle_id` (1..=7).
#[inline]
pub fn castle_tax_schedule(castle_id: u32) -> Option<CastleTaxSchedule> {
    C4_CASTLE_TAX_SCHEDULES
        .iter()
        .copied()
        .find(|s| s.castle_id == castle_id)
}

/// Computes the C4 residence tax reporter split for `castle_id` using its
/// `sysget_rate` complement and parent Aden tribute (only when `parent_owned`).
#[inline]
pub fn compute_castle_tax_report(
    castle_id: u32,
    n_tax: i64,
    parent_owned: bool,
) -> Option<ResidenceReporterSplit> {
    let sched = castle_tax_schedule(castle_id)?;
    let parent_id = if parent_owned {
        i64::from(sched.parent_castle_id)
    } else {
        0
    };
    Some(residence_reporter_split(
        n_tax,
        sched.sysget_rate,
        parent_id,
        sched.tribute_rate,
    ))
}

/// `castle_tax_income` bucket minute (`Math.floor(now / 60000)`).
#[inline]
pub fn tax_income_minute(now_ms: i64) -> i64 {
    now_ms.div_euclid(TAX_INCOME_MINUTE_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seller(treasury: i64) -> CastleFinance {
        CastleFinance {
            castle_id: 1,
            owner_clan_id: Some(10),
            tax_pct: 15,
            treasury,
        }
    }

    fn aden(owner: Option<i64>, tax_pct: i64, treasury: i64) -> CastleFinance {
        CastleFinance {
            castle_id: ADEN_CASTLE_ID,
            owner_clan_id: owner,
            tax_pct,
            treasury,
        }
    }

    #[test]
    fn tax_limits_match_seven_signs_strife() {
        assert_eq!(tax_limit_pct(0), 15);
        assert_eq!(tax_limit_pct(1), 5);
        assert_eq!(tax_limit_pct(2), 25);
        assert_eq!(STARTING_TAX_PCT, 15);
    }

    #[test]
    fn tax_quote_matches_js_floor_cases() {
        assert_eq!(tax_quote(0, 15, 15), 0);
        assert_eq!(tax_quote(1, 15, 15), 0);
        assert_eq!(tax_quote(33, 15, 15), 4);
        assert_eq!(tax_quote(100, 15, 15), 15);
        assert_eq!(tax_quote(163_202, 15, 15), 24_480);
        assert_eq!(tax_quote(100, 0, 15), 0);
        assert_eq!(tax_quote(100, 20, 15), 15);
        assert_eq!(tax_quote(100, 20, 5), 5);
        assert_eq!(tax_quote(100, 20, 25), 20);
        assert_eq!(tax_quote(-10, 15, 15), 0);
    }

    #[test]
    fn display_tax_is_per_item_while_charge_tax_is_aggregate() {
        // Two 33-Adena items at 15%: displayed 37 + 37 = 74, charged 66 + floor(9.9) = 75.
        assert_eq!(display_price_at_rate(33, effective_tax_pct(15, 15)), 37);
        let display_sum = display_price_at_rate(33, effective_tax_pct(15, 15)) * 2;
        let charge = purchase_charge(66, 15, 15).unwrap();
        assert_eq!(display_sum, 74);
        assert_eq!(charge, PurchaseCharge { tax: 9, charge: 75 });
        assert_ne!(display_sum, charge.charge);
    }

    #[test]
    fn purchase_charge_respects_adena_cap() {
        assert_eq!(
            purchase_charge(MAX_ADENA, 0, 15),
            Some(PurchaseCharge {
                tax: 0,
                charge: MAX_ADENA
            })
        );
        // Any positive tax over the Adena cap is refused rather than wrapping.
        assert_eq!(purchase_charge(MAX_ADENA, 15, 15), None);
        assert_eq!(purchase_charge(-1, 15, 15), None);
        // Largest subtotal whose subtotal + floor(subtotal * 15 / 100) fits i32::MAX.
        let ceiling = 1_867_377_085;
        assert_eq!(
            purchase_charge(ceiling, 15, 15),
            Some(PurchaseCharge {
                tax: 280_106_562,
                charge: MAX_ADENA
            })
        );
        assert_eq!(purchase_charge(ceiling + 1, 15, 15), None);
    }

    #[test]
    fn shop_quote_exists_only_for_owned_nonzero_tax() {
        assert_eq!(shop_tax_quote(1, None, 15, 15), None);
        assert_eq!(shop_tax_quote(1, Some(0), 15, 15), None);
        assert_eq!(shop_tax_quote(1, Some(10), 0, 15), None);
        let quote = ShopTaxQuote {
            castle_id: 1,
            owner_clan_id: 10,
            rate: 15,
        };
        assert_eq!(shop_tax_quote(1, Some(10), 15, 15), Some(quote));
        assert_eq!(shop_tax_quote(1, Some(10), 20, 15), Some(quote));
        assert_eq!(
            shop_tax_quote(1, Some(10), 20, 5),
            Some(ShopTaxQuote {
                castle_id: 1,
                owner_clan_id: 10,
                rate: 5
            })
        );
    }

    #[test]
    fn quote_invalidation_covers_owner_rate_and_tax_appearance() {
        let quote = shop_tax_quote(1, Some(10), 15, 15).unwrap();
        assert!(!quote_changed(Some(&quote), Some(&quote)));
        let other_owner = shop_tax_quote(1, Some(11), 15, 15).unwrap();
        assert!(quote_changed(Some(&quote), Some(&other_owner)));
        let other_rate = shop_tax_quote(1, Some(10), 5, 15).unwrap();
        assert!(quote_changed(Some(&quote), Some(&other_rate)));
        assert!(quote_changed(Some(&quote), None));
        assert!(quote_changed(None, Some(&quote)));
        assert!(!quote_changed(None, None));
    }

    #[test]
    fn distribute_tax_uses_c4_sysget_and_tribute_rates_and_caps() {
        // Gludio (sysget 40%, tribute 25% -> Aden). No Aden owner: gross = trunc(75 * 60 / 100) = 45.
        assert_eq!(
            distribute_tax(seller(0), Some(aden(None, 15, 0)), 15, 75),
            Some(TaxDistribution {
                tribute: 0,
                seller_credit: 45,
                seller_treasury: 45,
                aden_credit: 0,
                aden_treasury: 0
            })
        );
        // Aden owned: tribute = trunc(45 * 25 / 100) = 11 regardless of Aden's tax_pct (5 vs 25).
        let expected_gludio = Some(TaxDistribution {
            tribute: 11,
            seller_credit: 34,
            seller_treasury: 34,
            aden_credit: 11,
            aden_treasury: 11,
        });
        assert_eq!(
            distribute_tax(seller(0), Some(aden(Some(20), 5, 0)), 15, 75),
            expected_gludio
        );
        assert_eq!(
            distribute_tax(seller(0), Some(aden(Some(20), 25, 0)), 25, 75),
            expected_gludio
        );
        // Aden itself selling (sysget 40%, parent 0): gross = 45, no tribute.
        let aden_seller = CastleFinance {
            castle_id: ADEN_CASTLE_ID,
            owner_clan_id: Some(20),
            tax_pct: 5,
            treasury: 0,
        };
        assert_eq!(
            distribute_tax(aden_seller, Some(aden_seller), 15, 75),
            Some(TaxDistribution {
                tribute: 0,
                seller_credit: 45,
                seller_treasury: 45,
                aden_credit: 0,
                aden_treasury: 0
            })
        );
        // Giran (sysget 75%, tribute 50% -> Aden): tax 1000 -> gross 250, tribute 125, seller 125.
        let giran = CastleFinance {
            castle_id: 3,
            owner_clan_id: Some(10),
            tax_pct: 15,
            treasury: 0,
        };
        assert_eq!(
            distribute_tax(giran, Some(aden(Some(20), 5, 0)), 15, 1000),
            Some(TaxDistribution {
                tribute: 125,
                seller_credit: 125,
                seller_treasury: 125,
                aden_credit: 125,
                aden_treasury: 125
            })
        );
        // Innadril (sysget 0%, tribute 25% -> Aden): tax 900 -> gross 900, tribute 225, seller 675.
        let innadril = CastleFinance {
            castle_id: 6,
            owner_clan_id: Some(10),
            tax_pct: 15,
            treasury: 0,
        };
        assert_eq!(
            distribute_tax(innadril, Some(aden(Some(20), 5, 0)), 15, 900),
            Some(TaxDistribution {
                tribute: 225,
                seller_credit: 675,
                seller_treasury: 675,
                aden_credit: 225,
                aden_treasury: 225
            })
        );
        // Selling treasury caps the credit; the excess is not redirected.
        assert_eq!(
            distribute_tax(seller(MAX_ADENA - 5), Some(aden(Some(20), 5, 0)), 15, 75),
            Some(TaxDistribution {
                tribute: 11,
                seller_credit: 5,
                seller_treasury: MAX_ADENA,
                aden_credit: 11,
                aden_treasury: 11
            })
        );
        // Aden treasury caps only the Aden credit; the seller still keeps 34.
        assert_eq!(
            distribute_tax(seller(0), Some(aden(Some(20), 5, MAX_ADENA - 1)), 15, 75),
            Some(TaxDistribution {
                tribute: 11,
                seller_credit: 34,
                seller_treasury: 34,
                aden_credit: 1,
                aden_treasury: MAX_ADENA
            })
        );
        // Both at cap: nothing credited, purchase charge still applies.
        assert_eq!(
            distribute_tax(
                seller(MAX_ADENA),
                Some(aden(Some(20), 5, MAX_ADENA)),
                15,
                75
            ),
            Some(TaxDistribution {
                tribute: 11,
                seller_credit: 0,
                seller_treasury: MAX_ADENA,
                aden_credit: 0,
                aden_treasury: MAX_ADENA
            })
        );
        // Zero tax or sysget-absorbed tiny tax credits nothing.
        assert_eq!(
            distribute_tax(seller(10), Some(aden(Some(20), 5, 0)), 15, 0),
            Some(TaxDistribution {
                tribute: 0,
                seller_credit: 0,
                seller_treasury: 10,
                aden_credit: 0,
                aden_treasury: 0
            })
        );
        assert_eq!(
            distribute_tax(giran, Some(aden(Some(20), 5, 0)), 15, 1),
            Some(TaxDistribution {
                tribute: 0,
                seller_credit: 0,
                seller_treasury: 0,
                aden_credit: 0,
                aden_treasury: 0
            })
        );
        // Every C4 castle's distribution matches compute_castle_tax_report identically.
        for cid in 1..=7 {
            let s = CastleFinance { castle_id: cid, owner_clan_id: Some(10), tax_pct: 15, treasury: 0 };
            let rep_owned = compute_castle_tax_report(cid, 1001, true).unwrap();
            let dist_owned = distribute_tax(s, Some(aden(Some(20), 3, 0)), 15, 1001).unwrap();
            assert_eq!(dist_owned.seller_credit, rep_owned.child_temporary_income);
            assert_eq!(dist_owned.tribute, rep_owned.parent_tribute);
            let rep_unowned = compute_castle_tax_report(cid, 1001, false).unwrap();
            let dist_unowned = distribute_tax(s, Some(aden(None, 3, 0)), 15, 1001).unwrap();
            assert_eq!(dist_unowned.seller_credit, rep_unowned.child_temporary_income);
            assert_eq!(dist_unowned.tribute, rep_unowned.parent_tribute);
        }
        // Negative control: wrong parent castle id does not receive tribute.
        assert_eq!(
            distribute_tax(
                seller(0),
                Some(CastleFinance {
                    castle_id: 2,
                    owner_clan_id: Some(20),
                    tax_pct: 15,
                    treasury: 0,
                }),
                15,
                1000
            ),
            Some(TaxDistribution {
                tribute: 0,
                seller_credit: 600,
                seller_treasury: 600,
                aden_credit: 0,
                aden_treasury: 0
            })
        );
    }

    #[test]
    fn distribute_tax_rejects_malformed_inputs() {
        assert_eq!(distribute_tax(seller(-1), None, 15, 10), None);
        assert_eq!(distribute_tax(seller(MAX_ADENA + 1), None, 15, 10), None);
        assert_eq!(distribute_tax(seller(0), None, 15, -1), None);
        assert_eq!(
            distribute_tax(seller(0), Some(aden(Some(20), 5, -1)), 15, 10),
            None
        );
    }

    #[test]
    fn tax_income_minute_is_floor_minute_bucket() {
        assert_eq!(tax_income_minute(0), 0);
        assert_eq!(tax_income_minute(59_999), 0);
        assert_eq!(tax_income_minute(60_000), 1);
        assert_eq!(tax_income_minute(60_001), 1);
    }

    #[test]
    fn castle_tax_report_covers_all_seven_c4_castles_and_unowned_parent() {
        assert_eq!(C4_CASTLE_TAX_SCHEDULES.len(), 7);
        assert!(castle_tax_schedule(8).is_none());
        let giran_owned = compute_castle_tax_report(3, 1000, true).unwrap();
        assert_eq!((giran_owned.gross, giran_owned.parent_tribute, giran_owned.child_temporary_income, giran_owned.reported_to_parent), (250, 125, 125, true));
        let giran_unowned = compute_castle_tax_report(3, 1000, false).unwrap();
        assert_eq!((giran_unowned.gross, giran_unowned.parent_tribute, giran_unowned.child_temporary_income, giran_unowned.reported_to_parent), (250, 0, 250, false));
        let gludio_owned = compute_castle_tax_report(1, 1000, true).unwrap();
        assert_eq!((gludio_owned.gross, gludio_owned.parent_tribute, gludio_owned.child_temporary_income), (600, 150, 450));
        let dion = compute_castle_tax_report(2, 1000, true).unwrap();
        assert_eq!((dion.gross, dion.parent_tribute, dion.child_temporary_income), (600, 150, 450));
        let oren = compute_castle_tax_report(4, 1000, true).unwrap();
        assert_eq!((oren.gross, oren.parent_tribute, oren.child_temporary_income), (600, 150, 450));
        let aden = compute_castle_tax_report(5, 1000, true).unwrap();
        assert_eq!((aden.gross, aden.parent_tribute, aden.child_temporary_income, aden.reported_to_parent), (600, 0, 600, false));
        let innadril = compute_castle_tax_report(6, 900, true).unwrap();
        assert_eq!((innadril.gross, innadril.parent_tribute, innadril.child_temporary_income), (900, 225, 675));
        let goddard = compute_castle_tax_report(7, 1000, true).unwrap();
        assert_eq!((goddard.gross, goddard.parent_tribute, goddard.child_temporary_income), (600, 150, 450));
        assert_eq!(compute_castle_tax_report(8, 1000, true), None);
    }
}
