//! Heals and recharges for companions and native parties. Snapshot only the
//! decision and the cast costs. Recheck party, life, range and LoS on landing.
use super::*;
use crate::game_server::bots::{companions::{dialogue::{Feedback,Notice,announce}, orders::Service}, tactics::Restore};
use l2_hot_combat_core::{mana_heal_amount, mana_recharge_amount, shots::LoadedShots};
use l2_hot_world_core::EntitySnapshot;
use l2_skills_core::lifecycle::{calc_heal_clamped, calc_heal_with_gain_mul};

mod buffs;
pub(in crate::game_server::bots) mod nearby;
pub(super) mod healing;
mod rescue;
mod triage;
pub(super) mod stances;
pub(super) mod alliance;
#[cfg(test)]
mod feedback_tests;

#[derive(Clone)]
struct Pending {
    feedback: Option<Box<Feedback>>,
    emergency: bool,
    target: i64,
    spell: Restore,
    release: u64,
    charges: LoadedShots,
}

#[derive(Clone, Default)]
pub(super) struct Care {
    pub(super) pace: Option<Box<(u32, crate::game_server::bots::tactics::healing::Pace)>>,
    next: u64,
    cast: Option<Pending>,
    claims: Option<Box<triage::Claims>>,
    buff: Option<Box<buffs::Cast>>,
    rescue: Option<Box<rescue::Cast>>,
    rescue_review: u64,
    shortage_review: u64,
    pub(super) ward: Option<i64>,
}
impl Care {
    pub(super) fn interrupt(&mut self, control: &l2_hot_combat_core::EffectImpairments) -> bool {
        let mut cancelled = false;
        if !l2_hot_combat_core::can_cast(control, true) {
            cancelled |= self.rescue.take().is_some();
        }
        if self.cast.as_ref().is_some_and(|c| !l2_hot_combat_core::can_cast(control, c.spell.magic)) {
            self.cast = None;
            cancelled = true;
        }
        if self.buff.as_ref().is_some_and(|c| !l2_hot_combat_core::can_cast(control, c.spell.magic)) {
            self.buff = None;
            cancelled = true;
        }
        cancelled
    }

    pub(super) fn raising(&self, id: i64, deaths: u64) -> Option<u64> {
        let cast = self.rescue.as_ref()?;
        (cast.target == id && cast.sequence == deaths).then_some(cast.release)
    }

    pub(super) fn serving_player(&self) -> bool {
        self.cast.as_ref().and_then(|c| c.feedback.as_deref()).is_some_and(Feedback::outside_party)
    }

    pub(super) fn casting(&self) -> bool {
        self.cast.is_some() || self.buff.is_some() || self.rescue.is_some()
    }
}

fn roster(state: &WorldState, id: i64) -> &[i64] {
    if let Some((_, g)) = state.sim.parties.group_for_char(id) {
        return g.roster.members();
    }
    state.sim.living.siege.group(id).or_else(||state.sim.living.hunting_party(id)).unwrap_or(&[])
}

fn member(state: &WorldState, owner: i64, target: i64) -> Option<EntitySnapshot> {
    if target != owner && !is_same_party_member(state, owner, target) {
        let l = &state.sim.living;
        let a = &l.bots[*l.by_id.get(&owner)?];
        let b = &l.bots[*l.by_id.get(&target)?];
        if a.activity=="siege" {
            if b.activity!="siege" || !l.siege.group(owner)?.contains(&target) { return None; }
        } else if a.party_id.is_none()
            || a.party_id != b.party_id
            || !matches!(b.activity.as_str(), "hunting" | "raid")
            || !l.hunting_party(owner)?.contains(&target)
        {
            return None;
        }
    }
    let snap = state.hot_world.get_entity(u32::try_from(target).ok()?)?;
    (snap.flags & FLAG_ALIVE != 0 && snap.hp > 0.).then_some(snap)
}

pub(super) fn point(s: &EntitySnapshot) -> (i32, i32, i32) {
    (s.x.round() as i32, s.y.round() as i32, s.z.round() as i32)
}
fn close(a: &EntitySnapshot, b: &EntitySnapshot, spell: Restore) -> bool {
    let r = if spell.range > 0. {
        spell.range
    } else if spell.group {
        1000.
    } else {
        600.
    };
    (a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z) as f64 <= r
}

fn same_clan(state: &WorldState, slot: usize, target: i64) -> bool {
    let b = &state.sim.living.bots[slot];
    if b.id == target {
        return true;
    }
    if b.clan_id == 0 {
        return false;
    }
    let clan = state
        .char_to_conn
        .get(&target)
        .and_then(|conn| {
            state
                .sessions
                .get(conn)?
                .actor
                .as_ref()
                .map(|a| a.clan_id as i64)
        })
        .or_else(|| {
            state
                .sim
                .living
                .by_id
                .get(&target)
                .map(|&i| state.sim.living.bots[i].clan_id)
        });
    clan == Some(b.clan_id)
}

fn covered(state: &WorldState, target: i64, spell: Restore, now: u64) -> bool {
    if !spell.periodic_only {
        return false;
    }
    if let Some(conn) = state.char_to_conn.get(&target) {
        return state
            .sessions
            .get(conn)
            .is_some_and(|s| spell.covered(&s.effects, state.now_ms()));
    }
    state
        .sim
        .living
        .by_id
        .get(&target)
        .is_some_and(|&i| spell.covered(&state.sim.living.bots[i].buffs.active, now))
}

fn choose(state: &WorldState, slot: usize, now: u64) -> Option<(i64, Restore)> {
    choose_restore(state, slot, now, None)
}

// Open-world response can heal and supply emergency mana. Routine buffs
// and resurrection wait until the fight ends.
pub(super) fn defend(
    world: &LoadedWorldData, store: &Arc<Mutex<WorldStore>>, state: &mut WorldState,
    slot: usize, now: u64, out: &mut Vec<OutboundCmd>,
) -> bool {
    let b = &state.sim.living.bots[slot];
    if !b.buffs.can_cast(now, true) { return false; }
    // Check LoS only for the selected action. A blocked ally must not
    // starve the others or acquire a claim for a spell that never started.
    let mut blocked = [0; 9];
    for n in 0..blocked.len() {
        let Some((target, spell)) = choose_restore(state, slot, now, Some(&blocked[..n])) else { break; };
        if cast_heal(world, store, state, slot, target, spell, now, out) {
            triage::reserve(state, slot, target, spell, now);
            return true;
        }
        blocked[n] = target;
    }
    false
}

fn choose_restore(state: &WorldState, slot: usize, now: u64, pvp_blocked: Option<&[i64]>) -> Option<(i64, Restore)> {
    let defending = pvp_blocked.is_some();
    let bot = &state.sim.living.bots[slot];
    let id = bot.id;
    let plan = &bot.profile.as_ref()?.tactics;
    if plan.restores.is_empty() {
        return None;
    }
    let caster = member(state, id, id)?;
    let raid = state.sim.living.bot_visibility.party_raids.order(id);
    let list = roster(state, id);
    let request = state.sim.living.bot_visibility.orders.requested(id, crate::game_server::bots::companions::orders::Service::Heal, now);
    let open_world = defending && raid.is_none() && bot.observing_raid.is_none();
    let injured = if open_world { 0 } else { list
        .iter()
        .copied()
        .filter(|&m| member(state, id, m).is_some_and(|s| s.hp < s.max_hp * 0.7))
        .count()
        .max(1) };
    let mut support = triage::Choice::default();
    let mut best = None;
    let mut value = 0.;
    for target in std::iter::once(id).chain(list.iter().copied().filter(|&t| t != id)) {
        if pvp_blocked.is_some_and(|ids| ids.contains(&target)) { continue; }
        let Some(snap) = member(state, id, target) else {
            continue;
        };
        for &spell in &plan.restores {
            if defending && !open_world && (spell.mana || snap.hp >= snap.max_hp * 0.7) { continue; }
            let preference=state.sim.living.bot_visibility.orders.preference(id,target,spell.id);
            // JS BotSkillCapabilities restricts party care to friendly,
            // party and ally spells. Self skills belong to the solo planner.
            if preference == Some(false)
                || spell.self_only
                || (id == target && spell.hp_cost > 0.)
                || !spell.permitted(caster.hp as f64, caster.max_hp as f64)
                || (spell.mana && target == id)
                || spell.cost > caster.mp as f64
                || spell.hp_cost >= caster.hp as f64
                || !close(&caster, &snap, spell)
                || !bot.buffs.available(spell.id, now)
                || (spell.clan_only && !same_clan(state, slot, target))
                || covered(state, target, spell, now)
            {
                continue;
            }
            let (current, max) = if spell.mana {
                (snap.mp, snap.max_mp)
            } else {
                (snap.hp, snap.max_hp)
            };
            if max <= 0. {
                continue;
            }
            if open_world {
                support.consider(state, slot, &caster, target, &snap, spell, preference == Some(true), now);
                continue;
            }
            let ratio = f64::from(current / max);
            let priority = if !spell.mana && (raid.is_some() || bot.observing_raid.is_some()) {
                let tank = raid.map_or_else(
                    || {
                        state
                            .sim
                            .living
                            .by_id
                            .get(&target)
                            .is_some_and(|&i| state.sim.living.bots[i].role == "tank")
                    },
                    |o| o.tank == Some(target),
                );
                Some(l2_bot_ai_core::combat_policy::party_heal_raid_priority(
                    ratio, tank,
                ))
            } else {
                None
            };
            let asked = request == Some(target) && !spell.mana && ratio < 1.;
            let recharging = spell.mana && raid.is_some();
            let mut low_healer = false;
            if recharging {
                let l = &state.sim.living;
                let role = l
                    .by_id
                    .get(&target)
                    .map(|&i| l.bots[i].role.as_str())
                    .or_else(|| {
                        state
                            .char_to_conn
                            .get(&target)
                            .and_then(|c| state.sessions.get(c))
                            .and_then(|c| c.actor.as_ref())
                            .map(|a| {
                                infer_role(&ActorRoleInput {
                                    class_id: Some(a.class_id.into()),
                                    level: None,
                                    bot_character_id: None,
                                })
                            })
                    })
                    .unwrap_or_default();
                let raid = raid.expect("raid support has an active raid");
                low_healer = role == "healer" && ratio < 0.20;
                if !low_healer
                    && !(raid.combat
                        && l2_bot_ops_core::bot_roles::is_ranged_role(role)
                        && role != "healer"
                        && ratio < 0.50)
                {
                    continue;
                }
                if (caster.mp as f64) - spell.cost < caster.max_mp as f64 * 0.60
                    || raid.combat
                        && raid
                            .tank
                            .and_then(|t| member(state, id, t))
                            .is_some_and(|v| v.hp < 0.85 * v.max_hp)
                    || list.iter().any(|other| {
                        l.bot_visibility
                            .pve
                            .get(other)
                            .and_then(|p| p.care.cast.as_ref())
                            .is_some_and(|x| x.target == target && x.spell.mana)
                    })
                {
                    continue;
                }
            }
            if !asked
                && !recharging
                && priority.map_or(ratio >= if spell.mana { 0.35 } else { 0.7 }, |p| {
                    !p.is_finite()
                })
            {
                continue;
            }
            if spell.mana
                && !recharging
                && preference != Some(true)
                && let Some(&i) = state.sim.living.by_id.get(&target)
                && !state.sim.living.bots[i]
                    .profile
                    .as_ref()
                    .is_some_and(|p| p.tactics.rest_mana)
            {
                continue;
            }
            let weight = if let Some(p) = priority {
                (4. - p) * 1e6
            } else if spell.mana {
                if low_healer { 500_000. } else { 0. }
            } else if ratio <= 0.35 {
                2e6
            } else {
                1e6
            };
            // A direct rescue at half HP is time-critical. Prefer a fast,
            // immediate heal to a delayed pulse even if its total is smaller.
            let rescue = if raid.is_some() && priority == Some(0.) {
                if spell.periodic_only {
                    -500_000.
                } else {
                    200_000. - spell.ms.clamp(0, 10_000) as f64 * 10.
                }
            } else {
                0.
            };
            let score = weight
                + rescue
                + if asked { 100_000. } else { 0. }
                + if preference==Some(true) { 10_000. } else { 0. }
                + (1. - ratio) * 1000.
                + spell.score((max - current) as f64, max as f64, injured);
            if score > value {
                value = score;
                best = Some((target, spell));
            }
        }
    }
    support.selected.or(best)
}

pub(in crate::game_server::bots) fn set_vitals(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    id: i64,
    hp: f64,
    mp: f64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let Ok(entity) = u32::try_from(id) else {
        return false;
    };
    let Some(s) = state.hot_world.get_entity(entity) else {
        return false;
    };
    if s.flags & FLAG_ALIVE == 0 || s.hp <= 0. {
        return false;
    }
    let hp = hp.clamp(0., s.max_hp as f64) as f32;
    let mp = mp.clamp(0., s.max_mp as f64) as f32;
    if (s.hp, s.mp) == (hp, mp) {
        return false;
    }
    if !state
        .hot_world
        .set_vitals(entity, hp, s.max_hp, mp, s.max_mp, s.cp, s.max_cp)
    {
        return false;
    }
    if let Some(&conn) = state.char_to_conn.get(&id) {
        skills::emit_vitals_status(
            state, conn, entity, hp, s.max_hp, mp, s.max_mp, s.cp, s.max_cp, out,
        );
        if s.hp != hp {
            items::refresh_player_conditional_stats_after_hp_change(
                world,
                store,
                state,
                conn,
                items::HpRefreshChange {
                    old_hp: s.hp as f64,
                    new_hp: hp as f64,
                    send_status_update: false,
                },
                out,
            );
        }
    } else if let Some(&idx) = state.sim.living.by_id.get(&id) {
        let b = &mut state.sim.living.bots[idx];
        b.hp = (hp as f64).min(b.max_hp);
        b.mp = (mp as f64).min(b.max_mp);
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
    true
}

fn land(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    idx: usize,
    pending: Pending,
    now: u64,
    wall: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let caster = &state.sim.living.bots[idx];
    let id = caster.id;
    let level = caster.level;
    let spell = pending.spell;
    let Some(from) = member(state, id, id) else {
        return;
    };
    let mut targets = Vec::with_capacity(9);
    if spell.group {
        targets.extend_from_slice(roster(state, id));
        if !targets.contains(&id) {
            targets.push(id)
        }
    } else {
        targets.push(pending.target)
    }
    let effect = spell.pulse_effect(world, id, now);
    let mut landed = Vec::with_capacity(targets.len());
    let mut confirmed = false;
    for target in targets {
        let Some(mut s) = nearby::target(state, id, target, pending.feedback.as_deref()) else {
            continue;
        };
        if state.sim.living.bot_visibility.orders.preference(id,target,spell.id)==Some(false)
            || (spell.self_only && target != id)
            || (spell.recharge && target == id)
            || (spell.clan_only && !same_clan(state, idx, target))
            || covered(state, target, spell, now)
            || !close(&from, &s, spell)
            || (target != id && !state.geodata.has_line_of_sight(point(&from), point(&s)))
        {
            continue;
        }
        if let Some(effect) = &effect {
            let accepted = if state.char_to_conn.contains_key(&target) {
                crate::game_server::effects::apply_landed_skill_effect_to_target(
                    world,
                    store,
                    state,
                    id as u32,
                    target as u32,
                    spell.id,
                    spell.level,
                    wall,
                    state.npc_world.show_monster_level,
                    out,
                )
            } else if let Some(&slot) = state.sim.living.by_id.get(&target) {
                let b = &mut state.sim.living.bots[slot];
                let applied = b.buffs.receive(effect.clone(), now);
                if applied && effect.has_stats() {
                    if let Some(updated) = buffs::refresh(world, state, slot, spell.periodic_only, out) {
                        s = updated;
                    }
                }
                applied
            } else {
                false
            };
            if accepted {
                confirmed |= pending.target==target;
                state.sim.living.work.hot_periodic_heals += u64::from(spell.ticks > 0);
                if spell.periodic_only {
                    landed.push(target as i32);
                }
            }
        }
        if spell.periodic_only {
            continue;
        }
        let mut hp = s.hp as f64;
        let mut mp = s.mp as f64;
        if spell.mana {
            let cap = s.max_mp as f64;
            if spell.recharge {
                let (rank, gain) = state
                    .char_to_conn
                    .get(&target)
                    .and_then(|conn| state.sessions.get(conn)?.actor.as_ref())
                    .map(|a| (a.level, a.combat.gain_mp))
                    .unwrap_or_else(|| {
                        (
                            state
                                .sim
                                .living
                                .by_id
                                .get(&target)
                                .map_or(level, |&i| state.sim.living.bots[i].level),
                            0.,
                        )
                    });
                mp = (mp + mana_recharge_amount(spell.power, gain, level, rank)).min(cap);
            } else {
                mp = mana_heal_amount(spell.amount(cap), mp, cap);
            }
        } else {
            let cap = s.max_hp as f64;
            let amount = if spell.percent || spell.fixed {
                spell.amount(cap)
            } else {
                let boost = pending.charges;
                let raw = l2_cold_world_core::hit_rules::calc_heal_amount(
                    spell.power,
                    spell.boost && boost.spiritshot,
                    spell.boost && boost.blessed_active(),
                );
                calc_heal_with_gain_mul(raw, skills::target_gain_hp_mul(state, target as u32, wall))
            };
            hp = calc_heal_clamped(hp, cap, amount);
        }
        landed.push(target as i32);
        if set_vitals(world, store, state, target, hp, mp, out) {
            if target == id && !spell.mana
                && let Some(pace) = state.sim.living.bot_visibility.pve.get_mut(&id)
                    .and_then(|p| p.care.pace.as_deref_mut())
            {
                pace.1.healed += (hp - f64::from(s.hp)).max(0.);
            }
            if spell.mana {
                state.sim.living.work.hot_recharges += 1
            } else {
                confirmed |= pending.target==target && hp as f32 > s.hp;
                state.sim.living.work.hot_heals += 1;
                crate::game_server::bots::aid::memory::healed(state,id as u32,target as u32,s.hp as f64);
            }
        }
    }
    if !landed.is_empty() {
        crate::game_server::combat::grand::skill_seen(world, state, id as u32, spell.id, spell.level);
        let pkt = encode_magic_skill_launched(id as i32, spell.id as i32, spell.level, &landed);
        broadcast_bot_packet_in_state(state, id, &pkt, out);
    }
    if confirmed {
        if let Some(request)=pending.feedback {
            request.confirm(world,state,Service::Heal,spell.id,out);
        } else if pending.emergency {
            announce(state,id,pending.target,Notice::Emergency(spell.id),out);
        }
    }
}

/// Keep low-MP notices off the idle healer path. A shortage requires a
/// valid patient and an otherwise available heal, not merely a low bar.
fn shortage(state:&mut WorldState, slot:usize, now:u64, out:&mut Vec<OutboundCmd>) {
    let bot=&state.sim.living.bots[slot];
    if bot.activity!="party_companion" || bot.mp>=bot.max_mp*0.35 {return;}
    let id=bot.id;
    let Some(p)=bot.profile.as_ref() else{return};
    if p.tactics.restores.is_empty(){return;}
    let Some(care)=state.sim.living.bot_visibility.pve.get_mut(&id).map(|p|&mut p.care) else{return};
    if now<care.shortage_review {return}
    care.shortage_review=now.saturating_add(2000);
    let Some(from)=member(state,id,id) else{return};
    let target=roster(state,id).iter().copied().filter(|&other|other!=id).find(|&other|{
        let Some(to)=member(state,id,other) else{return false};
        to.hp < 0.45 * to.max_hp && p.tactics.restores.iter().any(|&spell| {
            !spell.mana && !spell.self_only && spell.cost>from.mp as f64
                && spell.hp_cost < from.hp as f64 && bot.buffs.available(spell.id,now)
                && (!spell.clan_only || same_clan(state,slot,other))
                && state.sim.living.bot_visibility.orders.preference(id,other,spell.id)!=Some(false)
                && close(&from,&to,spell) && !covered(state,other,spell,now)
        })
    });
    if let Some(target)=target {announce(state,id,target,Notice::OutOfMana,out);}
}

pub(super) fn tick(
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
    let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&id) else {
        return false;
    };
    if let Some(cast) = &pve.care.rescue {
        if now >= cast.release {
            let cast = *pve.care.rescue.take().expect("pending rescue is due");
            rescue::land(world, state, idx, cast, wall, out);
        }
        return true;
    }
    if let Some(pending) = &pve.care.buff {
        if now >= pending.release {
            let cast = pve.care.buff.take().expect("pending buff is due");
            buffs::land(world, store, state, idx, *cast, now, wall, out);
        }
        return true;
    }
    if let Some(pending) = &pve.care.cast {
        if now >= pending.release {
            let pending = pve.care.cast.take().expect("pending cast is due");
            land(world, store, state, idx, pending, now, wall, out);
        }
        return true;
    }
    // A paid support cast lands first. A queued visit or supply run takes
    // precedence over starting another self-buff while the speaker waits.
    if pve.chat.is_some() && !pve.engaged() && !pve.under_attack
        || state.sim.living.interest.finishing(idx)
        || state
            .sim
            .living
            .bot_visibility
            .party_raids
            .order(id)
            .is_some_and(|o| !o.aid || o.taunt)
        || pve.resting
        || now < pve.next_action_ms
        || now < pve.care.next
        || pve.pending_skill.is_some()
    {
        return false;
    }
    let can_aid = b
        .profile
        .as_ref()
        .is_some_and(|p| !p.tactics.restores.is_empty() || !p.tactics.buffs.is_empty());
    let can_restore = b.buffs.can_cast(now, true);
    let check_rescue = can_restore && now >= pve.care.rescue_review
        && (b.activity == "party_companion"
            || (b.party_id.is_some() || b.activity == "siege")
                && b.profile
                    .as_ref()
                    .is_some_and(|p| p.tactics.rescue.is_some()));
    if check_rescue {
        pve.care.rescue_review = now.saturating_add(700);
    }
    pve.care.next = now.saturating_add(350);
    if check_rescue && rescue::try_start(world, store, state, idx, now, wall, out) {
        return true;
    }
    if !can_aid {
        return false;
    }
    if !can_restore {
        return buffs::try_start(world, store, state, idx, now, wall, out);
    }
    let solo = healing::alone(state, idx);
    let choice = if solo {
        healing::choose(state, idx, now)
    } else {
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&id) {
            pve.care.pace = None;
        }
        choose(state, idx, now)
    };
    let Some((target, spell)) = choice else {
        shortage(state,idx,now,out);
        return buffs::try_start(world, store, state, idx, now, wall, out);
    };
    let cast = cast_heal(world,store,state,idx,target,spell,now,out);
    if solo && cast {
        let l = &mut state.sim.living;
        if l.bot_visibility.pve[&id].care.pace.is_some() {
            l.work.hot_self_heals_in_fight += 1;
        } else {
            l.work.hot_self_heals_between += 1;
        }
    }
    cast
}

#[allow(clippy::too_many_arguments)]
fn cast_heal(
    world:&LoadedWorldData,store:&Arc<Mutex<WorldStore>>,state:&mut WorldState,idx:usize,
    target:i64,spell:Restore,now:u64,out:&mut Vec<OutboundCmd>,
)->bool{
    start_heal(world, store, state, idx, target, spell, now, None, out)
}

#[allow(clippy::too_many_arguments)]
fn start_heal(
    world: &LoadedWorldData, store: &Arc<Mutex<WorldStore>>, state: &mut WorldState, idx: usize,
    target: i64, spell: Restore, now: u64, requested: Option<Box<Feedback>>, out: &mut Vec<OutboundCmd>,
) -> bool {
    if !state.sim.living.bots[idx].buffs.can_cast(now, spell.magic) { return false; }
    let id=state.sim.living.bots[idx].id;
    let Some(from) = member(state, id, id) else {
        return false;
    };
    let Some(to) = nearby::target(state, id, target, requested.as_deref()) else {
        return false;
    };
    if id != target && !state.geodata.has_line_of_sight(point(&from), point(&to)) {
        return false;
    }
    let (x, y, z) = point(&from);
    emit_stop_move_if_moving(state, id, x, y, z, 0, now, out);
    let charges = if spell.boost {
        if target == id {
            state.sim.living.bots[idx].charge_visible_hunt(true)
        } else {
            state.sim.living.bots[idx].charge_attack(true)
        }
    } else {
        LoadedShots::default()
    };
    super::emit_bot_shot_charge(state, idx, charges, out);
    let delay = spell.delay(charges);
    let release = now.saturating_add(delay.max(1) as u64);
    let feedback = requested.or_else(|| {
        if spell.mana { return None; }
        state.sim.living.bot_visibility.orders.accepted(id, Service::Heal, target, now)
    });
    let pve = state.sim.living.bot_visibility.pve.entry(id).or_default();
    pve.care.cast = Some(Pending {
        feedback,
        emergency: !spell.mana && target!=id && to.hp < to.max_hp*0.45,
        target,
        spell,
        release,
        charges,
    });
    pve.next_action_ms = release;
    state.sim.living.bots[idx]
        .buffs
        .reserve(spell.id, now, spell.reuse.max(delay) as u64);
    let start = encode_skill_started(
        id as i32,
        target as i32,
        spell.id as i32,
        spell.level,
        delay as i32,
        spell.reuse.min(i64::from(i32::MAX)) as i32,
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
        from.hp as f64 - spell.hp_cost,
        from.mp as f64 - spell.cost,
        out,
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    mod defense;

    pub(super) const LEADER: u32 = 713;
    pub(super) fn companion(
        runtime: &GameRuntime,
        state: &mut WorldState,
        class: u32,
        hp: f32,
        mp: f32,
    ) -> i64 {
        numbered(runtime, state, class, hp, mp, 333)
    }

    fn numbered(
        runtime: &GameRuntime,
        state: &mut WorldState,
        class: u32,
        hp: f32,
        mp: f32,
        seq: u64,
    ) -> i64 {
        let mut b = crate::game_server::bots::living_world::make_bot_with_class(
            &runtime.world_data,
            &[],
            &runtime.store,
            seq,
            "human",
            seq,
            Some(60),
            1000,
            78,
            Some(class),
            None,
            None,
        )
        .unwrap();
        b.activity = "party_companion".into();
        b.phase = "hot".into();
        b.merchant_title = None;
        (b.loc_x, b.loc_y, b.loc_z) = (120_000, 120_000, -3_000);
        let id = b.id;
        let mut spec = l2_hot_world_core::EntitySpec {
            entity_id: id as u32,
            flags: FLAG_ALIVE,
            hp: b.hp as f32,
            max_hp: b.max_hp as f32,
            mp: b.mp as f32,
            max_mp: b.max_mp as f32,
            cp: 0.,
            max_cp: 0.,
            hp_regen: 0.,
            mp_regen: 0.,
            cp_regen: 0.,
            x: 120000.,
            y: 120000.,
            z: -3000.,
            move_speed: 120.,
            aggro_radius: 0.,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        };
        state.hot_world.upsert_entity(spec).unwrap();
        spec.entity_id = LEADER;
        spec.hp = hp;
        spec.max_hp = 1000.;
        spec.mp = mp;
        spec.max_mp = 1000.;
        spec.x += 80.;
        state.hot_world.upsert_entity(spec).unwrap();
        let view =
            super::super::super::bot_visibility::build_bot_view_no_store(&b, &runtime.world_data);
        let living = &mut state.sim.living;
        living.add_bot(b);
        living.bot_visibility.insert_test_tracked(id);
        living.bot_visibility.insert_test_view(id, view);
        living.bot_visibility.pve.insert(id, Default::default());
        let mut viewer = ConnSession::new([0; 8]);
        viewer.phase = ConnPhase::InWorld;
        viewer.known_bots.insert(id);
        state.sessions.insert(1, viewer);
        state.char_to_conn.insert(i64::from(LEADER), 1);
        state.sim.parties.insert_test_party(
            LEADER.into(),
            0,
            &[(LEADER.into(), "Lead"), (id, "Heal")],
        );
        id
    }

    #[test]
    fn healer_offers_once_and_does_not_auto_accept_or_revive_a_new_death() {
        let (_dir, r) = teleport::tests::setup_runtime();
        let mut state = r.state.lock().unwrap();
        let id = companion(&r, &mut state, 16, 0., 100.);
        let slot = state.sim.living.by_id[&id];
        state.hot_world.set_flags(LEADER, 0);
        let b = &state.sim.living.bots[slot];
        let rescue = b
            .profile
            .as_ref()
            .unwrap()
            .tactics
            .rescue
            .expect("bishop knows resurrection");
        assert!(rescue.percent > 0. && rescue.mp > 0.);
        let mp = b.mp;
        let out = &mut Vec::new();
        let start = 10_000;
        assert!(tick(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            start,
            start,
            out
        ));
        let release = state.sim.living.bot_visibility.pve[&id]
            .care
            .rescue
            .as_ref()
            .unwrap()
            .release;
        assert!(release > start && state.sim.living.bots[slot].mp < mp);
        assert!(state.sessions[&1].pending_resurrect.is_none());
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .rescue_window
            .new_death();
        assert!(tick(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            release,
            release,
            out
        ));
        assert!(state.sessions[&1].pending_resurrect.is_none());
        let now = release + rescue.reuse + 10_000;
        assert!(tick(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            now,
            now,
            out
        ));
        let release = state.sim.living.bot_visibility.pve[&id]
            .care
            .rescue
            .as_ref()
            .unwrap()
            .release;
        assert!(tick(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            release,
            release,
            out
        ));
        let offer = state.sessions[&1].pending_resurrect.unwrap();
        assert_eq!(offer.requester_id, id as i32);
        assert_eq!(offer.restore_pct, rescue.percent);
        assert_eq!(
            state.hot_world.get_entity(LEADER).unwrap().flags & FLAG_ALIVE,
            0
        );
        state.sessions.get_mut(&1).unwrap().pending_resurrect = None;
        let later = release + 100_000;
        assert!(!rescue::try_start(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            later,
            later,
            out
        ));
        assert_eq!(state.sim.living.work.resurrection_offers, 1);
    }

    #[test]
    fn companion_scroll_is_debited_at_release_only_with_a_valid_corpse() {
        let (_dir, r) = teleport::tests::setup_runtime();
        let mut state = r.state.lock().unwrap();
        let id = companion(&r, &mut state, 2, 0., 100.);
        let slot = state.sim.living.by_id[&id];
        state.hot_world.set_flags(LEADER, 0);
        let out = &mut Vec::new();
        let start = 10_000;
        let b = &mut state.sim.living.bots[slot];
        b.profile
            .as_mut()
            .unwrap()
            .kit
            .items
            .retain(|i| !matches!(i.self_id, 737 | 3936 | 3959));
        assert!(!rescue::try_start(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            start,
            start,
            out
        ));
        state.sim.living.bots[slot]
            .bag
            .push(crate::persistence::AddItemSpec {
                self_id: 737,
                amount: 1,
                stackable: true,
                slot: 0,
                enchant: 0,
                name: "Scroll".into(),
            });
        assert!(rescue::try_start(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            start,
            start,
            out
        ));
        let release = state.sim.living.bot_visibility.pve[&id]
            .care
            .rescue
            .as_ref()
            .unwrap()
            .release;
        assert_eq!(state.sim.living.bots[slot].spare(737), 1);
        state
            .hot_world
            .set_position(LEADER, 124000., 120000., -3000.);
        assert!(tick(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            release,
            release,
            out
        ));
        assert_eq!(state.sim.living.bots[slot].spare(737), 1);
        assert!(state.sessions[&1].pending_resurrect.is_none());
        state
            .hot_world
            .set_position(LEADER, 120010., 120000., -3000.);
        let now = release + 120_000;
        assert!(rescue::try_start(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            now,
            now,
            out
        ));
        let release = state.sim.living.bot_visibility.pve[&id]
            .care
            .rescue
            .as_ref()
            .unwrap()
            .release;
        assert!(tick(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            release,
            release,
            out
        ));
        assert_eq!(state.sim.living.bots[slot].spare(737), 0);
        assert_eq!(
            state.sessions[&1].pending_resurrect.unwrap().restore_pct,
            0.
        );
    }

    #[test]
    fn companion_buffs_self_between_pulls_and_refreshes_the_visible_profile() {
        let (_dir, r) = teleport::tests::setup_runtime();
        let mut state = r.state.lock().unwrap();
        let id = companion(&r, &mut state, 17, 1000., 1000.);
        let slot = state.sim.living.by_id[&id];
        let mp = state.sim.living.bots[slot].mp;
        let mut out = Vec::new();
        assert!(tick(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            10000,
            10000,
            &mut out
        ));
        let pending = state.sim.living.bot_visibility.pve[&id]
            .care
            .buff
            .as_ref()
            .unwrap();
        let release = pending.release;
        assert!(release > 10000);
        assert!(state.sim.living.bots[slot].mp < mp);
        assert!(state.sim.living.bots[slot].buffs.active.is_empty());
        assert!(tick(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            release,
            release,
            &mut out
        ));
        let b = &state.sim.living.bots[slot];
        let eff = &b.buffs.active[0];
        assert_eq!(eff.source_id, id as u32);
        let after = super::super::super::bot_visibility::build_bot_view_no_store(b, &r.world_data);
        assert_eq!(
            after.view.run_speed as f64,
            b.profile.as_ref().unwrap().run_speed
        );
        assert_eq!(state.sim.living.work.hot_buffs, 1);
        assert!(
            out.iter()
                .any(|c| matches!(c,OutboundCmd::Send(1,f) if f[2]==0x76))
        );
    }

    #[test]
    fn chant_spends_once_and_restores_the_party_on_intervals() {
        let (_dir, r) = teleport::tests::setup_runtime();
        let mut state = r.state.lock().unwrap();
        let id = companion(&r, &mut state, 52, 500., 800.);
        let slot = state.sim.living.by_id[&id];
        let b = &mut state.sim.living.bots[slot];
        let mut kit = b.profile.take().unwrap().kit;
        kit.skills = vec![(1229, 1, false)];
        crate::game_server::bots::profile::refresh(b, &r.world_data, kit, &[], true);
        let before = state.hot_world.get_entity(id as u32).unwrap().mp;
        let mut out = vec![];
        let now = 1000;
        assert!(tick(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            now,
            now,
            &mut out
        ));
        let cast = state.sim.living.bot_visibility.pve[&id].care.cast.clone().unwrap();
        assert_eq!(cast.spell.id, 1229);
        assert!(cast.spell.periodic_only);
        assert!(state.sim.living.bots[slot].mp < before as f64);
        assert!(state.sessions[&1].effects.is_empty());
        assert!(tick(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            cast.release,
            2100,
            &mut out
        ));
        assert_eq!(state.hot_world.get_entity(LEADER).unwrap().hp, 500.);
        let effect = state.sessions[&1]
            .effects
            .iter()
            .find(|e| e.id == 1229)
            .unwrap();
        assert_eq!(effect.hot.unwrap().next_at_ms, 3100);
        assert_eq!(state.sim.living.work.hot_periodic_heals, 2);
        assert_eq!(
            state.sim.living.bots[slot].buffs.active[0]
                .hot
                .unwrap()
                .next_at_ms,
            cast.release + 1000
        );
        assert!(choose(&state, slot, cast.release + 1000).is_none());
    }

    #[test]
    fn requests_allow_top_off_but_never_skip_cost_reuse_or_overheal() {
        use crate::game_server::bots::companions::orders::Service;
        let (_dir, r) = teleport::tests::setup_runtime();
        let mut state = r.state.lock().unwrap();
        let id = companion(&r, &mut state, 16, 900., 800.);
        let slot = state.sim.living.by_id[&id];
        let mut out = Vec::new();
        let target = i64::from(LEADER);
        assert!(choose(&state,slot,10_000).is_none());
        state.sim.living.bot_visibility.orders.request(id,target,Service::Heal,target,10_000,None);
        assert_eq!(choose(&state,slot,10_000).unwrap().0,target);
        assert!(choose(&state,slot,25_000).is_none());
        let mp=state.sim.living.bots[slot].mp;
        assert!(tick(&r.world_data,&r.store,&mut state,slot,10_000,10_000,&mut out));
        assert!(state.sim.living.bots[slot].mp < mp);
        assert!(state.sim.living.bot_visibility.orders.requested(id,Service::Heal,10_001).is_none());
        let cast=state.sim.living.bot_visibility.pve[&id].care.cast.clone().unwrap();
        assert_eq!(state.hot_world.get_entity(LEADER).unwrap().hp,900.);
        assert!(tick(&r.world_data,&r.store,&mut state,slot,cast.release,cast.release,&mut out));
        let hp=state.hot_world.get_entity(LEADER).unwrap().hp;
        assert!(hp>900. && hp<=1000.);
    }

    #[test]
    fn learned_heal_spends_mp_on_cast_and_heals_only_at_release() {
        let (_dir, r) = teleport::tests::setup_runtime();
        let mut state = r.state.lock().unwrap();
        let id = companion(&r, &mut state, 16, 80., 800.);
        let slot = state.sim.living.by_id[&id];
        let mp = state.sim.living.bots[slot].mp;
        let mut out = Vec::new();
        assert!(tick(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            10_000,
            10_000,
            &mut out
        ));
        let cast = state.sim.living.bot_visibility.pve[&id].care.cast.clone().unwrap();
        assert_eq!(cast.target, LEADER as i64);
        assert!(state.sim.living.bots[slot].mp < mp);
        assert!(cast.release > 10000 && !cast.spell.mana);
        assert!(
            out.iter()
                .any(|c| matches!(c,OutboundCmd::Send(1,f) if f[2]==0x48))
        );
        for time in [cast.release - 1, cast.release] {
            assert!(tick(
                &r.world_data,
                &r.store,
                &mut state,
                slot,
                time,
                time,
                &mut out
            ));
            let hp = state.hot_world.get_entity(LEADER).unwrap().hp;
            assert_eq!(hp > 80., time == cast.release);
        }
        assert_eq!(state.sim.living.work.hot_heals, 1);
        assert!(
            out.iter()
                .any(|c| matches!(c,OutboundCmd::Send(1,f) if f[2]==0x76))
        );
        assert!(out.iter().any(|c|matches!(c,OutboundCmd::Send(1,f) if f[2]==0x0e && u32::from_le_bytes(f[3..7].try_into().unwrap())==LEADER)));
    }

    #[test]
    fn no_healing_after_range_or_party_loss_and_no_free_recharge_loop() {
        let (_dir, r) = teleport::tests::setup_runtime();
        let mut state = r.state.lock().unwrap();
        let id = companion(&r, &mut state, 42, 1000., 10.);
        let slot = state.sim.living.by_id[&id];
        let mut out = Vec::new();
        assert!(tick(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            10_000,
            10_000,
            &mut out
        ));
        let pending = state.sim.living.bot_visibility.pve[&id].care.cast.clone().unwrap();
        assert!(pending.spell.mana);
        let before = state.sim.living.bots[slot].mp;
        state
            .hot_world
            .set_position(LEADER, 124000., 120000., -3000.);
        assert!(tick(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            pending.release,
            pending.release,
            &mut out
        ));
        assert_eq!(state.hot_world.get_entity(LEADER).unwrap().mp, 10.);
        state
            .hot_world
            .set_position(LEADER, 120100., 120000., -3000.);
        let groups = std::mem::take(&mut state.sim.parties);
        land(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            pending.clone(),
            pending.release,
            pending.release,
            &mut out,
        );
        assert_eq!(state.hot_world.get_entity(LEADER).unwrap().mp, 10.);
        state.sim.parties = groups;
        land(
            &r.world_data,
            &r.store,
            &mut state,
            slot,
            pending.clone(),
            pending.release,
            pending.release,
            &mut out,
        );
        assert!(state.hot_world.get_entity(LEADER).unwrap().mp > 10.);
        assert_eq!(state.sim.living.work.hot_recharges, 1);
        assert_eq!(before, state.sim.living.bots[slot].mp);
    }
}
