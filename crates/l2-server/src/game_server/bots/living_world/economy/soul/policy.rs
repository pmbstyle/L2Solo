//! BotSoulCrystal.choose evaluates the actual equipped weapon. Stat changes
//! come from the same passives, enchant, active buffs and SA conditions as
//! the combat profile, and are evaluated only during a town review.
use super::super::improvement::{candidate, measure};
use super::*;
use l2_bot_economy_core::weapon_abilities::{ability_gain, score};

pub(super) fn choose<'a>(
    w: &'a LoadedWorldData,
    b: &BotState,
    weapon: &ItemRecord,
    held: Option<Crystal>,
) -> Option<Goal<'a>> {
    let recipes = w.souls.weapons.get(&weapon.self_id)?;
    let (mut ch, caster) = candidate(b)?;
    let idx = ch.items.iter().position(|r| r.id == weapon.id)?;
    let before = measure(w, &ch, b, caster);
    let mut best = None;
    let mut high = 0.;
    for id in recipes {
        let Some(goal) = Goal::new(w, weapon.id, id) else {
            continue;
        };
        if held.is_some_and(|c| !c.fits(goal.target)) {
            continue;
        }
        let product = goal.recipe.product;
        let Some(meta) = w.item_wire.get(&product) else {
            continue;
        };
        let row = &mut ch.items[idx];
        row.self_id = product;
        row.name.clone_from(&meta.name);
        row.slot = meta.slot as i32;
        let gain = ability_gain(before, measure(w, &ch, b, caster), caster);
        if let Some(value) = score(gain, held.map_or(0, |c| c.stage), goal.target.stage)
            && value > high
        {
            best = Some(goal);
            high = value;
        }
    }
    best
}
