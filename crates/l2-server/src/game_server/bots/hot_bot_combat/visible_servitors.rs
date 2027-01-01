//! Hot adapter for bot-owned servitors. The native NPC controller handles
//! movement, stun, melee, AoI, combat packets and disappearance. No session,
//! fake connection, inventory row or persistent pet collar is created.
use super::*;
use crate::game_server::bots::servitors::{self as pet, Life};
use crate::game_server::summon::{self, SummonControlMode as Mode};

pub(in crate::game_server) fn radius(state: &WorldState, id: i64) -> f64 {
    state
        .sim
        .living
        .bot_visibility
        .view_pve_snapshot(id)
        .map_or(10., |s| s.radius)
}

fn active(state: &WorldState, owner: i64) -> Option<u32> {
    let id = *state.npc_world.owner_to_summon.get(&owner)?;
    state
        .npc_world
        .summons
        .get(&id)
        .is_some_and(|s| s.bot_servitor && s.owner_char_id == owner)
        .then_some(id)
}

pub(in crate::game_server) fn died(state: &mut WorldState, owner: i64, id: u32) {
    if state.npc_world.owner_to_summon.get(&owner) != Some(&id) {
        return;
    }
    let l = &mut state.sim.living;
    if let Some(&slot) = l.by_id.get(&owner)
        && l.bots[slot].servitor.take().is_some()
    {
        l.work.servitor_deaths += 1;
    }
}

fn range(state: &mut WorldState, owner: i64, target: u32, reach: f64) -> bool {
    let (Some(a), Some(b)) = (
        state.hot_world.get_entity(owner as u32),
        state.hot_world.get_entity(target),
    ) else {
        return false;
    };
    (a.x - b.x).hypot(a.y - b.y) as f64 <= reach.max(40.) + radius(state, owner)
        && (a.z - b.z).abs() <= 500.
        && state
            .geodata
            .has_line_of_sight(support::point(&a), support::point(&b))
}

// The hot world already regenerates NPC vitals. Only this interval's
// lifetime and any paid, in-range heal are added to the live snapshot.
pub(in crate::game_server) fn observe(
    world: &LoadedWorldData,
    state: &mut WorldState,
    owner: i64,
    id: u32,
    wall: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(&idx) = state.sim.living.by_id.get(&owner) else {
        return false;
    };
    let Some(summon) = state.npc_world.summons.get(&id) else {
        return false;
    };
    if !summon.bot_servitor || summon.owner_char_id != owner {
        return false;
    }
    let Some(snap) = state.hot_world.get_entity(id) else {
        return false;
    };
    let now = state.sim.epoch_origin_ms.saturating_add(wall as i64);
    let b = &state.sim.living.bots[idx];
    if snap.flags & FLAG_ALIVE == 0 || snap.hp <= 0. || b.dead {
        died(state, owner, id);
        return false;
    }
    let Some(p) = &b.servitor else { return false };
    let combat = summon.control_mode == Mode::Attack;
    let next = summon.next_attack_ms.saturating_sub(wall);
    let land = p.heal_at > 0 && p.heal_at <= now;
    let reach = p.heal_range;
    let cancel = land && !range(state, owner, id, reach);
    let b = &mut state.sim.living.bots[idx];
    let p = b.servitor.as_mut().expect("bot has an active servitor");
    if cancel {
        p.heal = 0.;
        p.heal_at = 0
    }
    p.hp = snap.hp as f64;
    p.mp = snap.mp as f64;
    p.ready = now.saturating_add(next as i64);
    if !p.update(world, now, combat, false) {
        b.servitor = None;
        return false;
    }
    if let Some(s) = state.npc_world.summons.get_mut(&id) {
        s.time_remaining_ms = p.left;
    }
    if land && p.hp as f32 > snap.hp {
        let hp = (p.hp as f32).min(snap.max_hp);
        let _ = state.hot_world.set_vitals(
            id,
            hp,
            snap.max_hp,
            snap.mp,
            snap.max_mp,
            snap.cp,
            snap.max_cp,
        );
        let packet = build_vitals_status_update(
            id as i32,
            hp.into(),
            snap.max_hp.into(),
            snap.mp.into(),
            snap.max_mp.into(),
            0.,
            0.,
        );
        aoi::broadcast_to_npc_viewers(state, id, None, &packet, out);
    }
    if state.sim.living.bots[idx]
        .servitor
        .as_ref()
        .is_some_and(|p| !p.enchantments.is_empty())
    {
        maintain(state, idx, id, now, wall, false, out);
    }
    state.sim.living.bot_visibility.is_tracked(owner) && !state.char_to_conn.contains_key(&owner)
}

pub(in crate::game_server::bots) fn hide(
    world: &LoadedWorldData,
    state: &mut WorldState,
    owner: i64,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(id) = active(state, owner) else {
        return;
    };
    let wall = state.now_ms();
    observe(world, state, owner, id, wall, out);
    summon::unsummon_by_id(state, id, out);
    state.sim.living.work.servitor_handoffs += 1;
}

pub(in crate::game_server::bots) fn show(
    world: &LoadedWorldData,
    state: &mut WorldState,
    idx: usize,
    now: u64,
    wall: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let b = &mut state.sim.living.bots[idx];
    let owner = b.id;
    if b.dead
        || state.char_to_conn.contains_key(&owner)
        || state.npc_world.owner_to_summon.contains_key(&owner)
    {
        return;
    }
    let Some(p) = b.servitor.as_mut() else { return };
    if !p.elapse(world, now as i64, false) {
        b.servitor = None;
        return;
    }
    if !p.active(now as i64) {
        return;
    }
    let Some(def) = world.skill_def(p.skill) else {
        b.servitor = None;
        return;
    };
    let Some(lv) = def.resolve_level_def(p.rank) else {
        b.servitor = None;
        return;
    };
    let resume = summon::ServitorVitals {
        hp: p.hp,
        mp: p.mp,
        left: p.left,
        next_attack: wall
            .saturating_add(p.ready.max(p.disabled).saturating_sub(now as i64).max(0) as u64),
    };
    p.hate = 0.;
    let template = p.npc;
    let name = b.name.clone();
    let head = state.sim.living.bot_visibility.tracked_head(owner);
    let params = (name, head, radius(state, owner));
    if let Some(id) = summon::place_servitor(
        world,
        state,
        None,
        owner,
        params,
        def,
        lv,
        template,
        wall,
        state.npc_world.aoi_radius,
        Some(resume),
        out,
    ) {
        maintain(state, idx, id, now as i64, wall, true, out);
        state.sim.living.work.servitor_handoffs += 1;
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::game_server) fn hit(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    owner: i64,
    id: u32,
    target: u32,
    damage: i32,
    wall: u64,
    packet: &[u8],
    out: &mut Vec<OutboundCmd>,
) -> i32 {
    let now = state.sim.epoch_origin_ms.saturating_add(wall as i64).max(0) as u64;
    if active(state, owner) != Some(id)
        || !is_huntable_mob(world, state, owner as u32, target, now)
        || !state
            .sim
            .living
            .bot_visibility
            .pve
            .get(&owner)
            .is_some_and(|p| p.target_npc_id == Some(target))
    {
        return 0;
    }
    let (dealt, _) = rewards::apply_source(
        world,
        store,
        state,
        owner,
        id,
        target,
        damage,
        false,
        now,
        wall,
        Some(packet),
        out,
    );
    if dealt > 0 {
        state.sim.living.work.servitor_hits += 1;
    }
    dealt
}

// Do not hold a target after the owner loses it, teleports or starts a
// different activity. The summon controller stops the leg and follows.
pub(super) fn sync_order(
    state: &mut WorldState,
    owner: i64,
    wall: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(id) = active(state, owner) else {
        return;
    };
    let s = &state.npc_world.summons[&id];
    let target = state
        .sim
        .living
        .bot_visibility
        .pve
        .get(&owner)
        .and_then(|p| p.target_npc_id);
    if s.control_mode == Mode::Attack && (target.is_none() || target != s.attack_target_id) {
        summon::start_follow_owner(state, id, wall, out);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn engage(
    state: &mut WorldState,
    idx: usize,
    target: u32,
    offense: Option<&crate::game_server::bots::tactics::Attack>,
    now: u64,
    wall: u64,
    dist: f64,
) -> bool {
    let b = &state.sim.living.bots[idx];
    let owner = b.id;
    if b.profile
        .as_ref()
        .and_then(|p| p.tactics.servitors.as_ref())
        .is_some_and(|k| k.corpse)
    {
        state
            .sim
            .living
            .bot_visibility
            .pve
            .entry(owner)
            .or_default()
            .last_corpse_candidate = Some((target, now));
    }
    let Some(id) = active(state, owner) else {
        return false;
    };
    if dist > 1250. {
        return false;
    }
    let Some(target_snap) = state.hot_world.get_entity(target) else {
        return false;
    };
    let Some(pet_snap) = state.hot_world.get_entity(id) else {
        return false;
    };
    let was = state.npc_world.summons[&id].attack_target_id;
    if was != Some(target) {
        if !state
            .geodata
            .can_walk_straight(support::point(&pet_snap), support::point(&target_snap))
        {
            return false;
        }
        let s = state.npc_world.summons.get_mut(&id).expect("summon was resolved for this action");
        s.control_mode = Mode::Attack;
        s.follow_owner = false;
        s.attack_target_id = Some(target);
        s.attack_force = false;
        if let Some(n) = state.npc_world.npcs.get_mut(&id) {
            n.state_attack = true;
        }
        let _ = state.hot_world.stop_movement(id);
    }
    if b.party_id.is_some() || b.activity == "party_companion" || b.observing_raid.is_some() {
        return false;
    }
    let Some(prof) = b.profile.as_ref() else {
        return false;
    };
    let mob = &state.npc_world.npcs[&target];
    let pet = &state.npc_world.npcs[&id];
    let on_owner = mob.combat.is_none_or(|c| c.target_id == owner as u32);
    let hate = |entity| state.npc_world.get_npc_hate(target, entity);
    let next = pet::expected_owner(
        offense,
        prof.stats.p_atk,
        prof.stats.m_atk,
        mob.template.p_def,
        mob.template.m_def,
    );
    let able = l2_hot_combat_core::can_attack(&effects::npc_impairments(state, id, wall));
    l2_bot_ai_core::combat_policy::pet_tank_owner_waits(
        able,
        on_owner,
        hate(owner as u32),
        hate(id),
        next,
        pet::expected_melee(pet.template.p_atk, mob.template.p_def),
    )
}

pub(super) fn rest(
    world: &LoadedWorldData,
    state: &WorldState,
    idx: usize,
    now: u64,
) -> Option<l2_bot_ai_core::combat_policy::PetRestView> {
    let bot = &state.sim.living.bots[idx];
    let pet = bot.servitor.as_ref()?;
    if !pet.active(now as i64) {
        return None;
    }
    let n = world.npc_templates.get(&pet.npc)?;
    let k = bot.profile.as_ref()?.tactics.servitors.as_ref()?;
    l2_bot_ai_core::combat_policy::pet_heal_rest_view(
        false,
        k.choose(true, bot.hp, bot.mp, |id| bot.buffs.available(id, now))
            .is_some(),
        pet.hp,
        n.max_hp,
    )
}

pub(super) fn tend(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    idx: usize,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let b = &state.sim.living.bots[idx];
    if !b.buffs.can_cast(now, true) { return false; }
    let id = b.id;
    let Some(kit) = b
        .profile
        .as_ref()
        .and_then(|p| p.tactics.servitors.as_ref())
    else {
        return false;
    };
    let Some(pve) = state.sim.living.bot_visibility.pve.get(&id) else {
        return false;
    };
    if pve.casting() || pve.resting || pve.next_action_ms > now || b.dead || b.errand.is_some() {
        return false;
    }
    let Some(own) = state.hot_world.get_entity(id as u32) else {
        return false;
    };
    let mut enchant = None;
    let mut healing = false;
    let (spell, target) = if let Some(p) = &b.servitor {
        if !p.active(now as i64)
            || p.heal_at > 0
            || p.enchantments.iter().any(|e| e.release > now as i64)
        {
            return true;
        }
        let Some(target) = active(state, id) else {
            return false;
        };
        let Some(s) = state.hot_world.get_entity(target) else {
            return false;
        };
        let wants = l2_bot_ai_core::combat_policy::pet_heal_wants(s.hp.into(), s.max_hp.into());
        if let Some(h) = wants
            .then(|| {
                kit.choose(true, own.hp as f64, own.mp as f64, |skill| {
                    b.buffs.available(skill, now)
                })
            })
            .flatten()
        {
            healing = true;
            (h, target)
        } else {
            // No maintenance in the attack rotation or before the first
            // search at a new camp. Cast at most one missing effect.
            if pve.target_npc_id.is_some() || pve.empty_scans == 0 || kit.enchants.is_empty() {
                return false;
            }
            let wall = state.now_ms();
            let effects = state
                .npc_world
                .npc_effects
                .get(&target)
                .map_or(&[][..], |v| v.as_slice());
            let Some(selected) = kit.enchants.iter().find(|e| {
                let c = e.spell;
                c.mp <= own.mp as f64
                    && c.hp < own.hp as f64
                    && b.buffs.available(c.id, now)
                    && !e.covered(effects, wall)
            }) else {
                return false;
            };
            enchant = Some(selected.clone());
            (selected.spell, target)
        }
    } else {
        let Some(spell) = kit.choose(false, own.hp as f64, own.mp as f64, |s| {
            b.buffs.available(s, now)
        }) else {
            return false;
        };
        let target = if kit.corpse {
            let Some((npc, at)) = pve.last_corpse_candidate else {
                return false;
            };
            if now.saturating_sub(at) > 15_000
                || !state
                    .npc_world
                    .npcs
                    .get(&npc)
                    .is_some_and(|n| n.dead && n.template.is_attackable())
            {
                return false;
            }
            npc
        } else {
            if state.npc_world.owner_to_summon.contains_key(&id) {
                return false;
            }
            if b.party_id.is_none()
                && b.activity == "hunting"
                && b.observing_raid.is_none()
                && let Some(t) = pve.target_npc_id
                && let Some(mob) = state
                    .npc_world
                    .npcs
                    .get(&t)
                    .filter(|n| !n.dead && n.combat.is_some_and(|c| c.target_id == id as u32))
                && let Some(enemy) = state.hot_world.get_entity(t)
            {
                if pve
                    .finish_without_pet
                    .is_some_and(|(target, until)| target == t && now < until)
                {
                    return false;
                }
                if field::wins_alone(
                    world,
                    b,
                    own.hp.into(),
                    own.mp.into(),
                    &mob.template,
                    enemy.hp.into(),
                ) {
                    state
                        .sim
                        .living
                        .bot_visibility
                        .pve
                        .get_mut(&id)
                        .expect("visible bot has PvE state")
                        .finish_without_pet = Some((t, now + 1000));
                    return false;
                }
            }
            id as u32
        };
        (spell, target)
    };
    if target != id as u32 && !range(state, id, target, spell.range) {
        return false;
    }
    let b = &mut state.sim.living.bots[idx];
    let mut delay = spell.ms;
    let shot = if enchant.is_some() || healing {
        b.charge_visible_hunt(true)
    } else {
        Default::default()
    };
    if let Some(buff) = enchant {
        if shot.spiritshot {
            delay = spell.charged_ms;
        }
        let p = b.servitor.as_mut().expect("bot has an active servitor");
        p.enchantments.retain(|e| e.skill != spell.id);
        p.enchantments
            .push(pet::Enchantment::begin(&buff, now as i64 + delay));
        state.sim.living.work.servitor_buffs += 1;
    } else if healing {
        if shot.spiritshot {
            delay = spell.charged_ms;
        }
        let p = b.servitor.as_mut().expect("bot has an active servitor");
        p.heal = l2_cold_world_core::hit_rules::calc_heal_amount(
            spell.power,
            shot.spiritshot,
            shot.blessed_spiritshot,
        );
        p.heal_at = now as i64 + delay;
        p.heal_range = spell.range;
        state.sim.living.work.servitor_heals += 1;
    } else {
        let Some(p) = Life::begin(world, spell, now as i64) else {
            return false;
        };
        b.servitor = Some(p);
        state.sim.living.work.servitor_casts += 1;
    }
    b.buffs
        .reserve(spell.id, now, spell.reuse.max(delay) as u64);
    b.buffs.reserve(
        crate::game_server::bots::recovery::ACTION_LOCK,
        now,
        delay as u64,
    );
    let pve = state.sim.living.bot_visibility.pve.get_mut(&id).expect("visible bot has PvE state");
    pve.servitor_cast = true;
    pve.next_action_ms = now + delay as u64;
    if !healing && spell.npc > 10 {
        pve.last_corpse_candidate = None;
    }
    let (x, y, z) = support::point(&own);
    emit_stop_move_if_moving(state, id, x, y, z, 0, now, out);
    super::emit_bot_shot_charge(state, idx, shot, out);
    let pkt = encode_skill_started(
        id as i32,
        target as i32,
        spell.id as i32,
        spell.rank,
        delay as i32,
        spell.reuse as i32,
        x,
        y,
        z,
    );
    broadcast_bot_packet_in_state(state, id, &pkt, out);
    support::set_vitals(
        world,
        store,
        state,
        id,
        own.hp as f64 - spell.hp,
        own.mp as f64 - spell.mp,
        out,
    );
    true
}

/// Only effects paid by this owner follow this pet. Forget dispelled or
/// superseded effects; they must never come back on the next visibility change.
fn maintain(
    state: &mut WorldState,
    idx: usize,
    id: u32,
    now: i64,
    wall: u64,
    returning: bool,
    out: &mut Vec<OutboundCmd>,
) {
    let b = &mut state.sim.living.bots[idx];
    let owner = b.id;
    let Some(p) = &mut b.servitor else { return };
    let mut queue = std::mem::take(&mut p.enchantments);
    queue.retain_mut(|e| {
        if e.until <= now {
            return false;
        }
        if e.release > now {
            return true;
        }
        if e.landed && !returning {
            return state.npc_world.npc_effects.get(&id).is_some_and(|fx| {
                fx.iter().any(|v| {
                    v.id == e.skill
                        && v.level == e.rank
                        && v.source_id == owner as u32
                        && v.expires_at_ms.is_none_or(|t| t > wall)
                })
            });
        }
        if !returning && !range(state, owner, id, e.range) {
            return false;
        }
        let Some(mut effect) = e.template.as_deref().cloned() else {
            return false;
        };
        effect.source_id = owner as u32;
        effect.expires_at_ms = Some(wall.saturating_add((e.until - now) as u64));
        e.landed = effects::apply_built_effect_to_npc(
            state,
            owner as u32,
            id,
            effect,
            wall,
            state.npc_world.show_monster_level,
            out,
        );
        e.landed
    });
    if let Some(p) = &mut state.sim.living.bots[idx].servitor {
        p.enchantments = queue
    }
}

#[cfg(test)]
mod tests;
