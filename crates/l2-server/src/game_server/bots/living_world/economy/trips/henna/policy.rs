//! BotImprovementPolicy opportunities. Compare the actual character before
//! and after the passive. Do not buy an unusable symbol, a duplicate, or a
//! dye someone already promised to deliver.
use super::*;

pub(super) fn reserved(b: &BotState, dye: u32) -> bool {
    materials::pledged(&b.extra_stats, dye)
        || b.extra_stats
            .get("acceptedIncoming")
            .and_then(|v| v.get(dye.to_string()))
            .and_then(Value::as_f64)
            .is_some_and(|n| n > 0.)
}

pub(super) fn allowed(w: &LoadedWorldData, b: &BotState, s: &HennaSymbol, current: Slots) -> bool {
    let class = b.class_id as i32;
    let max = player::class_henna_max_slots(w, class);
    if max == 0
        || current.contains(&Some(s.symbol_id))
        || !w
            .henna_trees_by_class
            .get(&class)
            .is_some_and(|ids| ids.contains(&s.symbol_id))
    {
        return false;
    }
    let worn: Vec<_> = current
        .iter()
        .flatten()
        .filter_map(|id| w.henna_by_symbol.get(id))
        .collect();
    worn.len() == current.iter().flatten().count()
        && validate_henna_equip(
            s,
            &worn,
            max,
            true,
            player::class_base_stats(w, class),
            REQUIRED,
            b.adena,
        )
        .is_ok()
}

pub(super) fn choose(
    l: &LivingWorld,
    w: &LoadedWorldData,
    b: &BotState,
) -> Option<(Visit, Point, Route)> {
    let class = b.class_id as i32;
    let current = slots(b);
    let next = current.iter().position(Option::is_none)?;
    if next >= player::class_henna_max_slots(w, class) {
        return None;
    }
    let symbols = w.henna_trees_by_class.get(&class)?;
    let cash = wishes::spare(&l.suppliers, b)?;
    let value = improvement::valuation(l, w, b, l.suppliers.progression_cap)?;
    let stations = &l.suppliers.symbols;
    let (maker, place) = stations.maker(b)?;
    let (ch, caster) = improvement::candidate(b)?;
    let before = improvement::measure(w, &ch, b, caster);
    let mut active = b.buffs.active.clone();
    let mut choice = None;
    let mut high = 0.;
    let mut ids = current.map(|v| v.unwrap_or(0));
    for &id in symbols {
        let Some(sym) = w.henna_by_symbol.get(&id) else {
            continue;
        };
        if sym.price <= 0 || sym.price > cash || current.contains(&Some(id)) {
            continue;
        }
        let dye = sym.dye_item_id as u32;
        let Some(meta) = w.item_wire.get(&dye).filter(|m| m.stackable) else {
            continue;
        };
        let missing = (REQUIRED - b.spare(dye)).max(0);
        let free = missing.min(stations.free(b, dye));
        let need = missing - free;
        let shop = if need > 0 {
            let Some(q) = stations.shop(b, dye) else {
                continue;
            };
            if q.price <= 0 || (cash - sym.price) / q.price < need {
                continue;
            }
            Some(q)
        } else {
            None
        };
        if reserved(b, dye) || !allowed(w, b, sym, current) {
            continue;
        }
        ids[next] = id;
        player::sync_henna_passive_effect(w, &mut active, &ids);
        let profile = improvement::with_effects(w, &ch, &active, caster).0;
        let benefit = improvement::benefit(value, before, profile);
        let price = sym.price as f64
            + meta.price
                * if free > 0 {
                    need as f64
                } else {
                    REQUIRED as f64
                };
        let score = benefit / price.max(1.);
        if score <= high || !score.is_finite() {
            continue;
        }
        let (npc, at, unit) = shop.map_or((maker, place, 0), |q| (q.npc, q.at, q.price));
        let Some(route) = Route::town(b, here(b), at, b.spare(SCROLL) > 0) else {
            continue;
        };
        let mut cost = sym
            .price
            .saturating_add(unit.saturating_mul(need))
            .saturating_add(route.fee());
        if let Some(q) = shop {
            let Some(next) = Route::town(b, at, place, false) else {
                continue;
            };
            if quantity(w, b, dye, q.price, need) != need {
                continue;
            }
            cost = cost.saturating_add(next.fee());
        }
        if cost > cash {
            continue;
        }
        high = score;
        choice = Some((
            Visit {
                symbol: id,
                dye,
                npc,
                price: unit,
                clan: b.clan_id,
                from_clan: free,
            },
            at,
            route,
        ));
    }
    choice
}
