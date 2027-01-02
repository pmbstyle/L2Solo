//! WishProviders.admitGear for goods available at physical counters.
//! A real route contributes its fee and duration once. Each candidate has
//! one bid for one piece, with the seller's actual availability.
use super::*;
use l2_wish_core::{
    PathKind, TripRow, WishPath,
    admit::{AdmitCandidate, AdmitParams, ArenaDescriptor, admit_gear},
};

fn path(piece: &Piece, i: usize, hour: f64) -> WishPath {
    let price = piece.offer.price as f64;
    let units = piece.offer.available.max(0) as f64;
    WishPath {
        kind: PathKind::Buy,
        available: units > 0.,
        raw_available: units > 0.,
        executable: true,
        supported: units > 0.,
        quoted: true,
        repeatable: false,
        has_valuation: false,
        val_price: 0.,
        val_effort: 0.,
        val_hours: 0.,
        unit_price: price,
        unit_hours: 0.,
        stockless_unit_effort: price / hour,
        alloc_unit_effort: price / hour,
        product_count: 1.,
        per_command: 1,
        available_units: units,
        batch_limit: 1.,
        acquisition_order: 0.,
        success_probability: 1.,
        trip_index: i as i32,
        stockless_req_start: 0,
        stockless_req_len: 0,
        alloc_req_start: 0,
        alloc_req_len: 0,
        orig_path_index: 0,
    }
}

pub(super) fn select(
    terms: Terms,
    pieces: &[Piece],
    out: &mut Vec<Wish>,
) -> Result<(), &'static str> {
    let n = pieces.len();
    if n == 0 {
        return Ok(());
    }
    let mut nodes = Vec::with_capacity(n);
    let mut paths = Vec::with_capacity(n);
    let mut trips = Vec::with_capacity(n);
    let mut keys = Vec::with_capacity(n);
    let mut candidates = Vec::with_capacity(n);
    for (i, p) in pieces.iter().enumerate() {
        let price = p.offer.price as f64;
        nodes.push(ArenaDescriptor {
            is_item: true,
            invalid: false,
            path_start: i,
            path_len: 1,
            exit_or_price: p.exit,
        });
        paths.push(path(p, i, terms.hour));
        trips.push(TripRow {
            fees: p.fee as f64,
            hours: p.ms as f64 / 3_600_000.,
        });
        keys.push(i as i32);
        let required = p.priority > 0.;
        let rank = pieces.iter().filter(|other| other.key < p.key).count() as u32;
        candidates.push(AdmitCandidate {
            family_id: p.family,
            target_desc_idx: i,
            keys_start: i,
            keys_len: 1,
            key_lex_rank: rank,
            key_locale_rank: rank,
            first_weapon_grade: p.first,
            is_completion_key: false,
            invalid_node: false,
            has_node_price: true,
            has_null_horizon: false,
            stock_start: 0,
            stock_len: 0,
            node_price: price,
            value_hours: p.hours,
            progression_priority: p.priority,
            benefit_per_hour: if required {
                0.
            } else {
                p.hours / terms.horizon
            },
            not_before_hours: 0.,
            horizon_hours: if required {
                f64::INFINITY
            } else {
                terms.horizon
            },
            reserved: 0.,
        });
    }
    let result = admit_gear(
        &nodes,
        &paths,
        &[],
        &trips,
        n,
        &candidates,
        &keys,
        &[],
        &[],
        &[],
        AdmitParams {
            hour_adena: terms.hour,
            wallet: terms.wallet as f64,
            refill_reserve: terms.reserve as f64,
            has_stock_for: false,
            luxury: false,
            gear_roots_limit: 4,
            gear_rounds_limit: 4,
            max_nodes: 40,
        },
    )?;
    // A full suit competes with both torso and leg slots. A two-handed
    // weapon precludes a shield, irrespective of which family won first.
    let mut booked = 0u32;
    for witness in result.admitted {
        let p = &pieces[witness.cand_idx as usize];
        let slots = p.slots();
        if slots & booked != 0 {
            continue;
        }
        booked |= slots;
        let mut wish = Wish::new(
            p.key.clone(),
            p.offer.id,
            witness.price,
            witness.value_hours,
        );
        wish.progression_priority = p.priority;
        wish.resolved = witness.resolved;
        wish.supported = witness.supported;
        out.push(wish);
    }
    Ok(())
}
