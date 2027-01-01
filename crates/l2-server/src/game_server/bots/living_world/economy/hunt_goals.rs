//! Direct hunting is an alternative to a missing or unfunded purchase.
//! The shop, the crafting desk and this path all use the same paperdoll.
use super::*;
use l2_bot_ai_core::gear_planner as policy;

#[derive(Clone, Copy)]
pub(in crate::game_server::bots::living_world) struct Target {
    pub id: u32,
    pub slot: i32,
    pub score: f64,
    pub current: f64,
    pub price: f64,
}

pub(in crate::game_server::bots::living_world) fn still_improves(
    w: &LoadedWorldData,
    b: &BotState,
    item: u32,
) -> bool {
    gear::Fitting::new(w, b)
        .and_then(|f| f.comparison(item))
        .is_some()
}

pub(in crate::game_server::bots::living_world) fn shortlist(
    l: &LivingWorld,
    w: &LoadedWorldData,
    b: &BotState,
    excluded: &[f64],
) -> Vec<Target> {
    let Some(fit) = gear::Fitting::new(w, b) else {
        return vec![];
    };
    let cap = fit.acquisition_cap();
    let Some(&rank) = policy::GRADES.get(cap as usize) else {
        return vec![];
    };
    let class = Some(b.class_id as f64);
    let owned = b
        .profile
        .as_ref()
        .expect("bot profile was loaded")
        .kit
        .items
        .iter()
        .filter(|r| r.amount > 0)
        .filter_map(|r| gear_item(w, r.self_id))
        .collect::<Vec<_>>();
    let amounts = owned.iter().map(|r| (r.self_id, 1.)).collect::<Vec<_>>();
    let two_handed = b
        .profile
        .as_ref()
        .expect("bot profile was loaded")
        .kit
        .items
        .iter()
        .any(|r| r.equipped && r.slot == 14 && r.amount > 0);
    let mut items = Vec::new();
    for row in l
        .sources
        .equipment(b.level, cap as usize, b.spoiler(w).is_some())
    {
        if !policy::suitable_item(row, &b.role, class, rank, two_handed) {
            continue;
        }
        let Some((priority, _)) = fit.comparison(row.self_id as u32) else {
            continue;
        };
        let missing_paired_slot = if priority > 0. && matches!(row.slot, 1 | 2 | 4 | 5) && cap >= 2
        {
            row.slot
        } else {
            0
        };
        items.push(policy::PreferredItemIn {
            index: items.len(),
            item: row.clone(),
            slot: row.slot,
            priority: priority as i32,
            market_only: false,
            has_source: true,
            has_market_offer: false,
            missing_paired_slot,
            has_equipped_wish_slot: false,
        });
    }
    let rows = policy::filter_preferred_candidates(
        &[],
        &items,
        &owned,
        &amounts,
        b.level.into(),
        &b.role,
        class,
        rank,
        rank,
        None,
        None,
        None,
        false,
        cap >= 2 && (cap as usize) < policy::rank_of(Some(policy::grade_for_level(b.level.into()))),
        fit.dual_gap().is_some(),
        two_handed,
        excluded,
    );
    let candidates = rows
        .into_iter()
        .map(|p| {
            let item = &items[p.item_index].item;
            policy::ShortlistCandidateInput {
                index: p.item_index,
                self_id: item.self_id,
                slot: item.slot,
                price: item.price,
            }
        })
        .collect::<Vec<_>>();
    policy::shortlist_candidate_indices(&candidates, false, 0.)
        .into_iter()
        .map(|index| {
            let r = &items[index].item;
            Target {
                id: r.self_id as u32,
                slot: r.slot,
                price: r.price,
                score: policy::item_score(r, &b.role, class),
                current: policy::current_slot_score(r, &owned, &b.role, class),
            }
        })
        .collect()
}

pub(in crate::game_server::bots::living_world) fn fee_terms(
    l: &LivingWorld,
    w: &LoadedWorldData,
    b: &BotState,
    id: u32,
) -> (i64, f64, f64) {
    let budget = l.suppliers.help_budget(b, id).unwrap_or(0);
    let Some(v) = improvement::valuation(l, w, b, l.suppliers.progression_cap) else {
        return (budget, 0., 0.);
    };
    let worth = gear::counter::worth(w, b, id, v)
        .filter(|n| n.is_finite() && *n > 0.)
        .unwrap_or(0.);
    (budget, worth, worth / v.hourly.max(1.))
}
