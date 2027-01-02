//! Visible party preparation, including the initial cast, interruption and
//! release checks. A pending cast reserves the same family for its recipients.
use super::*;
use crate::game_server::bots::buffs::Buff;
use l2_bot_party_core::support_revival::support_plan_can_start_cast;

#[derive(Clone)]
pub(super) struct Cast {
    feedback: Option<Box<Feedback>>,
    requested: Option<i64>,
    pub release: u64,
    pub(super) spell: Buff,
    target: i64,
}

fn in_range(state: &WorldState, id: i64, target: i64, from: &EntitySnapshot, spell: &Buff) -> bool {
    if target == id {
        return true;
    }
    if spell.self_only {
        return false;
    }
    let Some(to) = member(state, id, target) else {
        return false;
    };
    (to.x - from.x).hypot(to.y - from.y).hypot(to.z - from.z) as f64 <= spell.range
}

fn visible(state: &mut WorldState, id: i64, target: i64, from: &EntitySnapshot) -> bool {
    if id == target {
        return true;
    }
    let Some(to) = member(state, id, target) else {
        return false;
    };
    state.geodata.has_line_of_sight(point(from), point(&to))
}

fn needed(
    state: &WorldState,
    target: i64,
    spell: &Buff,
    undead: bool,
    now: u64,
    wall: u64,
) -> bool {
    if let Some(&conn) = state.char_to_conn.get(&target) {
        let Some(s) = state.sessions.get(&conn) else {
            return false;
        };
        let Some(actor) = s.actor.as_ref() else {
            return false;
        };
        let role = infer_role(&ActorRoleInput {
            class_id: Some(actor.class_id as i64),
            level: Some(actor.level as f64),
            bot_character_id: Some(target),
        });
        return spell.useful(
            role,
            actor.combat.shield_p_def > 0.,
            undead,
            &s.effects,
            wall,
        );
    }
    let l = &state.sim.living;
    let Some(&i) = l.by_id.get(&target) else {
        return false;
    };
    let b = &l.bots[i];
    spell.useful(
        &b.role,
        b.profile
            .as_ref()
            .is_some_and(|p| p.stats.shield_p_def > 0.),
        undead,
        &b.buffs.active,
        now,
    )
}

fn select(
    world: &LoadedWorldData,
    state: &WorldState,
    slot: usize,
    now: u64,
    wall: u64,
) -> Option<(Cast, f64)> {
    let l = &state.sim.living;
    let caster = &l.bots[slot];
    let id = caster.id;
    let s = member(state, id, id)?;
    let plan = &caster.profile.as_ref()?.tactics;
    let spells = &plan.buffs;
    let roster = roster(state, id);
    let request = l.bot_visibility.orders.requested(id, crate::game_server::bots::companions::orders::Service::Buff, now)
        .filter(|target| roster.contains(target));
    let raid = l.bot_visibility.party_raids.order(id);
    let template = raid
        .and_then(|o| {
            state
                .npc_world
                .npcs
                .get(&o.boss)
                .map(|n| n.template.self_id)
        })
        .or(caster.observing_raid)
        .unwrap_or(caster.mob_id);
    let undead = world.npc_templates.get(&template).is_some_and(|n| n.undead);
    let mut best = None;
    let mut score = 0;
    let policy = l.bot_visibility.orders.overlay(id);
    for spell in spells {
        if policy.is_some_and(|p| p.excluded.contains(&spell.template.key)) {
            continue;
        }
        let skill = spell.template.id;
        if roster.is_empty() && caster.activity == "hunting" && plan.heals_solo
            && plan.restores.iter().any(|h| h.id == skill)
        {
            continue;
        }
        let music = raid.is_some()
            && l2_c4_rules_core::skills_buffs::music_group_for_skill(skill as i32).is_some();
        if !caster.buffs.can_cast(now, spell.magic) || !caster.buffs.available(skill, now) {
            continue;
        }
        let mut count = 0;
        let mut assigned = false;
        let mut requested = None;
        let mut target = id;
        // A solo or a companion can also cast on itself. Resolve ties in
        // roster order, preserving preference for the human leader.
        for other in request.into_iter().chain(roster
            .iter()
            .copied()
            .filter(|&t| t != id && request != Some(t)))
            .chain(std::iter::once(id))
        {
            // The normal buff list can take tens of seconds to cast. During a
            // raid reserve that time for music and newly resurrected members.
            if raid.is_some_and(|o| !o.preparing)
                && !music
                && request != Some(other)
                && !l
                    .bot_visibility
                    .party_raids
                    .order(other)
                    .is_some_and(|r| r.rebuff)
            {
                continue;
            }
            let preference=l.bot_visibility.orders.preference(id,other,skill);
            if preference==Some(false) || spell.self_only && other != id || !needed(state, other, spell, undead, now, wall) {
                continue;
            }
            if roster.iter().any(|t| {
                l.bot_visibility
                    .pve
                    .get(t)
                    .and_then(|p| p.care.buff.as_ref())
                    .is_some_and(|cast| {
                        (cast.spell.group || cast.target == other)
                            && spell.matches(&cast.spell.template)
                    })
            }) {
                continue;
            }
            if !in_range(state, id, other, &s, spell) {
                continue;
            }
            if !spell.group && count>0 && preference!=Some(true) {continue}
            if request == Some(other) { requested=request; }
            target = other;
            assigned |= preference==Some(true);
            count = if spell.group {count+1}else{1};
            if !spell.group && (assigned || request==Some(other) || caster.activity!="party_companion") {
                break;
            }
        }
        let priority = count * spell.priority + if assigned { 5000 } else { 0 } + if requested.is_some() { 10_000 } else { 0 };
        if priority <= score {
            continue;
        }
        let cost = spell.cost_for(caster);
        if cost > s.mp as f64 {
            continue;
        }
        score = priority;
        best = Some((
            Cast {
                requested,
                feedback: None,
                target: if spell.group { id } else { target },
                spell: spell.clone(),
                release: now.saturating_add(spell.ms),
            },
            cost,
        ));
    }
    best
}

pub(super) fn try_start(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    idx: usize,
    now: u64,
    wall: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let b = &state.sim.living.bots[idx];
    let id = b.id;
    let raid = state.sim.living.bot_visibility.party_raids.order(id);
    if now < b.buffs.review
        || raid
            .is_some_and(|o| !o.preparing && (o.tank == Some(id) || b.role == "healer" || o.taunt))
        || !crate::game_server::bots::living_world::raids::can_prepare(state, b, now)
        || b.profile
            .as_ref()
            .is_none_or(|p| p.tactics.buffs.is_empty())
        || state
            .sim
            .living
            .bot_visibility
            .pve
            .get(&id)
            .is_some_and(|p| p.target_npc_id.is_some() && raid.is_none())
    {
        return false;
    }
    let Some(s) = member(state, id, id) else {
        return false;
    };
    if !support_plan_can_start_cast(
        true,
        true,
        s.mp as f64,
        s.max_mp as f64,
        false,
        false,
        false,
        false,
        false,
    ) {
        return false;
    }
    let Some((cast, cost)) = select(world, state, idx, now, wall) else {
        state.sim.living.bots[idx].buffs.review = now.saturating_add(3_000);
        return false;
    };
    if !visible(state, id, cast.target, &s) {
        state.sim.living.bots[idx].buffs.review = now.saturating_add(1000);
        return false;
    }
    start(world,store,state,idx,cast,cost,s,now,out)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn stance(
    world:&LoadedWorldData,store:&Arc<Mutex<WorldStore>>,state:&mut WorldState, idx:usize,
    spell:Buff,cost:f64,s:EntitySnapshot,now:u64,out:&mut Vec<OutboundCmd>,
)->bool {
    let cast=Cast{
        feedback:None,requested:None,release:now.saturating_add(spell.ms),
        spell,target:state.sim.living.bots[idx].id,
    };
    start(world,store,state,idx,cast,cost,s,now,out)
}

#[allow(clippy::too_many_arguments)]
fn start(
    world:&LoadedWorldData,store:&Arc<Mutex<WorldStore>>,state:&mut WorldState, idx:usize,
    mut cast:Cast,cost:f64,s:EntitySnapshot,now:u64,out:&mut Vec<OutboundCmd>,
)->bool {
    let id=state.sim.living.bots[idx].id;
    let spell = &cast.spell;
    let (x, y, z) = point(&s);
    emit_stop_move_if_moving(state, id, x, y, z, 0, now, out);
    let pkt = encode_skill_started(
        id as i32,
        cast.target as i32,
        spell.template.id as i32,
        spell.template.level,
        spell.ms.min(i32::MAX as u64) as i32,
        spell.reuse.min(i32::MAX as u64) as i32,
        x,
        y,
        z,
    );
    let l = &mut state.sim.living;
    l.bots[idx].buffs.start(spell, now);
    if let Some(target)=cast.requested {
        cast.feedback = l.bot_visibility.orders.accepted(id, Service::Buff, target, now);
    }
    let pve = l.bot_visibility.pve.entry(id).or_default();
    pve.next_action_ms = cast.release;
    pve.care.buff = Some(Box::new(cast));
    broadcast_bot_packet_in_state(state, id, &pkt, out);
    set_vitals(
        world,
        store,
        state,
        id,
        s.hp as f64,
        s.mp as f64 - cost,
        out,
    );
    true
}

#[allow(clippy::too_many_arguments)]
pub(super) fn land(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    idx: usize,
    cast: Cast,
    now: u64,
    wall: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let b = &state.sim.living.bots[idx];
    let id = b.id;
    let Some(from) = member(state, id, id) else {
        return;
    };
    let spell = &cast.spell;
    let skill = spell.template.id;
    let rank = spell.template.level;
    if b.profile.as_ref().is_none_or(|p| {
        !p.tactics
            .buffs
            .iter()
            .any(|s| s.template.id == skill && s.template.level == rank)
    }) {
        return;
    }
    let mut targets = if spell.group {
        roster(state, id).to_vec()
    } else {
        vec![cast.target]
    };
    if spell.group && !targets.contains(&id) {
        targets.push(id);
    }
    let mut changed = Vec::with_capacity(targets.len());
    for target in targets {
        if state.sim.living.bot_visibility.orders.preference(id,target,skill)==Some(false)
            || !in_range(state, id, target, &from, spell) || !visible(state, id, target, &from) {
            continue;
        }
        let applied = if state.char_to_conn.contains_key(&target) {
            effects::apply_landed_skill_effect_to_target(
                world,
                store,
                state,
                id as u32,
                target as u32,
                skill,
                rank,
                wall,
                state.npc_world.show_monster_level,
                out,
            )
        } else if let Some(&slot) = state.sim.living.by_id.get(&target) {
            let b = &mut state.sim.living.bots[slot];
            if !b.buffs.land(spell, id, now) {
                continue;
            }
            refresh(world, state, slot, true, out);
            true
        } else {
            false
        };
        if applied {
            changed.push(target as i32);
        }
    }
    state.sim.living.work.hot_buffs += changed.len() as u64;
    if !changed.is_empty() {
        crate::game_server::combat::grand::skill_seen(world, state, id as u32, skill, rank);
    }
    let pkt = encode_magic_skill_launched(id as i32, skill as i32, rank, &changed);
    broadcast_bot_packet_in_state(state, id, &pkt, out);
    if let Some(request)=cast.feedback && changed.contains(&(request.target as i32)) {
        request.confirm(world,state,Service::Buff,skill,out);
    }
}

/// Publish changed HP/MP limits before resolving the heal half of a hybrid
/// spell. The ordinary AoI update may be several combat actions away.
/// A direct heal emits its own status packet with the final values.
pub(super) fn refresh(
    world: &LoadedWorldData, state: &mut WorldState, slot: usize,
    announce: bool, out: &mut Vec<OutboundCmd>,
) -> Option<EntitySnapshot> {
    let l = &mut state.sim.living;
    let b = &mut l.bots[slot];
    crate::game_server::bots::buffs::recompute_visible(b, world, &mut l.bot_visibility);
    let id = b.id;
    let entity = u32::try_from(id).ok()?;
    let mut s = state.hot_world.get_entity(entity)?;
    let hp_limit = b.max_hp.max(1.) as f32;
    let mp_limit = b.max_mp.max(1.) as f32;
    if (s.max_hp,s.max_mp) == (hp_limit,mp_limit) { return None; }
    s.max_hp = hp_limit;
    s.max_mp = mp_limit;
    s.hp = s.hp.min(hp_limit);
    s.mp = s.mp.min(mp_limit);
    if !state.hot_world.set_vitals(entity,s.hp,hp_limit,s.mp,mp_limit,s.cp,s.max_cp) {
        return None;
    }
    b.hp = (s.hp as f64).min(b.max_hp);
    b.mp = (s.mp as f64).min(b.max_mp);
    if announce {
        let pkt = build_vitals_status_update(id as i32,b.hp,b.max_hp,b.mp,b.max_mp,
            s.cp.into(),s.max_cp.into());
        broadcast_bot_packet_in_state(state,id,&pkt,out);
    }
    Some(s)
}

#[cfg(test)]
#[test]
fn a_direction_from_the_leader_changes_the_pending_buff_choice() {
    use super::tests::companion;
    use crate::game_server::{bots::companions::speech, clan::tests::spawn_clan_player};
    let (_dir, rt) = teleport::tests::setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let id = companion(&rt, &mut s, 16, 1000., 1000.);
    let slot = s.sim.living.by_id[&id];
    let player = spawn_clan_player(&rt, &mut s, 2, "patient", "Patient", 60);
    s.hot_world.set_position(player as u32, 120080., 120000., -3000.);
    s.hot_world.set_vitals(player as u32, 900., 1000., 800., 1000., 0., 0.);
    s.sim.parties = Default::default();
    let pid = s.sim.parties.insert_test_party(player, 0, &[(player, "Patient"), (id, "Medic")]);
    s.sessions.get_mut(&2).unwrap().party_id = Some(pid);
    let now = s.epoch_now_ms() as u64;
    let first = select(&rt.world_data, &s, slot, now, now).unwrap().0.spell.template;
    speech::direct_message(&rt, &mut s, 2, id, &format!("buff deny {}", first.id), &mut vec![]);
    let next = select(&rt.world_data, &s, slot, now, now);
    assert!(next.as_ref().is_none_or(|(c, _)| c.spell.template.key != first.key));
    let deadline = s.sim.living.bot_visibility.orders.overlay(id).unwrap().until;
    s.sim.living.bot_visibility.orders.expire_policies(deadline);
    assert_eq!(select(&rt.world_data, &s, slot, now, now).unwrap().0.spell.template.id, first.id);
}
