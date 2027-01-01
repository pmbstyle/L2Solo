//! Learned direct attacks. Charge once, validate the actual target at release,
//! and use the player hit resolver, including magic failures and physical crits.
use super::*;
use crate::game_server::{
    blow_skills::BlowResult,
    bots::tactics::{Attack, blow},
    damage_modifiers, skills,
};
use l2_hot_combat_core::shots::{LoadedShots, action_shot_kind};
use l2_hot_world_core::EntitySnapshot;
mod area;
mod aura;
pub(super) use area::controlled_guard;

pub(super) fn hate_aura(
    w: &LoadedWorldData,
    s: &mut WorldState,
    idx: usize,
    from: &EntitySnapshot,
    now: u64,
) -> Option<Attack> {
    aura::ready(w, s, idx, from, now)
}

pub(super) fn protect_party(
    state: &WorldState,
    b: &crate::game_server::bots::living_world::BotState,
    target: u32,
) -> bool {
    let Some(npc) = state.npc_world.npcs.get(&target) else {
        return false;
    };
    if npc.template.raid_boss && state.sim.parties.auxiliary_member(b.id) {
        return false;
    }
    if !npc.template.is_attackable() || npc.dead {
        return false;
    }
    if b.activity == "siege" {
        // An assigned guard may be pulled before it hits a party member.
        // Never spend aggression on doors, towers, or a guard already held.
        return state
            .npc_world
            .siege_runtime
            .guard_by_object_id
            .contains_key(&target)
            && super::super::siege::target_allowed(state, b, target)
            && npc.combat.is_none_or(|c| i64::from(c.target_id) != b.id);
    }
    if let Some(order) = state.sim.living.bot_visibility.party_raids.order(b.id) {
        return order.taunt
            && order.target() == Some(target)
            && npc.combat.is_none_or(|c| {
                i64::from(c.target_id) != b.id && may_assist(state, b.id, i64::from(c.target_id))
            });
    }
    if let Some(c) = npc.combat {
        let victim = i64::from(c.target_id);
        return victim != b.id && may_assist(state, b.id, victim);
    }
    b.observing_raid.is_some()
        || (b.activity == "party_companion" && mob_engaged_by_party_human(state, target, b.id))
}

#[derive(Clone, Copy)]
pub(super) struct BotPvePendingSkill {
    shots: LoadedShots,
    target_npc_id: u32,
    pub(super) land_at_ms: u64,
    attack: Attack,
}

impl BotPvePendingSkill {
    pub(super) fn magic(&self) -> bool {
        self.attack.skill.magic
    }

    pub(super) fn taunt_target(self) -> Option<u32> {
        (self.attack.skill.skill_id == 28).then_some(self.target_npc_id)
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn begin(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    slot: usize,
    target: u32,
    attack: Attack,
    from: &EntitySnapshot,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let b = &mut state.sim.living.bots[slot];
    let id = b.id;
    let s = attack.skill;
    if !b.buffs.can_cast(now, s.magic) { return; }
    let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&id) else {
        return;
    };
    let shots = if action_shot_kind(s.magic, attack.ss_boost).is_some() {
        b.charge_visible_hunt(s.magic)
    } else {
        LoadedShots::default()
    };
    let delay = attack.delay(shots) as u64;
    let land_at_ms = now.saturating_add(delay);
    b.buffs
        .reserve(s.skill_id, now, delay.max(attack.reuse as u64));
    if s.skill_id == 28 {
        state
            .sim
            .living
            .bot_visibility
            .party_raids
            .taunt_started(id, target, now);
    }
    pve.pending_skill = Some(BotPvePendingSkill {
        shots,
        target_npc_id: target,
        land_at_ms,
        attack,
    });
    // Reuse belongs to the skill. Other ranks, healing or normal attacks
    // are available once this cast has landed.
    pve.next_action_ms = land_at_ms;
    super::emit_bot_shot_charge(state, slot, shots, out);
    let (x, y, z) = support::point(from);
    let packet = encode_skill_started(
        id as i32,
        if s.skill_id == 18 || attack.conditions.flow.focus {
            id as i32
        } else {
            target as i32
        },
        s.skill_id as i32,
        s.level,
        delay.min(i32::MAX as u64) as i32,
        attack.reuse.min(i32::MAX as i64) as i32,
        x,
        y,
        z,
    );
    if s.skill_id != 18 && !attack.conditions.flow.focus && !attack.conditions.area.is_some_and(|a| a.centered_on_caster()) {
        super::competition::accepted(Some(world),state,id as u32,target);
    }
    broadcast_bot_packet_in_state(state, id, &packet, out);
    support::set_vitals(
        world,
        store,
        state,
        id,
        f64::from(from.hp) - attack.hp,
        f64::from(from.mp) - s.mp_cost,
        out,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn land(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    id: i64,
    entity: u32,
    pending: BotPvePendingSkill,
    level: i32,
    now: u64,
    wall: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let a = pending.attack;
    let s = a.skill;
    let target = pending.target_npc_id;
    let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&id) else {
        return;
    };
    if now < pending.land_at_ms
        || !pve.pending_skill.is_some_and(|live| {
            live.land_at_ms == pending.land_at_ms
                && live.target_npc_id == target
                && live.attack.skill.skill_id == s.skill_id
                && live.attack.skill.level == s.level
        })
    {
        return;
    }
    pve.pending_skill = None;
    let flow = a.conditions.flow;
    if flow.focus {
        let Some(&slot) = state.sim.living.by_id.get(&id) else {
            return;
        };
        let caster = &mut state.sim.living.bots[slot];
        if caster.dead
            || caster.hp <= 0.
            || !caster
                .profile
                .as_ref()
                .and_then(|p| p.tactics.focus.as_deref())
                .is_some_and(|f| f.skill.skill_id == s.skill_id && f.skill.level == s.level)
        {
            return;
        }
        flow.resolve(&mut caster.buffs.charges, now);
        crate::game_server::combat::grand::skill_seen(world, state, id as u32, s.skill_id, s.level);
        let packet =
            encode_magic_skill_launched(id as i32, s.skill_id as i32, s.level, &[id as i32]);
        broadcast_bot_packet_in_state(state, id, &packet, out);
        state.sim.living.work.focus_casts += 1;
        return;
    }
    if s.skill_id == 18 {
        aura::land(world, state, id, a, now, wall, out);
        return;
    }
    let Some((from, to)) = state
        .hot_world
        .get_entity(entity)
        .zip(state.hot_world.get_entity(target))
        .filter(|(f, t)| {
            is_huntable_mob(world, state, entity, target, now)
                && distance_2d(f.x as f64, f.y as f64, t.x as f64, t.y as f64) <= a.effect_range
                && state
                    .geodata
                    .has_line_of_sight(support::point(f), support::point(t))
        })
    else {
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&id) {
            pve.clear_target();
            pve.next_action_ms = now.saturating_add(PVE_RECHECK_MS);
        }
        return;
    };
    if s.skill_id == 28 {
        use crate::game_server::combat;
        use l2_skills_core::lifecycle::aggro_hate_for_skill;
        let Some(slot) = state.sim.living.by_id.get(&id).copied() else {
            return;
        };
        if !protect_party(state, &state.sim.living.bots[slot], target) {
            return;
        }
        let level = state.npc_world.npcs[&target].template.level.max(1) as i64;
        let hate = aggro_hate_for_skill(s.power.round() as i64, level);
        if hate <= 0 {
            return;
        }
        crate::game_server::combat::grand::skill_seen(world, state, id as u32, s.skill_id, s.level);
        let pkt =
            encode_magic_skill_launched(id as i32, s.skill_id as i32, s.level, &[target as i32]);
        broadcast_bot_packet_in_state(state, id, &pkt, out);
        state.npc_world.record_npc_hate(target, entity, hate as f64);
        combat::enter_npc_combat_skip_aggro(state, target, entity, wall, out);
        combat::retarget_npc_after_aggro_change(state, target, wall, out);
        state.sim.living.work.hot_spells += 1;
        state.sim.living.work.hot_taunts += 1;
        return;
    }
    let splash = a
        .conditions
        .area
        .map(|shape| area::victims(world, state, &from, &to, shape, a.conditions.undead, now));
    if splash.as_ref().is_some_and(Vec::is_empty) {
        return;
    }
    let mob = &state.npc_world.npcs[&target].template;
    let Some(&slot) = state.sim.living.by_id.get(&id) else {
        return;
    };
    if !a
        .conditions
        .release(&mut state.sim.living.bots[slot], mob.undead)
    {
        return;
    }
    let Some(factor) = flow.resolve(&mut state.sim.living.bots[slot].buffs.charges, now) else {
        return;
    };
    if flow.need > 0 {
        state.sim.living.work.charge_spenders += 1;
    }
    state.sim.living.work.arrows_used += u64::from(a.conditions.arrow);
    let primary = [target as i32];
    let targets = splash.as_deref().unwrap_or(&primary);
    if splash.is_some() {
        state.sim.living.work.area_casts += 1;
        state.sim.living.work.area_targets += targets.len() as u64;
    }
    // A blow can miss entirely, in which case there is no launch.
    let rolled = if let Some(spec) = a.conditions.blow {
        Some(
            match blow::hot(
                Some(world),
                state,
                id,
                entity,
                target,
                spec,
                s,
                a.base_crit_rate,
                pending.shots.soulshot,
                now,
                wall,
            ) {
                BlowResult::Miss => {
                    crate::game_server::combat::enter_npc_combat(state, target, entity, wall, out);
                    return;
                }
                BlowResult::Perfect => (1, true),
                BlowResult::Landed(value) => (value, false),
            },
        )
    } else {
        None
    };
    crate::game_server::combat::grand::skill_seen(world, state, id as u32, s.skill_id, s.level);
    let packet = encode_magic_skill_launched(id as i32, s.skill_id as i32, s.level, targets);
    broadcast_bot_packet_in_state(state, id, &packet, out);
    state.sim.living.work.hot_spells += 1;
    for &tid in targets {
        let target = tid as u32;
        let (damage, perfect) = if let Some(hit) = rolled {
            hit
        } else {
            let Some(victim) = state.npc_world.npcs.get(&target).filter(|n| !n.dead) else {
                continue;
            };
            let mob = &victim.template;
            let defense = damage_modifiers::npc_defense(
                world, state, target, mob, mob.effective_max_hp(), wall,
            );
            let Some(combat) = state.sim.living.bot_visibility.view_combat(id) else {
                continue;
            };
            let Some(terms) = damage_modifiers::target_hit_terms(state, target, wall) else {
                continue;
            };
            let modifier = damage_modifiers::target_hit_modifier(
                s.magic,
                true,
                s.trait_kind,
                combat.weapon_kind,
                &combat.damage_modifiers,
                &terms,
            );
            let (damage, _) = skills::compute_skill_damage(
                level,
                combat,
                mob.level,
                defense.m_def,
                defense.melee.p_def,
                skills::DirectSkill {
                    uses_magic_formula: s.uses_magic_formula,
                    power: a.power(from.hp.into(), from.max_hp.into()),
                    magic_level: s.magic_level,
                    level_depend: s.level_depend,
                    rolls_magic_level: s.rolls_magic,
                    base_crit_rate: a.base_crit_rate,
                },
                pending.shots,
                modifier,
                &mut state.npc_world.rng,
            );
            (damage, false)
        };
        let damage =
            crate::game_server::bots::tactics::charges::scale(damage.into(), factor) as i32;
        if damage <= 0 {
            continue;
        }
        let heal = l2_cold_world_core::hit_rules::calc_drain_heal(
            damage as f64,
            to.hp as f64,
            a.drain.0,
            a.drain.1,
        );
        if heal > 0. {
            support::set_vitals(
                world,
                store,
                state,
                id,
                f64::from(from.hp) + heal,
                f64::from(from.mp),
                out,
            );
        }
        let (dealt, killed) = rewards::apply_source(
            world, store, state, id, entity, target, damage, a.overhit, now, wall, None, out,
        );
        if a.debuff && dealt > 0 && !killed && !perfect {
            crate::game_server::bots::tactics::debuffs::on_hit(
                world, store, state, entity, target, level, s, pending.shots, wall, out,
            );
        }
        if killed && target == pending.target_npc_id {
            if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&id) {
                pve.clear_target();
                pve.next_action_ms = now.saturating_add(PVE_POST_KILL_DELAY_MS);
            }
        } else if !killed
            && dealt > 0
            && !perfect
            && let Some(lethal) = a.conditions.lethal
            && skills::apply_lethal(
                world,
                store,
                state,
                entity,
                f64::from(level),
                target,
                s.magic_level,
                lethal,
                out,
            )
            .is_some()
        {
            state.sim.living.work.lethal_strikes += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    mod archery;
    mod incoming;
    mod effects;
    mod area;
    mod blow;
    use super::*;
    use crate::game_server::{
        bots::{bot_visibility, hunting_spots, living_world::make_bot_with_class},
        teleport::tests::{setup_runtime, spawn_npc_in_world},
    };
    use l2_hot_world_core::{EntitySpec, FLAG_BOT};

    fn put(
        w: &LoadedWorldData,
        state: &mut WorldState,
        mut bot: crate::game_server::bots::living_world::BotState,
    ) -> (usize, u32) {
        let id = bot.id;
        let (x, y, z) = (120000, 120000, -3000);
        bot.activity = "hunting".into();
        bot.phase = "hot".into();
        bot.merchant_title = None;
        bot.buffs.review = u64::MAX;
        (bot.loc_x, bot.loc_y, bot.loc_z) = (x, y, z);
        let view = bot_visibility::build_bot_view_no_store(&bot, w);
        let entity = id as u32;
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: entity,
                flags: FLAG_ALIVE | FLAG_BOT,
                hp: bot.hp as f32,
                max_hp: bot.max_hp as f32,
                mp: bot.mp as f32,
                max_mp: bot.max_mp as f32,
                cp: 0.,
                max_cp: 0.,
                hp_regen: 0.,
                mp_regen: 0.,
                cp_regen: 0.,
                x: x as f32,
                y: y as f32,
                z: z as f32,
                move_speed: 120.,
                aggro_radius: 0.,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        let slot = state.sim.living.bots.len();
        state.sim.living.by_id.insert(id, slot);
        state.sim.living.bots.push(bot);
        let v = &mut state.sim.living.bot_visibility;
        v.insert_test_view(id, view);
        v.insert_test_tracked(id);
        let template = w
            .npc_templates
            .values()
            .filter(|t| t.level < 10 && hunting_spots::huntable(t, ""))
            .min_by_key(|t| t.self_id)
            .unwrap();
        let mob = spawn_npc_in_world(w, state, template.self_id, x + 12, y, z);
        state
            .sim
            .living
            .bot_visibility
            .pve
            .entry(id)
            .or_default()
            .target_npc_id = Some(mob);
        (slot, mob)
    }

    #[test]
    fn a_visible_focus_never_hits_the_mob_and_an_old_callback_cannot_consume_the_new_cast() {
        let (_dir, rt) = setup_runtime();
        let w = &rt.world_data;
        let mut state = rt.state.lock().unwrap();
        let bot = make_bot_with_class(
            w,
            &[],
            &rt.store,
            45,
            "human",
            45,
            Some(64),
            1000,
            78,
            Some(2),
            None,
            None,
        )
        .unwrap();
        let id = bot.id;
        let mp = bot.mp;
        let book = &bot.profile.as_ref().unwrap().tactics;
        let focus = **book.focus.as_ref().unwrap();
        let spender = *book.attacks.iter().find(|k| k.skill.skill_id == 6).unwrap();
        let (slot, mob) = put(w, &mut state, bot);
        let before = state.hot_world.get_entity(mob).unwrap().hp;
        let start = |s: &mut WorldState, action, now| {
            let view = s.hot_world.get_entity(id as u32).unwrap();
            begin(w, &rt.store, s, slot, mob, action, &view, now, &mut vec![]);
            s.sim.living.bot_visibility.pve[&id].pending_skill.unwrap()
        };
        let release = |s: &mut WorldState, cast: BotPvePendingSkill, now| {
            land(
                w,
                &rt.store,
                s,
                id,
                id as u32,
                cast,
                64,
                now,
                now,
                &mut vec![],
            );
        };
        let first = start(&mut state, focus, 1500);
        release(&mut state, first, first.land_at_ms - 1);
        assert!(state.sim.living.bots[slot].buffs.charges.empty());
        release(&mut state, first, first.land_at_ms);
        assert_eq!(state.sim.living.work.focus_casts, 1);
        assert_eq!(
            state.sim.living.bots[slot]
                .buffs
                .charges
                .current(first.land_at_ms),
            1
        );
        assert_eq!(state.hot_world.get_entity(mob).unwrap().hp, before);
        let strike = start(&mut state, spender, first.land_at_ms + 100);
        release(&mut state, first, strike.land_at_ms);
        assert_eq!(state.sim.living.work.focus_casts, 1);
        assert!(
            state.sim.living.bot_visibility.pve[&id]
                .pending_skill
                .is_some()
        );
        release(&mut state, strike, strike.land_at_ms);
        assert!(state.sim.living.bots[slot].buffs.charges.empty());
        assert_eq!(state.sim.living.work.charge_spenders, 1);
        assert!(
            (mp - state.sim.living.bots[slot].mp - focus.skill.mp_cost - spender.skill.mp_cost)
                .abs()
                < 1e-3
        );
        assert!(state.hot_world.get_entity(mob).unwrap().hp < before);
    }

    fn paid_attack(class: u32, magic: bool, leave_range: bool, spend_during_cast: bool) {
        let necro = class == 13;
        let (_dir, runtime) = setup_runtime();
        let w = &runtime.world_data;
        let mut state = runtime.state.lock().unwrap();
        let mut bot = make_bot_with_class(
            w,
            &[],
            &runtime.store,
            44,
            "human",
            44,
            Some(if necro { 64 } else { 14 }),
            1000,
            78,
            Some(class),
            None,
            None,
        )
        .unwrap();
        if necro {
            let p = bot.profile.as_mut().unwrap();
            p.tactics.attacks.retain(|a| a.skill.skill_id == 1148);
            assert_eq!(p.tactics.attacks.len(), 1);
            p.tactics.servitors = None;
            bot.bag.push(crate::persistence::AddItemSpec {
                self_id: 2508,
                amount: 1,
                name: "Cursed Bone".into(),
                stackable: true,
                slot: 0,
                enchant: 0,
            });
        }
        let initial_mp = bot.mp;
        let id = bot.id;
        let entity = id as u32;
        let (slot, mob) = put(w, &mut state, bot);
        let hp0 = state.hot_world.get_entity(mob).unwrap().hp;
        let tick = |st: &mut WorldState, at| {
            tick_single_bot_pve(
                w,
                &runtime.store,
                st,
                id,
                at,
                at,
                &mut Vec::new(),
                &mut BotPveBudget::unlimited(),
            );
        };
        tick(&mut state, 1500);
        let b = &state.sim.living.bots[slot];
        let pve = &state.sim.living.bot_visibility.pve[&id];
        let pending = pve.pending_skill.unwrap_or_else(|| {
            panic!(
                "class {class} role {} hp {} mp {} tactics {:?}",
                b.role,
                b.hp,
                b.mp,
                b.profile.as_ref().map(|p| &p.tactics.attacks)
            )
        });
        let a = pending.attack;
        assert_eq!(a.skill.magic, magic);
        assert!(
            b.profile
                .as_ref()
                .unwrap()
                .kit
                .skills
                .iter()
                .any(
                    |&(skill, level, _)| skill as u32 == a.skill.skill_id && level == a.skill.level
                )
        );
        assert!(a.skill.mp_cost > 0.);
        assert!((initial_mp - a.skill.mp_cost - b.mp).abs() < 1e-3);
        let spent = b.mp;
        assert!(!b.buffs.available(a.skill.skill_id, 1500));
        assert_eq!(pve.next_action_ms, pending.land_at_ms);
        tick(&mut state, pending.land_at_ms - 1);
        assert_eq!(state.hot_world.get_entity(mob).unwrap().hp, hp0);
        if necro {
            let b = &mut state.sim.living.bots[slot];
            assert_eq!(b.spare(2508), 1, "spent before release");
            if spend_during_cast {
                let mut d = crate::game_server::bots::loot::Bag::default();
                assert!(d.spend(b, 2508, 1));
                b.spend_bag(d);
            }
        }
        if leave_range {
            state.hot_world.set_position(mob, 125000., 120000., -3000.);
        }
        tick(&mut state, pending.land_at_ms);
        let after = state.hot_world.get_entity(mob).unwrap().hp;
        if leave_range || spend_during_cast {
            assert_eq!(after, hp0);
            assert_eq!(state.sim.living.work.hot_spells, 0);
        } else {
            assert!(after < hp0);
            assert_eq!(state.sim.living.work.hot_spells, 1);
            assert!(!state.npc_world.overhit_context.contains_key(&mob));
        }
        assert!(
            state.sim.living.bot_visibility.pve[&id]
                .pending_skill
                .is_none()
        );
        assert_eq!(state.sim.living.bots[slot].mp, spent);
        land(
            w,
            &runtime.store,
            &mut state,
            id,
            entity,
            pending,
            14,
            4000,
            4000,
            &mut Vec::new(),
        );
        assert_eq!(state.hot_world.get_entity(mob).unwrap().hp, after);
        if necro {
            assert_eq!(
                state.sim.living.bots[slot].spare(2508),
                i64::from(leave_range)
            );
        }
    }

    #[test]
    fn death_spike_spends_a_single_bone_at_release_or_fizzles() {
        paid_attack(13, true, false, false);
        paid_attack(13, true, false, true);
        paid_attack(13, true, true, false);
    }

    #[test]
    fn learned_physical_attack_is_paid_once_and_uses_its_own_reuse() {
        paid_attack(0, false, false, false);
    }
    #[test]
    fn learned_magic_cannot_hit_a_target_that_left_the_effect_radius() {
        paid_attack(10, true, true, false);
    }
}
