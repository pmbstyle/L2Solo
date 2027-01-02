//! Siege-only actions. A party heal or a spell already in flight finishes
//! before another action can start. Invalidated casts never mint a flag or
//! transfer a castle, and the flag cost is spent only after a valid landing.
use super::super::{
    bot_visibility::broadcast_bot_packet_in_state as emit, hot_bot_combat::set_actor_vitals,
    loot::Bag,
};
use super::*;
use crate::game_server::OutboundCmd;
use fight::{Action, distance, location};
use l2_c4_protocol::game_responses::{
    encode_attack, encode_magic_skill_canceld, encode_magic_skill_launched, encode_skill_started,
};

#[derive(Clone, Copy)]
pub(super) struct Cast {
    pub skill: u32,
    target: u32,
    origin: Point,
    pub release: u64,
}

fn defer(s: &mut WorldState, id: i64, until: u64) {
    if let Some(p) = s.sim.living.bot_visibility.pve.get_mut(&id) {
        p.next_action_ms = p.next_action_ms.max(until);
    }
}

fn strike(s: &mut WorldState, idx: usize, target: u32, now: u64, out: &mut Vec<OutboundCmd>) {
    let b = &s.sim.living.bots[idx];
    let id = b.id;
    let Some(d) = s.npc_world.siege_runtime.doors.get(&target) else {
        return;
    };
    let here = location(b);
    if !goals::hand(b)
        || d.open
        || d.is_destroyed()
        || d.invulnerable
        || !matches!(castle::active_siege_participant(s,b.clan_id,here.0 as f64,here.1 as f64,here.2 as f64),
             Some((cid,castle::SiegeFaction::Attacker)) if cid==d.castle_id)
    {
        return;
    }
    let Some(p) = &b.profile else { return };
    let aim = (d.x as i32, d.y as i32, d.z as i32);
    if distance(here, aim) > p.attack_range.max(56.) + 64. {
        return;
    }
    let (def, power, cycle) = (
        d.p_def.max(1) as f64,
        p.stats.p_atk,
        p.swing_ms.max(300) as u64,
    );
    let charged = s.sim.living.bots[idx].charge_attack(false).soulshot;
    let damage =
        l2_hot_combat_core::c4_calc_melee_damage(power, 0., def, false, charged, 0., 1., 0., 0.5)
            .round()
            .max(1.) as i32;
    let hit = encode_attack(
        id as i32,
        target as i32,
        damage,
        if charged { 0x10 } else { 0 },
        here.0,
        here.1,
        here.2,
        &[],
    );
    if castle::apply_damage_to_door_with_pre_attack(
        s,
        id as u32,
        target,
        damage,
        Some((id as u32, id as u32, &hit)),
        out,
    ) > 0
    {
        s.sim.living.work.hot_swings += 1;
    }
    defer(s, id, now.saturating_add(cycle));
}

fn land(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    s: &mut WorldState,
    idx: usize,
    cast: Cast,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let b = &s.sim.living.bots[idx];
    let id = b.id;
    if distance(cast.origin, location(b)) > 8. || b.dead || b.hp <= 0. {
        return false;
    }
    if castle::weapons::is_engine(cast.skill) {
        if !engine::land(world, s, idx, cast.skill, cast.target, out) {
            return false;
        }
        emit(
            s,
            id,
            &encode_magic_skill_launched(id as i32, cast.skill as i32, 1, &[id as i32]),
            out,
        );
        return true;
    }
    let mut cost = Bag::default();
    if cast.skill == rules::HEADQUARTERS as u32 && !cost.spend(b, 2131, 300) {
        return false;
    }
    let caster = castle::SiegeCaster::Bot(id as u32);
    if castle::validate_siege_skill_target_for(world, store, s, caster, cast.skill, cast.target)
        .is_err()
    {
        return false;
    }
    if castle::apply_siege_skill_landing_for(world, store, s, caster, cast.skill, cast.target, out)
        .is_err()
    {
        return false;
    }
    let l = &mut s.sim.living;
    l.bots[idx].spend_bag(cost);
    let clan = l.bots[idx].clan_id;
    if cast.skill == rules::HEADQUARTERS as u32 {
        if let Some(m) = l.siege.member_mut(id) {
            m.flag_tried = true;
        }
        l.push_event(
            "siege",
            format!("Clan {clan} erected headquarters"),
            now as i64,
            5,
        );
    } else {
        let cid = s.npc_world.siege_runtime.artifact_by_object_id[&cast.target];
        let verb = if s
            .sim
            .sieges
            .iter()
            .any(|c| c.id == cid && c.owner_clan_id == Some(clan))
        {
            "captured"
        } else {
            "engraved a seal at"
        };
        l.push_event(
            "siege",
            format!("Clan {clan} {verb} {}", castle::castle_name(cid)),
            now as i64,
            6,
        );
    }
    let pkt = encode_magic_skill_launched(id as i32, cast.skill as i32, 1, &[cast.target as i32]);
    emit(s, id, &pkt, out);
    true
}

/// Returns true when the siege consumed this actor's action slot.
pub(in crate::game_server::bots) fn act(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    s: &mut WorldState,
    idx: usize,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let b = &s.sim.living.bots[idx];
    let id = b.id;
    let Some(member) = s.sim.living.siege.member(id) else {
        return true;
    };
    let action = member.action;
    if let Some(cast) = member.cast {
        if now < cast.release && distance(cast.origin, location(b)) <= 8. {
            return true;
        }
        s.sim.living.siege.member_mut(id).expect("caster is a siege participant").cast = None;
        if now < cast.release || !land(world, store, s, idx, cast, now, out) {
            emit(s, id, &encode_magic_skill_canceld(id as i32), out);
        }
        defer(s, id, now.saturating_add(750));
        return true;
    }
    if matches!(action, Action::Wait | Action::Npc(_)) {
        return false;
    }
    if !s
        .sim
        .living
        .bot_visibility
        .pve
        .get(&id)
        .is_some_and(|p| now >= p.next_action_ms)
    {
        return true;
    }
    let (skill, target, duration, mp) = match action {
        Action::Engine(target, post) if member.engineer => {
            let Some((skill, duration, mp)) =
                engine::operate(world, s, idx, target, post, now, out)
            else {
                defer(s, id, now.saturating_add(1000));
                return true;
            };
            (skill, target, duration, mp)
        }
        Action::Door(target) => {
            strike(s, idx, target, now, out);
            return true;
        }
        Action::Flag if b.spare(2131) >= 300 => (rules::HEADQUARTERS as u32, id as u32, 4000, 30.),
        Action::Seal(t) => (rules::SEAL as u32, t, SEAL_MS as u64, 50.),
        _ => return false,
    };
    let Some(snap) = s.hot_world.get_entity(id as u32) else {
        return true;
    };
    let b = &s.sim.living.bots[idx];
    if (snap.mp as f64) < mp || b.mp < mp {
        return false;
    }
    let origin = location(b);
    let engine = castle::weapons::is_engine(skill);
    if !engine
        && castle::validate_siege_skill_target_for(
            world,
            store,
            s,
            castle::SiegeCaster::Bot(id as u32),
            skill,
            target,
        )
        .is_err()
    {
        defer(s, id, now.saturating_add(1000));
        return false;
    }
    if !set_actor_vitals(
        world,
        store,
        s,
        id,
        snap.hp as f64,
        snap.mp as f64 - mp,
        out,
    ) {
        return true;
    }
    s.sim.living.siege.member_mut(id).expect("caster is a siege participant").cast = Some(Cast {
        skill,
        target,
        origin,
        release: now.saturating_add(duration),
    });
    let reuse = if engine {
        world.skill_def(skill).map_or(0, |d| d.reuse.max(0))
    } else {
        0
    };
    if engine {
        s.sim.living.bots[idx]
            .buffs
            .reserve(skill, now, duration.max(reuse as u64));
    }
    let pkt = encode_skill_started(
        id as i32,
        if engine { id as i32 } else { target as i32 },
        skill as i32,
        1,
        duration as i32,
        reuse,
        origin.0,
        origin.1,
        origin.2,
    );
    emit(s, id, &pkt, out);
    true
}
