//! A paid upgrade starts with one committed scroll and one real paperdoll
//! object. Safe attempts have priority. For over-enchanting, compare the
//! complete path to each of the next three levels, taking only its first step.
use super::*;
use crate::game_server::enchant::{EnchantPlan, validate_pair};
use crate::persistence::CharacterRecord;
use l2_bot_economy_core::improvements::{choose, enchant_cost, stuck_cost};
use l2_items_core::enchant_rules::{EnchantCategory, EnchantScrollType};

fn unpledged(b: &BotState, it: &ItemRecord) -> bool {
    it.amount > 0
        && b.bag.amount(it.self_id) >= 0
        && !materials::pledged(&b.extra_stats, it.self_id)
}

/// All held copies of one scroll template have the same price and effect.
/// A large stack of individual loot objects must not bias the choice.
fn stock<'a>(b: &BotState, items: &'a [ItemRecord]) -> Vec<(&'a ItemRecord, i64)> {
    let mut result: Vec<(&ItemRecord, i64)> = Vec::new();
    for r in items {
        if r.equipped || resolve_enchant_scroll(r.self_id).is_none() || !unpledged(b, r) {
            continue;
        }
        match result.binary_search_by_key(&r.self_id, |v| v.0.self_id) {
            Ok(i) => result[i].1 = result[i].1.saturating_add(r.amount),
            Err(i) => result.insert(i, (r, r.amount)),
        }
    }
    result
}

fn retained(
    w: &LoadedWorldData,
    b: &BotState,
    ch: &mut CharacterRecord,
    idx: usize,
    rate: f64,
    caster: bool,
) -> (f64, Option<Piece>) {
    let policy = Policy::new(w, b);
    let original = ch.items[idx].clone();
    let mut best: f64 = 0.;
    let mut spare = None;
    // A paid, suitable spare must exist before staking the main weapon.
    for other in &b.loaded_profile().kit.items {
        if other.equipped || other.amount != 1 || !unpledged(b, other) {
            continue;
        }
        let Some(piece) = policy.piece(other.self_id, other.id, None, other.enchant) else {
            continue;
        };
        if !matches!(piece.slot, SLOT_WEAPON | SLOT_DUAL) {
            continue;
        }
        ch.items[idx] = other.clone();
        ch.items[idx].slot = piece.slot;
        ch.items[idx].equipped = true;
        // A two-handed replacement displaces a shield.
        let shield = ch
            .items
            .iter()
            .position(|r| r.slot == SLOT_SHIELD && piece.slot == SLOT_DUAL);
        if let Some(i) = shield {
            ch.items[i].equipped = false;
        }
        let retained = improvement::profile_and_rate(w, ch, b, caster).1;
        if retained > best {
            best = retained;
            spare = Some(piece);
        }
        if let Some(i) = shield {
            ch.items[i].equipped = true;
        }
    }
    ch.items[idx] = original;
    ((best / rate.max(1.)).min(1.), spare)
}

fn priority_of(p: &EnchantPlan<'_>) -> (u8, u8, i16, i64) {
    let rank = match resolve_enchant_scroll(p.scroll.self_id)
        .expect("planned scroll has an enchant rule")
        .scroll_type
    {
        EnchantScrollType::Normal => 0,
        EnchantScrollType::Crystal => 1,
        EnchantScrollType::Blessed => 2,
    };
    (
        rank,
        4 - priority(p.target.slot),
        p.target.enchant,
        p.target.id,
    )
}

pub(super) fn plan<'a>(
    l: &LivingWorld,
    w: &LoadedWorldData,
    b: &BotState,
    items: &'a [ItemRecord],
    cfg: &EnchantConfig,
) -> Option<EnchantPlan<'a>> {
    let held = stock(b, items);
    if held.is_empty() {
        return None;
    }
    let blade = blades::protected(w,b);
    let mut guaranteed = None;
    let mut risky = Vec::new();
    for t in items.iter().filter(|r| {
        Some(r.id) != blade && r.equipped && r.amount == 1 && r.enchant >= 0 && validated(w, r.self_id) && unpledged(b, r)
    }) {
        for &(s, n) in &held {
            let Some(p) = validate_pair(w, cfg, s, t) else {
                continue;
            };
            if p.is_safe {
                if guaranteed
                    .as_ref()
                    .is_none_or(|q| priority_of(&p) < priority_of(q))
                {
                    guaranteed = Some(p);
                }
            } else if p.chance > 0. && guaranteed.is_none() {
                risky.push((p, n));
            }
        }
    }
    if guaranteed.is_some() || risky.is_empty() {
        return guaranteed;
    }
    let projection = improvement::valuation(l, w, b, l.suppliers.progression_cap)?;
    let (mut ch, caster) = improvement::candidate(b)?;
    let (before, rate) = improvement::profile_and_rate(w, &ch, b, caster);
    let mut best = None;
    let mut high = 0.;
    let mut start = 0;
    while start < risky.len() {
        let p = &risky[start].0;
        let remaining = &risky[start..];
        let count = remaining
            .iter()
            .take_while(|(q, _)| q.target.id == p.target.id)
            .count();
        let group = &remaining[..count];
        start += count;
        let target = p.target;
        let Some(idx) = ch.items.iter().position(|r| r.id == target.id) else {
            continue;
        };
        let price = w.item_wire.get(&target.self_id)?.price;
        if price <= 0. {
            continue;
        }
        let weapon = p.category == EnchantCategory::Weapon;
        let safe = if p.category == EnchantCategory::Armor && target.slot == SLOT_FULL_ARMOR {
            cfg.safe_max_full.max(cfg.safe_max)
        } else {
            cfg.safe_max
        };
        let from = i32::from(target.enchant);
        let mut penalty = None;
        let mut spare = None;
        for to in from + 1..=(from + 3).min(p.max_level) {
            ch.items[idx].enchant = to as i16;
            let benefit =
                improvement::benefit(projection, before, improvement::measure(w, &ch, b, caster));
            ch.items[idx].enchant = target.enchant;
            if benefit <= 0. {
                continue;
            }
            let mut weights = [0.; 3];
            let mut indices = [0; 3];
            let mut len = 0;
            for (j, (q, n)) in group.iter().enumerate() {
                let Some(cost) = enchant_cost(from, to, safe, q.chance, q.blessed) else {
                    continue;
                };
                let Some(s) = w.item_wire.get(&q.scroll.self_id) else {
                    continue;
                };
                if (cost.count - *n as f64) * s.price > b.adena.max(0) as f64 {
                    continue;
                }
                let loss = if cost.loss_chance > 0. {
                    let stuck = if weapon {
                        *penalty.get_or_insert_with(|| {
                            let (fraction, replacement) =
                                retained(w, b, &mut ch, idx, rate, caster);
                            spare = replacement;
                            stuck_cost(price, fraction)
                        })
                    } else {
                        0.
                    };
                    cost.loss_chance * (price + stuck)
                } else {
                    0.
                };
                if let Some(weight) = projection.weight(benefit, cost, s.price, loss) {
                    // One normal, one crystal and one blessed per grade/category.
                    if len == weights.len() {
                        break;
                    }
                    weights[len] = weight;
                    indices[len] = start - count + j;
                    len += 1;
                }
            }
            if let Some(at) = choose(b.id, target.id, from, to, &weights[..len])
                && weights[at] > high
            {
                high = weights[at];
                best = Some((indices[at], spare));
            }
        }
    }
    let (i, spare) = best?;
    let mut step = risky.swap_remove(i).0;
    if step.category == EnchantCategory::Weapon && !step.blessed && step.chance < 100. {
        let worn = Policy::new(w, b).worn(items);
        let next = Policy::replace(&worn, spare?)?;
        let changes = changes(&worn, &next);
        if !changes
            .iter()
            .any(|c| !c.equipped && c.item_id == step.target.id)
        {
            return None;
        }
        step.fallback = Some(crate::persistence::WeaponFallback {
            reviewed: items,
            changes,
        });
    }
    Some(step)
}

#[cfg(test)]
pub(super) fn execute(
    p: EnchantPlan<'_>,
    w: &LoadedWorldData,
    db: &mut WorldStore,
    owner: i64,
    work: &mut BotWork,
    now: i64,
) -> std::io::Result<()> {
    writer::Order::enchant(owner, p, w, now)?.test_commit(db, work)
}
