//! One paid mark belongs to one caster, crystal object and target.
//! Never draw on a missed deadline, a substituted item or an invalid kill.
use super::*;
use l2_items_core::soul_crystals::{ABSORB, Outcome};

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::game_server::bots) struct Mark {
    pub owner: i64,
    pub npc: u32,
    pub object: i64,
    pub from: u32,
    pub hp: f64,
    pub max_hp: f64,
    pub complete: i64,
}
#[derive(Clone, Copy, Debug)]
pub(in crate::game_server::bots) struct Attempt {
    pub mark: Mark,
    pub mp: f64,
    pub delay: i64,
    pub reuse: i64,
    pub range: f64,
}

// Within a background slice, a second monster may die before the first
// delta is applied. Read the last successful step in that fighter's journal.
fn item(w: &LoadedWorldData, b: &BotState, pending: &Bag) -> Option<(Debit, Crystal)> {
    if !active(b) {
        return None;
    }
    let mut d = single(w, b)??;
    if let Some(Action::Change { item, to, .. }) = pending.souls.last() {
        if item.object != d.object {
            return None;
        }
        d.id = *to;
    }
    let held = *w.souls.crystals.get(&d.id)?;
    if b.extra_stats.contains_key(GOAL) && !held.advances(Goal::current(w, b)?.target) {
        return None;
    }
    Some((d, held))
}

#[allow(clippy::too_many_arguments)]
pub(in crate::game_server::bots) fn plan(
    w: &LoadedWorldData,
    b: &BotState,
    pending: &Bag,
    npc: u32,
    hp: f64,
    max_hp: f64,
    mp: f64,
    now: i64,
) -> Option<Attempt> {
    if hp <= 0. || hp > max_hp * 0.5 || b.dead {
        return None;
    }
    let source = w.souls.sources.get(&npc)?;
    let (d, held) = item(w, b, pending)?;
    if !source.can_mark(held.stage, hp, max_hp) {
        return None;
    }
    let def = w.skill_def(ABSORB)?;
    let lv = def.resolve_level_def(1)?;
    let cost = lv.mp.max(0.);
    let floor = if b.extra_stats.contains_key(GOAL) {
        b.max_mp * 0.25
    } else {
        0.
    };
    if !mp.is_finite() || mp - cost < floor {
        return None;
    }
    let delay = i64::from(def.hit_time.max(1));
    Some(Attempt {
        mark: Mark {
            owner: b.id,
            npc,
            object: d.object,
            from: d.id,
            hp,
            max_hp,
            complete: now.saturating_add(delay),
        },
        mp: cost,
        delay,
        reuse: i64::from(lv.reuse.unwrap_or(def.reuse).max(0)),
        range: f64::from(def.distance.max(0)),
    })
}
impl Mark {
    pub fn outcome(
        self,
        w: &LoadedWorldData,
        b: &BotState,
        pending: &Bag,
        npc: u32,
        at: i64,
        rng: impl FnOnce() -> f64,
    ) -> Option<Option<Action>> {
        if self.owner != b.id || self.npc != npc || b.dead || self.complete > at {
            return None;
        }
        let source = w.souls.sources.get(&npc)?;
        let (item, held) = item(w, b, pending)?;
        if item.object != self.object
            || item.id != self.from
            || !source.can_mark(held.stage, self.hp, self.max_hp)
        {
            return None;
        }
        let roll = rng();
        let to = match source.outcome(held, roll) {
            Outcome::Refused => return None,
            Outcome::Failed => return Some(None),
            Outcome::Advanced(id) | Outcome::Broken(id) => id,
        };
        Some(Some(Action::Change {
            item,
            to,
            npc,
            evidence: crate::persistence::bot_storage::soul::Evidence::Drain {
                hp: self.hp,
                max_hp: self.max_hp,
            },
            roll,
            name: w.item_wire.get(&to)?.name.clone(),
        }))
    }
}

/// Stage 11+ sources are shared raid outcomes. A bot saving the finished
/// crystal for a specific weapon must not accidentally outgrow that goal.
pub(in crate::game_server::bots) fn raid(
    w: &LoadedWorldData,
    b: &BotState,
    npc: u32,
    roll: f64,
) -> Option<Option<Action>> {
    if b.dead || b.hp <= 0. || b.extra_stats.contains_key(GOAL) {
        return None;
    }
    let rule = w.souls.sources.get(&npc)?;
    if !rule.boss() {
        return None;
    }
    let (item, held) = item(w, b, &Bag::default())?;
    match rule.outcome(held, roll) {
        Outcome::Failed => Some(None),
        Outcome::Advanced(to) => Some(Some(Action::Change {
            item,
            to,
            npc,
            roll,
            evidence: crate::persistence::bot_storage::soul::Evidence::Raid,
            name: w.item_wire.get(&to)?.name.clone(),
        })),
        _ => None,
    }
}
