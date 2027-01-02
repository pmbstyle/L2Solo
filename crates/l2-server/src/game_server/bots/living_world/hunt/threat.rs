//! BackgroundResolver takes the first living tank, then NpcHate's
//! first positive maximum. A summon holds a mob only for its lone owner.
use super::*;
use l2_cold_world_core::fight_loop::{add_hate, select_most_hated};

#[derive(Debug, PartialEq)]
pub(super) enum Focus {
    Strike(usize, Option<u32>),
    Stand(i64),
}

pub(super) fn focus(members: &mut [Fighter<'_>], at: i64, rng: &mut impl ColdRng) -> Option<Focus> {
    // A monster with a single, unaccompanied opponent needs no table.
    if let [f] = members
        && f.delta.fight.pets.pet.is_none()
    {
        return (f.delta.hp > 0.).then_some(Focus::Strike(0, None));
    }
    let mut standing = [0; MAX_GROUP];
    let mut n = 0;
    let mut tank = None;
    let mut leader = None;
    let mut hate = 0.;
    for (i, f) in members.iter().enumerate() {
        if f.delta.hp <= 0. {
            continue;
        }
        standing[n] = i;
        n += 1;
        if tank.is_none() && f.bot.role == "tank" {
            tank = Some(i);
        }
        if f.clock.hate.is_finite() && f.clock.hate > hate {
            leader = Some(i);
            hate = f.clock.hate;
        }
    }
    if n == 0 {
        return None;
    }
    if n == 1 {
        let i = standing[0];
        let f = &members[i];
        if let Some(p) = f
            .delta
            .fight
            .pets
            .pet
            .as_ref()
            .filter(|p| p.active(f.epoch + at))
        {
            match select_most_hated(&[("pet", p.hate), ("owner", f.clock.hate)]).0 {
                Some("pet") => return Some(Focus::Strike(i, Some(p.npc))),
                None => {
                    return Some(Focus::Stand(
                        f.available_at(at, false).min(f.pet_ready()).max(at + 1),
                    ));
                }
                _ => (),
            }
        }
        return Some(Focus::Strike(i, None));
    }
    let index = tank.or(leader).unwrap_or_else(|| {
        let roll = (rng.next_f64() * n as f64) as usize;
        let i = standing[roll.min(n - 1)];
        members[i].clock.hate = 1.;
        i
    });
    Some(Focus::Strike(index, None))
}

pub(super) fn tick_dots(target: &mut Target, fighters: &mut [Fighter<'_>], at: i64) {
    if !target.dots.is_empty() {
        target
            .dots
            .advance_with(&mut target.hp, at, |owner, damage| {
                if let Some(f) = fighters
                    .iter_mut()
                    .find(|f| f.bot.id == owner && f.delta.hp > 0.)
                {
                    f.clock.hate = add_hate(f.clock.hate, damage);
                }
            });
    }
}
