//! PartyRevivalService. The roster is also the reservation set. A caster
//! disappearing or leaving a group cannot strand a global corpse lock.
use super::*;
use crate::game_server::bots::{aid, loot::Bag, revival, tactics::Rescue};
use l2_bot_party_core::support_revival::{
    PLAYER_RESURRECTION_SCROLLS, RevivalProviderCandidate, party_revival_pick_provider,
    party_revival_within_approach,
};

#[derive(Clone, Copy)]
pub(super) struct Cast {
    pub(super) target: i64,
    pub(super) sequence: u64,
    spell: Rescue,
    pub release: u64,
}

fn corpse(state: &WorldState, target: i64, wall: u64) -> Option<u64> {
    let snap = state.hot_world.get_entity(target.try_into().ok()?)?;
    if snap.flags & FLAG_ALIVE != 0 || snap.hp > 0. {
        return None;
    }
    if let Some(conn) = state.char_to_conn.get(&target) {
        let s = state.sessions.get(conn)?;
        return (s.phase == ConnPhase::InWorld
            && !s.rescue_window.offered
            && !s
                .pending_resurrect
                .is_some_and(|p| p.expires_at_ms > wall as i64))
        .then_some(s.rescue_window.sequence);
    }
    let living = &state.sim.living;
    let b = &living.bots[*living.by_id.get(&target)?];
    (b.dead
        && b.hp <= 0.
        && b.can_revive(state.epoch_now_ms())
        && (b.awaiting_altar_revive() || matches!(b.activity.as_str(), "party_companion" | "hunting" | "dead" | "siege")))
    .then_some(b.deaths)
}

fn scroll(world: &LoadedWorldData, item: u32, speed: i32) -> Option<Rescue> {
    let id = match item {
        737 => 2014,
        3936 => 2049,
        3959 => 2062,
        _ => return None,
    };
    let def = world.skill_def(id)?;
    let lv = def.resolve_level_def(1)?;
    let rule = l2_skills_core::skill_rules::resolve_rule(
        id as i32,
        1,
        &def.name,
        lv.power,
        def.buff as f64,
        def.spell,
        def.distance as f64,
    );
    if rule.target != "corpse_player" || rule.skill_type != "resurrect" || rule.not_used_in_c4 {
        return None;
    }
    let speed = speed.max(1) as f64;
    let ms = l2_hot_combat_core::calc_skill_hit_time(
        rule.hit_time.unwrap_or(def.hit_time as f64),
        speed,
        rule.is_magic.unwrap_or(def.spell),
        false,
        rule.static_hit_time,
    )
    .round()
    .max(250.) as u64;
    let range = rule.cast_range.unwrap_or(def.distance as f64);
    Some(Rescue {
        id,
        level: 1,
        hp: 0.,
        mp: 0.,
        ms,
        range,
        effect_range: rule.effect_range.filter(|&r| r > 0.).unwrap_or(range),
        reuse: (rule
            .reuse_time
            .unwrap_or(lv.reuse.unwrap_or(def.reuse) as f64) as u64)
            .max(ms),
        percent: l2_cold_world_core::resurrect::resurrect_recovery_percent(id, 1, 0)?,
        scroll: item,
    })
}

fn select(
    world: &LoadedWorldData,
    state: &mut WorldState,
    id: i64,
    now: u64,
    wall: u64,
) -> Option<Cast> {
    let group = state.sim.parties.group_for_char(id);
    let list = if let Some((_, g)) = group {
        g.roster.members()
    } else {
        state.sim.living.siege.group(id).or_else(|| state.sim.living.hunting_party(id))?
    };
    if list.len() < 2 {
        return None;
    }
    let leader = group.map(|(_, g)| g.roster.leader()).unwrap_or(list[0]);
    // The normal case exits without allocating or querying geodata.
    let (target, sequence) = list
        .iter()
        .copied()
        .filter(|&t| t != id)
        .filter_map(|t| corpse(state, t, wall).map(|seq| (t, seq)))
        .min_by_key(|&(t, _)| (t != leader, t))?;
    let to = state.hot_world.get_entity(target as u32)?;
    let human_party = group.is_some();
    let living = &state.sim.living;
    let vis = &living.bot_visibility;
    let mut providers = Vec::with_capacity(list.len());
    let mut spells = Vec::with_capacity(list.len());
    for &actor in list {
        let Some(a) = state.hot_world.get_entity(actor as u32) else {
            continue;
        };
        if a.flags & FLAG_ALIVE == 0 {
            continue;
        }
        // Normal hunting groups only revive out of combat.
        if a.flags & l2_hot_world_core::FLAG_COMBAT != 0 || vis.is_retaliating(actor) {
            return None;
        }
        if state.char_to_conn.contains_key(&actor) {
            continue;
        }
        let Some(&slot) = living.by_id.get(&actor) else {
            continue;
        };
        let b = &living.bots[slot];
        let Some(p) = b.profile.as_ref() else {
            continue;
        };
        if let Some(pve) = vis.pve.get(&actor) {
            if pve.care.rescue.is_some()
                || pve
                    .target_npc_id
                    .is_some_and(|n| state.npc_world.npcs.get(&n).is_some_and(|n| !n.dead))
            {
                return None;
            }
            if pve.care.casting()
                || pve.pending_skill.is_some()
                || pve.resting
                || now < pve.next_action_ms
            {
                continue;
            }
        }
        if b.dead
            || b.phase != "hot"
            || (human_party && b.activity != "party_companion")
            || (!human_party && !matches!(b.activity.as_str(), "hunting" | "siege"))
            || !party_revival_within_approach(
                a.x as f64,
                a.y as f64,
                a.z as f64,
                to.x as f64,
                to.y as f64,
                to.z as f64,
            )
        {
            continue;
        }
        let distance = (a.x - to.x).hypot(a.y - to.y).hypot(a.z - to.z) as f64;
        let Some(spell) = p
            .tactics
            .rescue
            .filter(|sp| {
                sp.mp <= a.mp as f64 && sp.hp < a.hp as f64 && b.buffs.available(sp.id, now)
            })
            .or_else(|| {
                if !human_party {
                    return None;
                }
                // Companions spend a real scroll. No synthetic fallback and
                // no inventory debit while walking, or after a cancelled cast.
                PLAYER_RESURRECTION_SCROLLS.into_iter().find_map(|item| {
                    if b.spare(item as u32) <= 0 {
                        return None;
                    }
                    scroll(world, item as u32, p.cast_spd).filter(|s| b.buffs.available(s.id, now))
                })
            })
        else {
            continue;
        };
        if distance > spell.range || !state.geodata.has_line_of_sight(point(&a), point(&to)) {
            continue;
        }
        providers.push(RevivalProviderCandidate {
            actor_id: actor as f64,
            has_skill: spell.scroll == 0,
            ready_to_cast: true,
            is_healer: b.role == "healer",
            distance,
        });
        spells.push(spell);
    }
    let pick = party_revival_pick_provider(&providers, human_party)?;
    if providers[pick.index].actor_id as i64 != id {
        return None;
    }
    let spell = spells[pick.index];
    Some(Cast {
        target,
        sequence,
        spell,
        release: now.saturating_add(spell.ms),
    })
}

pub(super) fn try_start(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    slot: usize,
    now: u64,
    wall: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let id = state.sim.living.bots[slot].id;
    let Some(cast) = select(world, state, id, now, wall) else {
        return false;
    };
    let Some(a) = member(state, id, id) else {
        return false;
    };
    let sp = cast.spell;
    let (x, y, z) = point(&a);
    emit_stop_move_if_moving(state, id, x, y, z, 0, now, out);
    let living = &mut state.sim.living;
    let pve = living.bot_visibility.pve.entry(id).or_default();
    pve.clear_target();
    pve.care.rescue = Some(Box::new(cast));
    pve.next_action_ms = cast.release;
    living.bots[slot].buffs.reserve(sp.id, now, sp.reuse);
    let start = encode_skill_started(
        id as i32,
        cast.target as i32,
        sp.id as i32,
        sp.level,
        sp.ms as i32,
        sp.reuse.min(i32::MAX as u64) as i32,
        x,
        y,
        z,
    );
    broadcast_bot_packet_in_state(state, id, &start, out);
    set_vitals(
        world,
        store,
        state,
        id,
        a.hp as f64 - sp.hp,
        a.mp as f64 - sp.mp,
        out,
    );
    true
}

pub(super) fn land(
    world: &LoadedWorldData,
    state: &mut WorldState,
    slot: usize,
    cast: Cast,
    wall: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let id = state.sim.living.bots[slot].id;
    let sp = cast.spell;
    let target = cast.target;
    if member(state, id, id).is_none()
        || !roster(state, id).contains(&target)
        || corpse(state, target, wall) != Some(cast.sequence)
        || !aid::reaches(state, id as u32, target as u32, sp.effect_range)
    {
        return;
    }
    if sp.scroll != 0 {
        let b = &mut state.sim.living.bots[slot];
        let mut debit = Bag::default();
        if !debit.spend(b, sp.scroll, 1) {
            return;
        }
        b.spend_bag(debit);
        state.sim.living.work.supplies_used += 1;
    }
    crate::game_server::combat::grand::skill_seen(world, state, id as u32, sp.id, sp.level);
    let pkt = encode_magic_skill_launched(id as i32, sp.id as i32, sp.level, &[target as i32]);
    broadcast_bot_packet_in_state(state, id, &pkt, out);
    if let Some(&conn) = state.char_to_conn.get(&target) {
        skills::offer_resurrection_confirm_dlg(
            state,
            id as u32,
            target as u32,
            sp.percent,
            wall,
            out,
        );
        if let Some(s) = state.sessions.get_mut(&conn)
            && s.pending_resurrect
                .is_some_and(|p| p.requester_id == id as i32)
        {
            s.rescue_window.offered = true;
            state.sim.living.work.resurrection_offers += 1;
        }
    } else {
        revival::revive(world, state, id as u32, target as u32, sp.percent, out);
    }
}
