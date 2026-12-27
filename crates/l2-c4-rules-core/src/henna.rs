//! Pure Chronicle 4 Henna (Symbol / Tattoo) rules.
//!
//! Reuses Aeneas-verified [`crate::henna_slots_for_lineage_len`] and
//! [`crate::henna_cancel_fee`] for slot counts and cancellation fee calculation.

use crate::{henna_cancel_fee, henna_slots_for_lineage_len};

pub const HENNA_MAX_SLOTS: usize = 3;
pub const HENNA_STAT_CAP: i32 = 5;
pub const HENNA_MIN_FINAL_BASE_STAT: i32 = 1;
pub const HENNA_EQUIP_DYE_COUNT: i32 = 10;
pub const HENNA_REMOVE_REFUND_DYE_COUNT: i32 = 5;
pub const HENNA_REMOVE_FEE_DIVISOR: i64 = 5;

/// Static definition of one C4 Henna symbol (`data/Henna/c4-henna.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HennaSymbol {
    pub symbol_id: i32,
    pub dye_item_id: i32,
    pub price: i64,
    pub stat_int: i32,
    pub stat_str: i32,
    pub stat_con: i32,
    pub stat_men: i32,
    pub stat_dex: i32,
    pub stat_wit: i32,
}

/// Summed Henna stat deltas across equipped symbols (positive capped at `+5`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HennaStatTotals {
    pub int: i32,
    pub str_: i32,
    pub con: i32,
    pub men: i32,
    pub dex: i32,
    pub wit: i32,
}

/// Character base stats before Henna modifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BaseStats {
    pub int: i32,
    pub str_: i32,
    pub con: i32,
    pub men: i32,
    pub dex: i32,
    pub wit: i32,
}

/// Calculated fee and dye refund when removing an equipped Henna symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HennaRemoveResult {
    pub cancel_fee: i64,
    pub refund_item_id: i32,
    pub refund_count: i32,
}

/// Validation failure returned by Henna equip/remove rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HennaError {
    SlotsFull,
    ClassNotAllowed,
    InsufficientDyes,
    InsufficientAdena,
    BaseStatBelowMinimum,
    NotEquipped,
}

/// Max Henna slots allowed for a class tier (`0` = starter, `1` = 1st transfer, `2+` = 2nd/3rd).
#[inline]
pub fn henna_max_slots_for_class_tier(class_tier: u8) -> usize {
    let lineage_len = u32::from(class_tier).saturating_add(1);
    usize::from(henna_slots_for_lineage_len(lineage_len))
}

/// Computes cumulative Henna stat bonuses across `equipped`.
/// Positive totals are capped at [`HENNA_STAT_CAP`] (`+5`); negative totals are uncapped.
#[inline]
pub fn compute_henna_stat_bonuses(equipped: &[&HennaSymbol]) -> HennaStatTotals {
    let mut totals = HennaStatTotals::default();
    for s in equipped {
        totals.int = totals.int.saturating_add(s.stat_int);
        totals.str_ = totals.str_.saturating_add(s.stat_str);
        totals.con = totals.con.saturating_add(s.stat_con);
        totals.men = totals.men.saturating_add(s.stat_men);
        totals.dex = totals.dex.saturating_add(s.stat_dex);
        totals.wit = totals.wit.saturating_add(s.stat_wit);
    }
    totals.int = totals.int.min(HENNA_STAT_CAP);
    totals.str_ = totals.str_.min(HENNA_STAT_CAP);
    totals.con = totals.con.min(HENNA_STAT_CAP);
    totals.men = totals.men.min(HENNA_STAT_CAP);
    totals.dex = totals.dex.min(HENNA_STAT_CAP);
    totals.wit = totals.wit.min(HENNA_STAT_CAP);
    totals
}

/// Validates equipping `symbol` against class tree, slot cap, dye/adena cost,
/// and the C4 minimum base stat floor (`>= 1`).
pub fn validate_henna_equip(
    symbol: &HennaSymbol,
    equipped: &[&HennaSymbol],
    max_slots: usize,
    class_allowed: bool,
    base_stats: BaseStats,
    dye_count: i64,
    adena: i64,
) -> Result<HennaStatTotals, HennaError> {
    if !class_allowed {
        return Err(HennaError::ClassNotAllowed);
    }
    if equipped.len() >= max_slots.min(HENNA_MAX_SLOTS) {
        return Err(HennaError::SlotsFull);
    }
    if dye_count < i64::from(HENNA_EQUIP_DYE_COUNT) {
        return Err(HennaError::InsufficientDyes);
    }
    if adena < symbol.price {
        return Err(HennaError::InsufficientAdena);
    }
    let mut next: Vec<&HennaSymbol> = Vec::with_capacity(equipped.len() + 1);
    next.extend_from_slice(equipped);
    next.push(symbol);
    let totals = compute_henna_stat_bonuses(&next);
    let above_min = base_stats.int.saturating_add(totals.int) >= HENNA_MIN_FINAL_BASE_STAT
        && base_stats.str_.saturating_add(totals.str_) >= HENNA_MIN_FINAL_BASE_STAT
        && base_stats.con.saturating_add(totals.con) >= HENNA_MIN_FINAL_BASE_STAT
        && base_stats.men.saturating_add(totals.men) >= HENNA_MIN_FINAL_BASE_STAT
        && base_stats.dex.saturating_add(totals.dex) >= HENNA_MIN_FINAL_BASE_STAT
        && base_stats.wit.saturating_add(totals.wit) >= HENNA_MIN_FINAL_BASE_STAT;
    if !above_min {
        return Err(HennaError::BaseStatBelowMinimum);
    }
    Ok(totals)
}

/// Validates and computes removal fee (`price / 5`) and refund (`5` dyes).
pub fn compute_henna_remove(symbol: &HennaSymbol, adena: i64) -> Result<HennaRemoveResult, HennaError> {
    let fee_u64 = if symbol.price > 0 {
        henna_cancel_fee(symbol.price as u64)
    } else {
        0
    };
    let cancel_fee = fee_u64.min(i64::MAX as u64) as i64;
    if adena < cancel_fee {
        return Err(HennaError::InsufficientAdena);
    }
    Ok(HennaRemoveResult {
        cancel_fee,
        refund_item_id: symbol.dye_item_id,
        refund_count: HENNA_REMOVE_REFUND_DYE_COUNT,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sym(id: i32, dye: i32, price: i64, str_: i32, con: i32, dex: i32, int: i32, wit: i32, men: i32) -> HennaSymbol {
        HennaSymbol {
            symbol_id: id,
            dye_item_id: dye,
            price,
            stat_int: int,
            stat_str: str_,
            stat_con: con,
            stat_men: men,
            stat_dex: dex,
            stat_wit: wit,
        }
    }

    fn base() -> BaseStats {
        BaseStats {
            int: 20,
            str_: 40,
            con: 43,
            men: 25,
            dex: 30,
            wit: 11,
        }
    }

    #[test]
    fn class_tier_slot_limits_match_c4() {
        assert_eq!(henna_max_slots_for_class_tier(0), 0);
        assert_eq!(henna_max_slots_for_class_tier(1), 2);
        assert_eq!(henna_max_slots_for_class_tier(2), 3);
        assert_eq!(henna_max_slots_for_class_tier(3), 3);
    }

    #[test]
    fn positive_cap_is_5_and_negatives_stay_uncapped() {
        let s1 = sym(169, 4613, 628_000, 4, -4, 0, 0, 0, 0);
        let s2 = sym(170, 4614, 628_000, 4, 0, -4, 0, 0, 0);
        let s3 = sym(171, 4615, 628_000, 0, -4, 4, 5, 5, 5);
        let s4 = sym(172, 4616, 628_000, 0, 0, 4, 2, 2, 2);
        let totals = compute_henna_stat_bonuses(&[&s1, &s2, &s3, &s4]);
        assert_eq!(totals.str_, 5);
        assert_eq!(totals.con, -8);
        assert_eq!(totals.dex, 4);
        assert_eq!(totals.int, 5);
        assert_eq!(totals.wit, 5);
        assert_eq!(totals.men, 5);
    }

    #[test]
    fn validate_equip_checks_all_guards() {
        let s1 = sym(169, 4613, 628_000, 4, -4, 0, 0, 0, 0);
        let s2 = sym(170, 4614, 628_000, 4, 0, -4, 0, 0, 0);
        let s3 = sym(162, 4606, 387_000, 0, -3, 3, 0, 0, 0);

        assert_eq!(
            validate_henna_equip(&s1, &[], 3, false, base(), 10, 628_000),
            Err(HennaError::ClassNotAllowed)
        );
        assert_eq!(
            validate_henna_equip(&s1, &[&s1, &s2, &s3], 3, true, base(), 10, 628_000),
            Err(HennaError::SlotsFull)
        );
        assert_eq!(
            validate_henna_equip(&s1, &[&s1, &s2], 2, true, base(), 10, 628_000),
            Err(HennaError::SlotsFull)
        );
        assert_eq!(
            validate_henna_equip(&s1, &[], 3, true, base(), 9, 628_000),
            Err(HennaError::InsufficientDyes)
        );
        assert_eq!(
            validate_henna_equip(&s1, &[], 3, true, base(), 10, 627_999),
            Err(HennaError::InsufficientAdena)
        );
        // Base stat hitting 0 is rejected; hitting 1 is allowed.
        let mut low_con = base();
        low_con.con = 4;
        assert_eq!(
            validate_henna_equip(&s1, &[], 3, true, low_con, 10, 628_000),
            Err(HennaError::BaseStatBelowMinimum)
        );
        low_con.con = 5;
        assert!(validate_henna_equip(&s1, &[], 3, true, low_con, 10, 628_000).is_ok());
        // Verify each of the other 5 stats hits the minimum guard.
        for field in 0..5 {
            let (mut b, s) = (base(), match field {
                0 => { let x = sym(1, 1, 100, 0, 0, 0, -5, 0, 0); x }
                1 => { let x = sym(1, 1, 100, -5, 0, 0, 0, 0, 0); x }
                2 => { let x = sym(1, 1, 100, 0, 0, 0, 0, 0, -5); x }
                3 => { let x = sym(1, 1, 100, 0, 0, -5, 0, 0, 0); x }
                _ => { let x = sym(1, 1, 100, 0, 0, 0, 0, -5, 0); x }
            });
            match field {
                0 => b.int = 5,
                1 => b.str_ = 5,
                2 => b.men = 5,
                3 => b.dex = 5,
                _ => b.wit = 5,
            }
            assert_eq!(
                validate_henna_equip(&s, &[], 3, true, b, 10, 100),
                Err(HennaError::BaseStatBelowMinimum)
            );
        }
        // Valid 2nd equip caps STR at +5.
        let res = validate_henna_equip(&s2, &[&s1], 3, true, base(), 10, 628_000).unwrap();
        assert_eq!(res.str_, 5);
        assert_eq!(res.con, -4);
        assert_eq!(res.dex, -4);
    }

    #[test]
    fn compute_remove_charges_one_fifth_and_refunds_5_dyes() {
        let s = sym(169, 4613, 628_000, 4, -4, 0, 0, 0, 0);
        assert_eq!(
            compute_henna_remove(&s, 125_599),
            Err(HennaError::InsufficientAdena)
        );
        let ok = compute_henna_remove(&s, 125_600).unwrap();
        assert_eq!(
            ok,
            HennaRemoveResult {
                cancel_fee: 125_600,
                refund_item_id: 4613,
                refund_count: 5,
            }
        );
        let free = sym(1, 4445, 0, 1, -3, 0, 0, 0, 0);
        assert_eq!(compute_henna_remove(&free, 0).unwrap().cancel_fee, 0);
        let neg = sym(1, 4445, -100, 1, -3, 0, 0, 0, 0);
        assert_eq!(compute_henna_remove(&neg, 0).unwrap().cancel_fee, 0);
    }
}
