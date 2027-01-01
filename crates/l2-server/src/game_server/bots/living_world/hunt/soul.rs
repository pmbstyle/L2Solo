//! Cold casts use the encounter-relative clock like cooldowns and other
//! paid actions. The target owns marks, so a later spawn cannot inherit one.
use super::*;
use crate::persistence::bot_storage::soul::{Action, broken};
use economy::soul::absorption;
use l2_items_core::soul_crystals::ABSORB;

pub(super) fn try_cast(w: &LoadedWorldData, f: &mut Fighter<'_>, t: &mut Target, at: i64) -> bool {
    if t.hp > f.bot.mob_max_hp * 0.5
        || f.delta.hp <= 0.
        || f.clock.silenced > at
        || !l2_hot_combat_core::can_cast(&f.control(at), true)
        || !w.souls.sources.contains_key(&t.npc)
        || t.marks.iter().any(|m| m.owner == f.bot.id)
        || cooldown(&f.clock.reuse, ABSORB) > at
    {
        return false;
    }
    let Some(cast) = absorption::plan(
        w,
        f.bot,
        &f.delta.fight.expenses,
        t.npc,
        t.hp,
        f.bot.mob_max_hp,
        f.delta.mp,
        at,
    ) else {
        return false;
    };
    f.delta.mp -= cast.mp;
    f.clock.ready = at.saturating_add(cast.delay);
    set_cooldown(&mut f.clock.reuse, ABSORB, at.saturating_add(cast.reuse));
    f.delta.fight.skills += 1;
    f.delta.fight.soul_casts += 1;
    t.marks.push(cast.mark);
    true
}

pub(super) fn resolve(
    w: &LoadedWorldData,
    f: &mut Fighter<'_>,
    t: &Target,
    at: i64,
    rng: &mut impl ColdRng,
) {
    if f.delta.hp <= 0. {
        return;
    }
    let Some(mark) = t.marks.iter().find(|m| m.owner == f.bot.id) else {
        return;
    };
    let d = &mut f.delta.fight;
    let Some(result) = mark.outcome(w, f.bot, &d.expenses, t.npc, at, || rng.next_f64()) else {
        return;
    };
    d.soul_rolls += 1;
    if let Some(change @ Action::Change { to, .. }) = result {
        if broken(to) {
            d.soul_breaks += 1;
        } else {
            d.soul_growth += 1;
        }
        d.expenses.souls.push(change);
    }
}
