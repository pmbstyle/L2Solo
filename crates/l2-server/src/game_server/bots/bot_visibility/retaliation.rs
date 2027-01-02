//! Player retaliation uses the same paid action and skill rules as PvE.
//! A paid cast belongs to one target. Re-aggro cannot redirect the hit.
use super::*;
use crate::game_server::bots::hot_bot_combat::defense;
use crate::game_server::{
    blow_skills::BlowResult,
    bots::{hot_bot_combat::set_actor_vitals, tactics::blow},
    skills,
};
use l2_hot_combat_core::shots::{LoadedShots, action_shot_kind};

type Refresh<'a> = Option<(&'a LoadedWorldData, &'a Arc<Mutex<WorldStore>>)>;

fn vitals(
    refresh: Refresh<'_>,
    state: &mut WorldState,
    id: i64,
    hp: f64,
    mp: f64,
    out: &mut Vec<OutboundCmd>,
) {
    if let Some((w, db)) = refresh {
        set_actor_vitals(w, db, state, id, hp, mp, out);
        return;
    }
    // In-memory combat harnesses can operate without a persistence store.
    let Some(&slot) = state.sim.living.by_id.get(&id) else {
        return;
    };
    let Some(entity) = bot_entity(id) else { return };
    let Some(s) = state.hot_world.get_entity(entity) else {
        return;
    };
    let b = &mut state.sim.living.bots[slot];
    b.hp = hp.clamp(0., b.max_hp);
    b.mp = mp.clamp(0., b.max_mp);
    let _ = state.hot_world.set_vitals(
        entity,
        b.hp as f32,
        s.max_hp,
        b.mp as f32,
        s.max_mp,
        s.cp,
        s.max_cp,
    );
    let status = build_vitals_status_update(
        entity as i32,
        b.hp,
        b.max_hp,
        b.mp,
        b.max_mp,
        s.cp as f64,
        s.max_cp as f64,
    );
    broadcast_bot_packet_in_state(state, id, &status, out);
}

fn legal(refresh: Refresh<'_>, state: &mut WorldState, from: u32, to: u32) -> bool {
    use l2_hot_world_core::EntitySnapshot;
    let Some((a, b)) = state
        .hot_world
        .get_entity(from)
        .zip(state.hot_world.get_entity(to))
    else {
        return false;
    };
    if a.flags & FLAG_ALIVE == 0
        || b.flags & FLAG_ALIVE == 0
        || a.hp <= 0.
        || b.hp <= 0.
        || !crate::game_server::arena::check_arena_interaction(state, from, to).0
    {
        return false;
    }
    let Some((world, _)) = refresh else {
        return true;
    };
    let point = |s: &EntitySnapshot| (s.x.round() as i32, s.y.round() as i32, s.z.round() as i32);
    let safe = |s: &EntitySnapshot| {
        world
            .zones
            .is_in_peace_zone(s.x as f64, s.y as f64, Some(s.z.round() as i32))
    };
    !safe(&a) && !safe(&b) && state.geodata.has_line_of_sight(point(&a), point(&b))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn tick_single_bot_retaliation(
    refresh: Option<(&LoadedWorldData, &Arc<Mutex<WorldStore>>)>,
    state: &mut WorldState,
    bot_id: i64,
    epoch_now: u64,
    wall_now: u64,
    outbound: &mut Vec<OutboundCmd>,
    budget: &mut defense::Budget,
) {
    if super::super::cold_olympiad::is_hvb_bot_in_stadium(state, bot_id) {
        drop_retaliation(state, bot_id);
        return;
    }
    let Some(entry) = state.sim.living.bot_visibility.retaliation.get(&bot_id) else {
        return;
    };
    let is_siege = entry.siege;
    let attacker_i64 = entry.attacker_char_id;
    let next_action_ms = entry.next_action_ms;
    let expires_at_ms = entry.expires_at_ms;
    let pending = entry.pending.clone();
    if epoch_now >= expires_at_ms {
        drop_retaliation(state, bot_id);
        return;
    }
    let Some(&idx) = state.sim.living.by_id.get(&bot_id) else {
        drop_retaliation(state, bot_id);
        return;
    };
    if state.sim.living.bots[idx].dead
        || state.char_to_conn.contains_key(&bot_id)
        || !state
            .sim
            .living
            .bot_visibility
            .tracked
            .contains_key(&bot_id)
    {
        drop_retaliation(state, bot_id);
        return;
    }
    let Some(entity) = bot_entity(bot_id) else {
        drop_retaliation(state, bot_id);
        return;
    };
    let Some(bot_snap) = state.hot_world.get_entity(entity) else {
        drop_retaliation(state, bot_id);
        return;
    };
    if (bot_snap.flags & FLAG_ALIVE) == 0 {
        drop_retaliation(state, bot_id);
        return;
    }
    if !state.sim.living.bots[idx].buffs.can_attack(epoch_now) {
        return;
    }
    // Pending skill launch. Resolve the snapshotted caster and target
    // stats captured at cast start; another attacker hitting the bot mid-cast
    // only changes who the *next* swing targets.
    if let Some(pending) = pending {
        if epoch_now < pending.land_at_ms {
            return;
        }
        let target_valid = super::siege::target(state, bot_id, pending.attacker_char_id, is_siege)
            .is_some_and(|a| a.name == pending.attacker_name)
            && (is_siege || threats::can_release(
                refresh.map(|(w,_)|w), state, bot_id, pending.attacker_char_id, epoch_now, wall_now,
            ))
            && legal(refresh, state, entity, pending.target_id)
            && state
                .hot_world
                .get_entity(pending.target_id)
                .is_some_and(|t| {
                    distance_2d(bot_snap.x.into(), bot_snap.y.into(), t.x.into(), t.y.into())
                        <= pending.effect_range
                });
        let flow = pending.conditions.flow;
        let caster = &mut state.sim.living.bots[idx];
        let factor = if target_valid && pending.conditions.release(caster, false) {
            flow.resolve(&mut caster.buffs.charges, epoch_now)
        } else {
            None
        };
        let Some(factor) = factor else {
            state.sim.living.work.pvp_failed_casts += 1;
            if let Some(entry) = state.sim.living.bot_visibility.retaliation.get_mut(&bot_id) {
                entry.pending = None;
                entry.next_action_ms = entry
                    .next_action_ms
                    .max(epoch_now.saturating_add(BOT_RETALIATE_RECHECK_MS));
                entry.expires_at_ms = epoch_now.saturating_add(BOT_RETALIATE_IDLE_MS);
            }
            return;
        };
        if flow.focus {
            if let Some(entry) = state.sim.living.bot_visibility.retaliation.get_mut(&bot_id) {
                entry.pending = None;
                entry.expires_at_ms = epoch_now.saturating_add(BOT_RETALIATE_IDLE_MS);
            }
            let launched = encode_magic_skill_launched(
                bot_id as i32,
                pending.skill.skill_id as i32,
                pending.skill.level,
                &[bot_id as i32],
            );
            broadcast_bot_packet_in_state(state, bot_id, &launched, outbound);
            state.sim.living.work.focus_casts += 1;
            return;
        }
        if flow.need > 0 {
            state.sim.living.work.charge_spenders += 1;
        }
        let Some(cached) = state.sim.living.bot_visibility.views.get(&bot_id).cloned() else {
            drop_retaliation(state, bot_id);
            return;
        };
        state.sim.living.work.arrows_used += u64::from(pending.conditions.arrow);
        let skill = pending.skill;
        if let Some((w, db)) = refresh && let Some(rule) = w.attack_effects.control(skill.skill_id, skill.level) {
            if let Some(entry) = state.sim.living.bot_visibility.retaliation.get_mut(&bot_id) {
                entry.pending = None;
                entry.expires_at_ms = epoch_now.saturating_add(BOT_RETALIATE_IDLE_MS);
            }
            threats::control::land(w, db, state, entity, cached.view.level, &pending, rule, wall_now, outbound);
            return;
        }
        let (damage, perfect) = if let Some(spec) = pending.conditions.blow {
            match blow::hot(
                refresh.map(|(w, _)| w),
                state,
                bot_id,
                entity,
                pending.target_id,
                spec,
                skill,
                pending.base_crit_rate,
                pending.shots.soulshot,
                epoch_now,
                wall_now,
            ) {
                BlowResult::Miss => {
                    crate::game_server::pvp::mark_bot_attack(state, bot_id, pending.target_id);
                    if let Some(entry) =
                        state.sim.living.bot_visibility.retaliation.get_mut(&bot_id)
                    {
                        entry.pending = None;
                        entry.expires_at_ms = epoch_now.saturating_add(BOT_RETALIATE_IDLE_MS);
                    }
                    return;
                }
                BlowResult::Perfect => (1, true),
                BlowResult::Landed(value) => (value, false),
            }
        } else {
            let Some(target_terms) = crate::game_server::damage_modifiers::target_hit_terms(
                state,
                pending.target_id,
                wall_now,
            ) else {
                drop_retaliation(state, bot_id);
                return;
            };
            let modifier = crate::game_server::damage_modifiers::combined_damage_modifier(
                skill.magic,
                true,
                skill.trait_kind,
                cached.view.combat.weapon_kind,
                true,
                if skill.magic {
                    PvpDamageKind::Magic
                } else {
                    PvpDamageKind::PhysicalSkill
                },
                &cached.view.combat.damage_modifiers,
                &target_terms,
            );
            let (damage, _) = skills::compute_skill_damage(
                cached.view.level,
                &cached.view.combat,
                pending.target_level,
                pending.target_m_def,
                pending.target_p_def,
                skills::DirectSkill {
                    uses_magic_formula: skill.uses_magic_formula,
                    power: pending.conditions.power(
                        skill.power,
                        bot_snap.hp.into(),
                        bot_snap.max_hp.into(),
                    ),
                    magic_level: skill.magic_level,
                    level_depend: skill.level_depend,
                    rolls_magic_level: skill.rolls_magic,
                    base_crit_rate: pending.base_crit_rate,
                },
                pending.shots,
                modifier,
                &mut state.npc_world.rng,
            );
            (damage, false)
        };
        let damage =
            crate::game_server::bots::tactics::charges::scale(damage.into(), factor) as i32;
        crate::game_server::pvp::mark_bot_attack(state, bot_id, pending.target_id);
        let launched_pkt = encode_magic_skill_launched(
            bot_id as i32,
            skill.skill_id as i32,
            skill.level,
            &[pending.target_id as i32],
        );
        broadcast_bot_packet_in_state(state, bot_id, &launched_pkt, outbound);
        state.sim.living.work.pvp_spells += 1;
        if damage > 0 {
            let (target_hp, target_cp) = state.hot_world.get_entity(pending.target_id)
                .map_or((0., 0.), |t| (f64::from(t.hp), t.cp));
            let dealt = apply_bot_damage(
                refresh,
                state,
                entity,
                pending.target_id,
                damage,
                wall_now,
                outbound,
            );
            // A blow absorbed entirely by CP still hit. Lethal and secondary
            // effects roll on that hit, while drain only heals the HP lost.
            let after = state.hot_world.get_entity(pending.target_id);
            let landed = !perfect && (dealt > 0 || after.is_some_and(|t| t.cp < target_cp));
            if landed && let Some((world, store)) = refresh {
                crate::game_server::bots::tactics::debuffs::on_hit(
                    world, store, state, entity, pending.target_id, cached.view.level,
                    skill, pending.shots, wall_now, outbound,
                );
            }
            if landed
                && let (Some((w, store)), Some(lethal)) = (refresh, pending.conditions.lethal)
                && skills::apply_lethal(
                    w,
                    store,
                    state,
                    entity,
                    f64::from(cached.view.level),
                    pending.target_id,
                    skill.magic_level,
                    lethal,
                    outbound,
                )
                .is_some()
            {
                state.sim.living.work.lethal_strikes += 1;
            }
            // CP absorb is not damage to HP. Limit a drain to actual HP lost.
            let lost = target_hp - after.map_or(0., |t| f64::from(t.hp));
            let heal = l2_cold_world_core::hit_rules::calc_drain_heal(
                lost.max(0.),
                target_hp,
                pending.drain.0,
                pending.drain.1,
            );
            if heal > 0. {
                vitals(
                    refresh,
                    state,
                    bot_id,
                    bot_snap.hp as f64 + heal,
                    bot_snap.mp as f64,
                    outbound,
                );
            }
        }
        if let Some(entry) = state.sim.living.bot_visibility.retaliation.get_mut(&bot_id) {
            entry.pending = None;
            entry.expires_at_ms = epoch_now.saturating_add(BOT_RETALIATE_IDLE_MS);
        }
        return;
    }
    if epoch_now < next_action_ms {
        return;
    }
    let mut control = None;
    let attacker_i64 = if is_siege {
        attacker_i64
    } else {
        if refresh.is_some() && defense::busy(state, idx, epoch_now) {
            return;
        }
        let mut selected = threats::select(
            refresh.map(|(w, _)| w), state, bot_id, epoch_now, wall_now, attacker_i64,
        );
        if state.sim.living.bot_visibility.defending(bot_id) && let Some((w, db)) = refresh {
            let fleeing = threats::encounter::decide(w, state, bot_id, epoch_now);
            if !fleeing && defense::support_party(w, db, state, idx, epoch_now, outbound) {
                defense::stop(state, bot_id, epoch_now, outbound);
                return;
            }
            if let Some(primary) = selected {
                control = threats::control::choose(w, state, bot_id, primary, fleeing, epoch_now, wall_now);
            }
            if let Some(c) = control {
                selected = Some(c.target);
            } else if (fleeing || selected.is_some())
                && threats::encounter::move_away(state, idx, epoch_now, fleeing, budget, outbound)
            {
                return;
            }
        }
        let Some(to) = selected else {
            defense::stop(state, bot_id, epoch_now, outbound);
            return;
        };
        to
    };
    let attacker_info =
        super::siege::target(state, bot_id, attacker_i64, is_siege).and_then(|actor| {
            let snap = state.hot_world.get_entity(actor.char_id as u32)?;
            if (snap.flags & FLAG_ALIVE) == 0 {
                return None;
            }
            Some((
                actor.char_id as u32,
                actor.name.clone(),
                f64::from(snap.x),
                f64::from(snap.y),
                f64::from(snap.z),
                actor.head,
                actor.radius,
                actor.level,
                actor.combat.p_def,
                actor.combat.evasion,
                actor.combat.shield_p_def,
                actor.combat.shield_rate,
                actor.combat.shield_def_angle,
                actor.combat.dex,
                actor.combat.m_def,
                f64::from(snap.max_hp),
            ))
        });
    let Some((
        attacker_id,
        attacker_name,
        ax,
        ay,
        az,
        attacker_head,
        attacker_radius,
        attacker_level,
        attacker_p_def,
        attacker_evasion,
        attacker_shield_p_def,
        attacker_shield_rate,
        attacker_shield_def_angle,
        attacker_dex,
        attacker_m_def,
        attacker_max_hp,
    )) = attacker_info
    else {
        drop_retaliation(state, bot_id);
        return;
    };
    let Some(cached) = state.sim.living.bot_visibility.views.get(&bot_id).cloned() else {
        drop_retaliation(state, bot_id);
        return;
    };
    let bx = f64::from(bot_snap.x);
    let by = f64::from(bot_snap.y);
    let bz = f64::from(bot_snap.z);
    let bot_radius = cached.view.radius;
    let dist = distance_2d(bx, by, ax, ay);
    let clear = legal(refresh, state, entity, attacker_id);
    if !clear && (is_siege || refresh.is_none()) {
        drop_retaliation(state, bot_id);
        return;
    }
    let b = &state.sim.living.bots[idx];
    let learned = control.map(|c| c.attack).or_else(|| b
        .profile
        .as_ref()
        .and_then(|p| {
            let terms = crate::game_server::damage_modifiers::target_hit_terms(
                state,
                attacker_id,
                wall_now,
            );
            p.tactics.choose_attack(
                b,
                bot_snap.hp.into(),
                bot_snap.mp.into(),
                cached.view.combat.p_atk,
                false,
                |id| b.buffs.available(id, epoch_now),
                crate::game_server::bots::tactics::Aim {
                    distance: dist,
                    behind: cached.view.combat.weapon_kind == l2_hot_combat_core::WeaponKind::Knife
                        && position_context(bx, by, ax, ay, attacker_head, false).behind,
                    pvp: true,
                    charges: b.buffs.charges.current(epoch_now),
                    control: b.buffs.control(epoch_now),
                    terms: terms.as_ref(),
                    policy: if b.activity == "party_companion" {
                        state.sim.living.bot_visibility.orders.overlay(bot_id)
                    } else {
                        None
                    },
                    ..Default::default()
                },
            )
        })
        .copied());
    // Legacy actors without a compiled kit keep their class-tree spell.
    // A real learned kit may decline an attack for HP, MP or cooldown.
    let choice = learned
        .map(|a| a.skill)
        .or_else(|| cached.skill.filter(|s| b.profile.is_none() && s.magic && b.buffs.can_cast(epoch_now, true)));
    if let Some(skill) =
        choice.filter(|s| clear && dist <= s.range.max(0.) + 1. && bot_snap.mp as f64 >= s.mp_cost)
    {
        if !is_siege { defense::stop(state, bot_id, epoch_now, outbound); }
        if let (Some(c), Some((w, _))) = (control, refresh) {
            c.reserve(w, state, bot_id, epoch_now);
        }
        let b = &mut state.sim.living.bots[idx];
        let shots = if action_shot_kind(skill.magic, learned.map_or(1., |a| a.ss_boost)).is_some() {
            b.charge_attack(skill.magic)
        } else {
            LoadedShots::default()
        };
        let (hit, reuse) = if let Some(a) = learned {
            (a.delay(shots) as u64, a.reuse as u64)
        } else {
            let speed = f64::from(cached.view.cast_spd);
            (
                calc_skill_hit_time(
                    skill.base_hit_time,
                    speed,
                    true,
                    shots.spiritshot,
                    skill.static_hit_time,
                )
                .round()
                .max(0.) as u64,
                calc_skill_reuse_ms(skill.base_reuse, speed, skill.static_reuse, 1., 1.),
            )
        };
        if learned.is_some() {
            b.buffs.reserve(skill.skill_id, epoch_now, hit.max(reuse));
        }
        let started_pkt = encode_skill_started(
            bot_id as i32,
            if learned.is_some_and(|a| a.conditions.flow.focus) {
                bot_id as i32
            } else {
                attacker_id as i32
            },
            skill.skill_id as i32,
            skill.level,
            hit.min(i32::MAX as u64) as i32,
            reuse.min(i32::MAX as u64) as i32,
            f64_to_i32(bx),
            f64_to_i32(by),
            f64_to_i32(bz),
        );
        broadcast_bot_packet_in_state(state, bot_id, &started_pkt, outbound);
        vitals(
            refresh,
            state,
            bot_id,
            bot_snap.hp as f64 - learned.map_or(0., |a| a.hp),
            bot_snap.mp as f64 - skill.mp_cost,
            outbound,
        );
        let land_at_ms = epoch_now.saturating_add(hit);
        state.sim.living.work.pvp_shots += u64::from(shots.soulshot || shots.spiritshot);
        if let Some(entry) = state.sim.living.bot_visibility.retaliation.get_mut(&bot_id) {
            entry.pending = Some(BotPendingSkill {
                target_id: attacker_id,
                attacker_char_id: attacker_id.into(),
                attacker_name,
                target_level: attacker_level,
                target_m_def: attacker_m_def,
                target_p_def: attacker_p_def,
                land_at_ms,
                conditions: learned.map(|a| a.conditions).unwrap_or_default(),
                skill,
                shots,
                base_crit_rate: learned.map_or(0., |a| a.base_crit_rate),
                effect_range: learned.map_or(skill.range.max(0.) + 400., |a| a.effect_range),
                drain: learned.map_or((0., 0.), |a| a.drain),
            });
            entry.next_action_ms = if learned.is_some() {
                land_at_ms
            } else {
                land_at_ms.max(epoch_now.saturating_add(reuse))
            };
            entry.expires_at_ms = land_at_ms.saturating_add(BOT_RETALIATE_IDLE_MS);
        }
        return;
    }
    if !clear || !is_within_range(
        bx,
        by,
        bot_radius,
        ax,
        ay,
        attacker_radius,
        cached.view.combat.attack_range,
    ) {
        let delay = if !is_siege && refresh.is_some() {
            defense::pursue(state, idx, attacker_id, epoch_now, budget, outbound)
        } else {
            BOT_RETALIATE_RECHECK_MS
        };
        if let Some(entry) = state.sim.living.bot_visibility.retaliation.get_mut(&bot_id) {
            entry.next_action_ms = epoch_now.saturating_add(delay);
            if is_siege {
                entry.expires_at_ms = epoch_now.saturating_add(BOT_RETALIATE_IDLE_MS);
            }
        }
        return;
    }
    if !is_siege { defense::stop(state, bot_id, epoch_now, outbound); }
    // Melee retaliation swing.
    let head = compute_l2_heading(ax - bx, ay - by, 0);
    if let Some(track) = state.sim.living.bot_visibility.tracked.get_mut(&bot_id) {
        track.head = head;
    }
    let timing = attack_times(
        f64::from(cached.view.combat.atk_spd),
        cached.view.combat.weapon_kind.is_bow(),
        cached.view.combat.reuse_delay,
        1.0,
    );
    let pos_ctx = position_context(
        bx,
        by,
        ax,
        ay,
        attacker_head,
        crate::game_server::stat_sources::is_game_night_now(),
    );
    let facing = is_facing(ax, ay, attacker_head, bx, by, attacker_shield_def_angle);
    // Attack.prepareMeleeHit(bot, player): hitModifier(weapon/undead/race) *
    // pvpPhysDmg, since both the bot and the hot player are playable actors.
    let Some(target_terms) =
        crate::game_server::damage_modifiers::target_hit_terms(state, attacker_id, wall_now)
    else {
        if let Some(entry) = state.sim.living.bot_visibility.retaliation.get_mut(&bot_id) {
            entry.next_action_ms = epoch_now.saturating_add(BOT_RETALIATE_RECHECK_MS);
        }
        return;
    };
    let modifier = crate::game_server::damage_modifiers::combined_damage_modifier(
        false,
        false,
        DamageTrait::None,
        cached.view.combat.weapon_kind,
        true,
        PvpDamageKind::Melee,
        &cached.view.combat.damage_modifiers,
        &target_terms,
    );
    if cached.view.combat.weapon_kind.is_bow() {
        let b = &mut state.sim.living.bots[idx];
        b.mp = (bot_snap.mp as f64).min(b.max_mp);
        if !b.draw_arrow() {
            state.sim.living.work.pvp_out_of_arrows += 1;
            drop_retaliation(state, bot_id);
            return;
        }
        let mp = b.mp;
        vitals(refresh, state, bot_id, bot_snap.hp.into(), mp, outbound);
        state.sim.living.work.arrows_used += 1;
        state.sim.living.work.supplies_used += 1;
    }
    let loaded = state.sim.living.bots[idx].charge_attack(false).soulshot;
    state.sim.living.work.pvp_shots += u64::from(loaded);
    state.sim.living.work.pvp_swings += 1;
    let (critical_anger, anger_hp_cost, _) = l2_hot_combat_core::critical_anger_proc(
        cached.view.equipped_weapon_self_id(),
        f64::from(bot_snap.hp),
    );
    let attacker = MeleeAttacker {
        p_atk: cached.view.combat.p_atk,
        p_atk_rnd: cached.view.combat.p_atk_rnd,
        accur: cached.view.combat.accur,
        crit_rate: cached.view.combat.crit_rate,
        crit_damage_mul: cached.view.combat.crit_damage_mul,
        crit_damage_add: cached.view.combat.crit_damage_add,
        // Pre-cutover bots attack through Attack.prepareMeleeHit, which passes
        // WeaponSA.criticalAnger(actor): Stormbringer 4681 adds 248 while the
        // bot's HP is above 12 and deducts 12 HP on a landed crit.
        critical_anger,
        bow: cached.view.combat.weapon_kind.is_bow(),
        soulshot: loaded,
        soulshot_grade_flag: if loaded { cached.weapon_grade_flag } else { 0 },
    };
    let defender = MeleeDefender {
        p_def: attacker_p_def,
        evasion: attacker_evasion,
        shield_p_def: attacker_shield_p_def,
        shield_rate: attacker_shield_rate,
        dex: attacker_dex,
        max_hp: attacker_max_hp,
        reflect_pct: crate::game_server::combat::reflect_dam_for_entity(
            state,
            attacker_id,
            wall_now,
        ),
    };
    let outcome = resolve_melee_hit(
        &attacker,
        &defender,
        pos_ctx,
        bz - az,
        facing,
        modifier,
        &mut state.npc_world.rng,
    );
    crate::game_server::pvp::mark_bot_attack(state, bot_id, attacker_id);
    let atk_pkt = encode_attack(
        bot_id as i32,
        attacker_id as i32,
        outcome.damage,
        outcome.flags,
        f64_to_i32(bx),
        f64_to_i32(by),
        f64_to_i32(bz),
        &[],
    );
    broadcast_bot_packet_in_state(state, bot_id, &atk_pkt, outbound);
    if outcome.landed && (outcome.damage > 0 || outcome.reflected > 0) {
        if outcome.critical && anger_hp_cost > 0.0 && f64::from(bot_snap.hp) > anger_hp_cost {
            let new_hp = (f64::from(bot_snap.hp) - anger_hp_cost).max(1.0) as f32;
            if new_hp < bot_snap.hp {
                let mp = state.sim.living.bots[idx].mp;
                vitals(refresh, state, bot_id, new_hp.into(), mp, outbound);
            }
        }
        if outcome.damage > 0 {
            apply_bot_damage(
                refresh,
                state,
                entity,
                attacker_id,
                outcome.damage,
                wall_now,
                outbound,
            );
        }
        if outcome.reflected > 0 {
            if let Some((world_data, store)) = refresh {
                if state
                    .hot_world
                    .get_entity(entity)
                    .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0)
                {
                    crate::game_server::combat::apply_damage_with_stats(
                        world_data,
                        store,
                        state,
                        attacker_id,
                        entity,
                        outcome.reflected,
                        wall_now,
                        outbound,
                    );
                }
            }
        }
    }
    let cycle_ms = timing.cycle_ms.round().max(1.0) as u64;
    if let Some(entry) = state.sim.living.bot_visibility.retaliation.get_mut(&bot_id) {
        entry.next_action_ms = epoch_now.saturating_add(cycle_ms);
        entry.expires_at_ms = epoch_now.saturating_add(BOT_RETALIATE_IDLE_MS);
    }
}
