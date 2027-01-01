//! Open-world PvP support. Claims are scoped to live party members and
//! allocated only on an accepted heal. The raid queue has its own timing.
use super::*;
use crate::game_server::bots::bot_visibility::threats::power;
use l2_bot_ops_core::bot_roles::should_rest_for_mana;

#[derive(Default, Clone)]
pub(super) struct Claims(Vec<(i64, u64)>);

fn recipients<'s>(
    s: &'s WorldState,
    slot: usize,
    caster: &'s EntitySnapshot,
    spell: Restore,
) -> impl Iterator<Item = i64> + 's {
    let id = s.sim.living.bots[slot].id;
    std::iter::once(id)
        .chain(roster(s, id).iter().copied().filter(move |&t| t != id))
        .filter(move |&t| {
            member(s, id, t).is_some_and(|a| {
                a.hp < a.max_hp * 0.7
                    && close(caster, &a, spell)
                    && (!spell.clan_only || same_clan(s, slot, t))
                    && s.sim
                        .living
                        .bot_visibility
                        .orders
                        .preference(id, t, spell.id)
                        != Some(false)
            })
        })
}

pub(super) fn reserve(s: &mut WorldState, slot: usize, target: i64, spell: Restore, now: u64) {
    if spell.mana {
        return;
    }
    let id = s.sim.living.bots[slot].id;
    let Some(caster) = member(s, id, id) else {
        return;
    };
    // JS BotPvpTactics uses the uncharged skill hit time for this window.
    let duration = if spell.ticks > 0 {
        250
    } else {
        spell.ms.max(1500) as u64
    };
    let until = now.saturating_add(duration);
    let mut claims = s
        .sim
        .living
        .bot_visibility
        .pve
        .get_mut(&id)
        .expect("visible bot has PvE state")
        .care
        .claims
        .take()
        .unwrap_or_default();
    let list = roster(s, id);
    claims
        .0
        .retain(|&(t, expiry)| expiry > now && (t == id || list.contains(&t)));
    let mut reserve = |t| {
        if let Some((_, end)) = claims.0.iter_mut().find(|(m, _)| *m == t) {
            *end = (*end).max(until);
        } else {
            claims.0.push((t, until));
        }
    };
    if spell.group {
        for t in recipients(s, slot, &caster, spell) {
            reserve(t);
        }
    } else {
        reserve(target);
    }
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&id)
        .expect("visible bot has PvE state")
        .care
        .claims = Some(claims);
}

fn wants_mana(s: &WorldState, target: i64) -> Option<bool> {
    let l = &s.sim.living;
    if let Some(&i) = l.by_id.get(&target) {
        let b = &l.bots[i];
        return b
            .profile
            .as_ref()?
            .tactics
            .rest_mana
            .then_some(b.role == "healer");
    }
    let actor = s
        .sessions
        .get(s.char_to_conn.get(&target)?)?
        .actor
        .as_ref()?;
    let role = power::role(actor);
    should_rest_for_mana(&role).then(|| infer_role(&role) == "healer")
}

pub(super) fn can_share(mp: f64, max: f64, cost: f64) -> bool {
    (mp - cost) / max.max(1.) > 0.35
}

#[derive(Default)]
pub(super) struct Choice {
    pub(super) selected: Option<(i64, Restore)>,
    // Target order before skill score. Never trade an urgent heal for MP.
    rank: (u8, f64, bool, f64),
}

impl Choice {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn consider(
        &mut self,
        s: &WorldState,
        slot: usize,
        caster: &EntitySnapshot,
        target: i64,
        snap: &EntitySnapshot,
        spell: Restore,
        preferred: bool,
        now: u64,
    ) {
        let l = &s.sim.living;
        let id = l.bots[slot].id;
        let peers = || {
            std::iter::once(id)
                .chain(roster(s, id).iter().copied().filter(|&t| t != id))
                .filter_map(|t| l.bot_visibility.pve.get(&t).map(|p| &p.care))
        };
        let rank = if spell.mana {
            if snap.mp >= snap.max_mp * 0.2
                || !can_share(caster.mp.into(), caster.max_mp.into(), spell.cost)
                || peers().any(|c| {
                    c.cast
                        .as_ref()
                        .is_some_and(|pending| pending.target == target && pending.spell.mana)
                })
            {
                return;
            }
            let Some(healer) = wants_mana(s, target) else {
                return;
            };
            (if healer { 2 } else { 1 }, 0., preferred, spell.power)
        } else {
            if snap.hp >= snap.max_hp * 0.7
                || peers().any(|c| {
                    c.claims.as_ref().is_some_and(|claims| {
                        claims.0.iter().any(|&(m, end)| m == target && end > now)
                    })
                })
            {
                return;
            }
            let n = if spell.group {
                recipients(s, slot, caster, spell).count()
            } else {
                1
            };
            let score = spell.score((snap.max_hp - snap.hp).into(), snap.max_hp.into(), n);
            (
                3,
                -(snap.hp as f64) / (snap.max_hp as f64),
                preferred,
                score,
            )
        };
        if rank > self.rank {
            self.selected = Some((target, spell));
            self.rank = rank;
        }
    }
}
