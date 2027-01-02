//! The direct BUY and earning steps of WishNetwork. A goal can live
//! through many steps. Repeating a read cannot spend a new decision roll.
use super::{Allocation, Wish, money_queue};
use crate::price_belief::{fnv1a32, tendency_roll};

#[derive(Debug)]
pub struct Goal {
    pub wish: Wish,
    /// The JS goal has a non-zero paperdoll slot.
    pub equipment: bool,
    /// Time in addition to the cash component (the price includes fees).
    pub road_hours: f64,
    /// An uneconomic or missing road can still leave a bid on the board.
    pub travel: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Mind<'a> {
    pub id: i64,
    pub commitment: f64,
    pub focus: &'a str,
    pub seq: u64,
    pub leaf: u32,
    pub reconsider: bool,
    /// Only this BUY competes with the current step on an offer-only wake.
    pub offered: u32,
}

#[derive(Debug)]
pub struct Choice {
    pub allocation: Allocation,
    pub focus: Option<String>,
    pub focus_price: f64,
    pub seq: u64,
    pub leaf: u32,
    /// None means earning, waiting, or no work left.
    pub purchase: Option<String>,
    pub agenda: Vec<Stop>,
}

#[derive(Clone, Copy)]
struct Action {
    root: usize,
    item: u32,
    hash: u32,
    score: f64,
    survival: bool,
}

fn weight(hours: f64, effort: f64) -> f64 {
    hours.max(0.) / effort.max(1. / 3600.)
}

fn select<T: Copy>(
    pool: &[T],
    score: impl Fn(T) -> f64,
    id: i64,
    seq: u64,
    kind: &str,
) -> Option<T> {
    if pool.len() <= 1 {
        return pool.first().copied();
    }
    let mut left = tendency_roll(&[Some(&id.to_string()), Some(&seq.to_string()), Some(kind)]);
    let total = pool.iter().map(|&x| score(x)).sum::<f64>();
    let count = pool.len() as f64;
    for &x in pool {
        left -= 0.02 / count
            + 0.98
                * (if total > 0. {
                    score(x) / total
                } else {
                    1. / count
                });
        if left < 0. {
            return Some(x);
        }
    }
    pool.last().copied()
}

const SEED: u32 = 0x811c9dc5;
pub fn buy_id(key: &str, id: u32) -> u32 {
    let h = fnv1a32(":item:", fnv1a32(key, SEED));
    fnv1a32(":shopping", fnv1a32(&id.to_string(), h))
}

fn earn_id(key: &str) -> u32 {
    fnv1a32(":hunting:", fnv1a32(key, fnv1a32("money:", SEED)))
}

/// The caller admits non-conflicting equipment and quotes before this stage.
/// Only projections are returned. Spending still requires a new receipt.
pub fn decide(mut goals: Vec<Goal>, wallet: f64, reserve: f64, hour: f64, m: Mind<'_>) -> Choice {
    let floor = if hour > 0. { hour.recip() } else { 0. };
    let loyalty = m.commitment.clamp(0., 1.);
    let offered = if m.reconsider { m.offered } else { 0 };
    let stock = |g: &Goal| g.wish.key.starts_with("stock:");
    let usable = |g: &Goal| g.travel && g.wish.supported && g.wish.resolved;
    let priority = |g: &Goal| g.wish.progression_priority.max(0.);
    // JS first discards equipment below the kit tier. Only then can a
    // higher-priority non-slot goal defer a surviving row to the agenda.
    let kit = goals
        .iter()
        .filter(|g| g.equipment)
        .map(priority)
        .fold(0., f64::max);
    if kit > 0. {
        for g in &mut goals {
            if stock(g) {
                g.wish.progression_priority = kit;
            }
        }
        goals.retain(|g| priority(g) >= kit);
    }
    let tier = goals
        .iter()
        .filter(|g| !stock(g) || usable(g))
        .map(priority)
        .fold(0., f64::max);
    let mut later = Vec::new();
    if tier > 0. {
        later.extend(goals.extract_if(.., |g| priority(g) < tier && !(stock(g) && !usable(g))));
    }
    let effort = |g: &Goal| g.road_hours.max(0.) + g.wish.price * floor;
    let score = |i: usize| weight(goals[i].wish.value_hours, effort(&goals[i]));
    let mut pool: Vec<usize> = (0..goals.len()).filter(|&i| !stock(&goals[i])).collect();
    if pool.is_empty() {
        pool.extend((0..goals.len()).filter(|&i| usable(&goals[i])));
        if pool.is_empty() {
            pool.extend(0..goals.len());
        }
    }
    let held = pool.iter().copied().find(|&i| goals[i].wish.key == m.focus);
    let focus = held
        .filter(|&old| {
            offered != 0
                || !m.reconsider
                || !pool.iter().any(|&i| score(i) > score(old) * (1. + loyalty))
        })
        .or_else(|| select(&pool, score, m.id, m.seq, "focus"));
    let focused = focus.map(|i| goals[i].wish.key.clone());
    let focus_price = focus.map_or(0., |i| goals[i].wish.price);
    let changed = focused.as_deref().unwrap_or("") != m.focus;
    let mut seq = m.seq.saturating_add(u64::from(changed));
    let held_leaf = if changed { 0 } else { m.leaf };
    for (i, g) in goals.iter_mut().enumerate() {
        if Some(i) != focus && !stock(g) {
            g.wish.value_hours *= 1. - loyalty;
        }
    }
    let allocation = money_queue(goals.iter().map(|g| g.wish.clone()), wallet, reserve, floor);
    let mut steps = Vec::with_capacity(goals.len() + 1);
    // An overflow packet merges its tail. No individual BUY can claim that row.
    let funded = allocation.queue.iter().filter(|q| q.funded).count();
    let distinct = if funded > crate::price_belief::MONEY_ROWS {
        crate::price_belief::MONEY_ROWS - 1
    } else {
        funded
    };
    for (i, g) in goals.iter().enumerate() {
        let w = &g.wish;
        if w.value_hours <= 0. || !usable(g) || w.price > wallet {
            continue;
        }
        let Some(paid) = allocation
            .queue
            .iter()
            .filter(|q| q.funded)
            .take(distinct)
            .find(|q| q.key == w.key)
        else {
            continue;
        };
        steps.push(Action {
            root: i,
            item: w.item_id,
            hash: buy_id(&w.key, w.item_id),
            score: weight(w.value_hours, effort(g)),
            survival: stock(g) && paid.cash_charge() == 0.,
        });
    }
    if hour > 0.
        && let Some(gap) = allocation.gap()
        && let Some(i) = goals.iter().position(|g| g.wish.key == gap.key)
    {
        let need = (gap.price - allocation.available).max(0.);
        if need > 0. || usable(&goals[i]) {
            steps.push(Action {
                root: i,
                item: 0,
                hash: earn_id(&gap.key),
                survival: false,
                score: weight(gap.ratio * gap.price, need / hour),
            });
        }
    }

    let held = steps
        .iter()
        .copied()
        .find(|c| held_leaf != 0 && c.hash == held_leaf);
    let survival = steps.iter().any(|a| a.survival);
    let mut keep = held;
    if let Some(active) = held
        && m.reconsider
    {
        let beats = |a: &Action| a.score > active.score * (1. + loyalty);
        if offered > 0 {
            steps.retain(|a| a.item == offered && beats(a));
            if !steps.is_empty() {
                keep = None;
            }
        } else if (!active.survival && survival) || steps.iter().any(beats) {
            keep = None;
        }
    }
    if held_leaf != 0 && keep.is_none() {
        seq = seq.saturating_add(1);
    }
    let action = keep.or_else(|| {
        if steps.iter().any(|a| a.survival) {
            steps.retain(|a| a.survival);
        }
        select(&steps, |a| a.score, m.id, seq, "activity")
    });
    let agenda = action.filter(|a| a.item > 0).map_or_else(Vec::new, |a| {
        agenda(a.item, &goals, &later, &allocation, floor)
    });
    Choice {
        allocation,
        agenda,
        focus: focused,
        focus_price,
        seq,
        leaf: action.map_or(0, |a| a.hash),
        purchase: action
            .filter(|a| a.item > 0)
            .map(|a| goals[a.root].wish.key.clone()),
    }
}

/// The queue protects the active tier. Lower tiers can join the same
/// outing only with what remains after it. Preserve JS ordering when
/// two stops have identical value per hour.
#[derive(Debug)]
pub struct Stop {
    pub row: super::PacketWish,
    pub later: bool,
}

fn agenda(first: u32, goals: &[Goal], later: &[Goal], plan: &Allocation, floor: f64) -> Vec<Stop> {
    let extra = if !later.is_empty() && plan.gap().is_none_or(|gap| !gap.fundable()) {
        Some(money_queue(
            later.iter().map(|g| g.wish.clone()),
            plan.available,
            0.,
            plan.money_price,
        ))
    } else {
        None
    };
    let mut order = Vec::new();
    for (batch, rows, second) in [
        (goals, plan, false),
        (later, extra.as_ref().unwrap_or(plan), true),
    ] {
        if second && extra.is_none() {
            continue;
        }
        for w in rows.queue.iter().filter(|w| w.funded && w.item_id != first) {
            let Some(g) = batch.iter().find(|g| g.wish.key == w.key && g.travel) else {
                continue;
            };
            let tier = if g.wish.key.starts_with("stock:") {
                0.
            } else {
                g.wish.progression_priority
            };
            let score = weight(w.ratio * w.price, g.road_hours.max(0.) + w.price * floor);
            order.push((
                tier,
                score,
                Stop {
                    row: w.clone(),
                    later: second,
                },
            ));
        }
    }
    order.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.total_cmp(&a.1)));
    // Admission already excluded conflicting paperdoll slots.
    let mut steps = Vec::new();
    for (_, _, s) in order {
        if !steps.iter().any(|x: &Stop| x.row.item_id == s.row.item_id) {
            steps.push(s);
            if steps.len() == 8 {
                break;
            }
        }
    }
    steps
}
