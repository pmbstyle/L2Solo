//! JS ClanAllianceSupportAI. A healer or buffer suspends normal pulls while
//! the human party leader is poisoned. Use the real cast and release path.
use super::super::rest::posture;
use super::*;
use l2_hot_world_core::FLAG_SEATED;

fn ward(state: &WorldState, idx: usize, now: u64) -> Option<i64> {
    let b = &state.sim.living.bots[idx];
    if b.activity != "party_companion"
        || state.sim.alliance.trials.is_empty()
        || !matches!(b.role.as_str(), "healer" | "buffer")
    {
        return None;
    }
    let (_, group) = state.sim.parties.group_for_char(b.id)?;
    let leader = group.roster.leader();
    (state.sim.alliance.supporting(leader, b.id, now as i64)
        && crate::game_server::alliance::online(state, leader))
    .then_some(leader)
}

fn select(
    s: &WorldState,
    i: usize,
    target: i64,
    from: &EntitySnapshot,
    to: &EntitySnapshot,
    now: u64,
) -> Option<Restore> {
    let b = &s.sim.living.bots[i];
    let want = f64::from(to.max_hp - to.hp);
    let emergency = to.hp < to.max_hp * 0.45;
    let value = |spell: &Restore| {
        let base = spell.score(want, to.max_hp as f64, 1);
        if emergency && !spell.periodic_only {
            base + spell.amount(to.max_hp as f64).min(want) * 1000. / spell.ms.max(1) as f64
        } else {
            base
        }
    };
    b.profile
        .as_ref()?
        .tactics
        .restores
        .iter()
        .copied()
        .filter(|&p| {
            !p.mana
                && !p.group
                && !p.self_only
                && p.cost <= from.mp as f64
                && p.hp_cost < from.hp as f64
                && b.buffs.available(p.id, now)
                && (!p.clan_only || same_clan(s, i, target))
                && s.sim
                    .living
                    .bot_visibility
                    .orders
                    .preference(b.id, target, p.id)
                    != Some(false)
                && close(from, to, p)
                && !covered(s, target, p, now)
        })
        .max_by(|a, b| value(a).total_cmp(&value(b)))
}

pub(in crate::game_server::bots::hot_bot_combat) fn protect(
    w: &LoadedWorldData,
    db: &Arc<Mutex<WorldStore>>,
    s: &mut WorldState,
    i: usize,
    now: u64,
    wall: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let id = s.sim.living.bots[i].id;
    let next = ward(s, i, now);
    let before = s
        .sim
        .living
        .bot_visibility
        .pve
        .get(&id)
        .and_then(|p| p.care.ward);
    if next != before {
        posture(s, id, false, out);
        let p = s.sim.living.bot_visibility.pve.entry(id).or_default();
        if next.is_some() {
            p.clear_target();
            p.servitor_cast = false;
            p.care = Care::default();
            p.resting = false;
            p.last_regen_ms = now;
        }
        p.care.ward = next;
    }
    let Some(target) = next else { return false };
    let p = s.sim.living.bot_visibility.pve.get_mut(&id).expect("visible bot has PvE state");
    if let Some(pending) = &p.care.cast {
        if now >= pending.release {
            let cast = p.care.cast.take().expect("pending cast is due");
            land(w, db, s, i, cast, now, wall, out);
        }
        return true;
    }
    let b = &s.sim.living.bots[i];
    if now < p.care.next
        || now < p.next_action_ms
        || !b
            .buffs
            .available(crate::game_server::bots::recovery::ACTION_LOCK, now)
    {
        return true;
    }
    let effects = b.buffs.control(now);
    if effects.disabled || effects.petrified || effects.afraid {
        return true;
    }
    let last = p.last_regen_ms;
    p.last_regen_ms = now;
    p.care.next = now.saturating_add(250);
    let (Some(from), Some(to)) = (member(s, id, id), member(s, id, target)) else {
        return true;
    };
    if to.hp < to.max_hp * 0.85
        && !effects.silenced
        && !effects.magic_muted
        && let Some(spell) = select(s, i, target, &from, &to, now)
    {
        posture(s, id, false, out);
        if cast_heal(w, db, s, i, target, spell, now, out) {
            s.sim
                .living
                .bot_visibility
                .pve
                .get_mut(&id)
                .expect("visible bot has PvE state")
                .care
                .next = now.saturating_add(1000);
            return true;
        }
    }
    let rest = (from.x - to.x).hypot(from.y - to.y).hypot(from.z - to.z) <= 180.
        && from.mp < from.max_mp * 0.8;
    posture(s, id, rest, out);
    if rest && last > 0 && from.flags & FLAG_SEATED != 0 {
        let elapsed = (now.saturating_sub(last) as f64 / 1000.).min(1.);
        let (hp, mp) = crate::game_server::bots::recovery::seated_gain(s, i, elapsed);
        set_vitals(
            w,
            db,
            s,
            id,
            f64::from(from.hp) + hp,
            (f64::from(from.mp) + mp).min(f64::from(from.max_mp) * 0.8),
            out,
        );
    }
    true
}
