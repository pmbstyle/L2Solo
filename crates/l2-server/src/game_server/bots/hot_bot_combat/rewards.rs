//! One corpse has one reward dispatcher. Player parties also receive loot
//! and quest credit through the normal NPC death pipeline.
use super::*;
use crate::game_server::bots::loot;
use l2_cold_world_core::{rewards::calc_strong_type_kill_rewards, rng::FastRng};
use l2_party_core::is_within_party_reward_radius;

#[allow(clippy::too_many_arguments)]
pub(in crate::game_server) fn apply_hit(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    bot_id: i64,
    target: u32,
    damage: i32,
    overhit: bool,
    epoch_now: u64,
    wall_now: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    apply_source(
        world,
        store,
        state,
        bot_id,
        bot_id as u32,
        target,
        damage,
        overhit,
        epoch_now,
        wall_now,
        None,
        outbound,
    )
    .1
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_source(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    bot_id: i64,
    source: u32,
    target: u32,
    damage: i32,
    overhit: bool,
    epoch_now: u64,
    wall_now: u64,
    animation: Option<&[u8]>,
    outbound: &mut Vec<OutboundCmd>,
) -> (i32, bool) {
    if damage <= 0 || state.npc_world.npcs.get(&target).is_none_or(|n| n.dead) {
        return (0, false);
    }
    let owner = companion_reward_owner(state, bot_id, target);
    let hit = crate::game_server::combat::apply_damage_to_npc_from_bot(
        world,
        store,
        state,
        source,
        target,
        damage,
        wall_now,
        outbound,
        owner,
        overhit,
        animation.map(|packet| (source, bot_id as u32, packet)),
    );
    let dealt = hit.dealt;
    if dealt > 0 && owner.is_none() {
        super::super::living_world::ambition::hit(
            world,
            state,
            bot_id,
            target,
            epoch_now as i64,
            outbound,
        );
    }
    let Some(npc) = state.npc_world.npcs.get(&target).filter(|npc| npc.dead) else {
        return (dealt, false);
    };
    state.sim.living.work.hot_npc_kills += 1;
    if owner.is_none() {
        state
            .sim
            .living
            .chatter
            .local(bot_id, super::super::chatter::Event::Victory);
    }
    if npc.template.raid_boss {
        crate::game_server::bots::living_world::raids::mark_kill(
            &mut state.sim.living,
            target,
            bot_id,
        );
    }
    let template = npc.template.self_id;
    if dealt > 0 {
        super::super::living_world::couriers::killed(
            state,
            bot_id,
            target,
            template,
            epoch_now as i64,
        );
    }
    if let Some(rule) = world.souls.sources.get(&template) {
        if !rule.boss() {
            super::soul::killed(world, state, bot_id, target, template, epoch_now);
        } else if owner.is_none() {
            // A player-led kill is already dispatched via kill_rewards.
            super::raid_crystals(world, state, bot_id, target, template);
        }
    }
    if owner.is_none() {
        let t = &state.npc_world.npcs[&target].template;
        let pool = calc_strong_type_kill_rewards(t.level, t.exp, t.sp, t.strong_type_max_hp_mul);
        award_bot_mob_kill(
            world,
            state,
            bot_id,
            Some(Corpse {
                object: target,
                epic_level: hit.epic_level,
            }),
            t.self_id,
            pool.0,
            pool.1,
            t.level,
            epoch_now,
            outbound,
        );
    }
    (dealt, true)
}

pub(super) struct Corpse {
    object: u32,
    epic_level: Option<i32>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn award_bot_mob_kill(
    world: &LoadedWorldData,
    state: &mut WorldState,
    bot_id: i64,
    corpse: Option<Corpse>,
    npc_id: u32,
    exp: f64,
    sp: f64,
    level: i32,
    epoch_now: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let epic_level = corpse.as_ref().and_then(|c| c.epic_level);
    let corpse = corpse.map(|c| c.object);
    let overhit = corpse
        .map(|target| progression::take_overhit_input(state, bot_id as u32, target))
        .unwrap_or_default();
    let living = &state.sim.living;
    let Some(&idx) = living.by_id.get(&bot_id) else {
        return;
    };
    let killer = &living.bots[idx];
    let rates = crate::game_server::kill_rewards::reward_rate_profile(&state.sim.config.general);
    let mut members = [0i64; 9];
    let mut levels = [0.; 9];
    let mut count = 0;
    let mut highest = 1;
    let mut spoiler = None;
    let roster = state
        .sim
        .parties
        .group_for_char(bot_id)
        .map(|(_, g)| g.roster.members())
        .or_else(|| living.hunting_party(bot_id))
        .unwrap_or(std::slice::from_ref(&bot_id));
    let position = corpse.and_then(|id| state.hot_world.get_entity(id));
    for &id in roster {
        if count == members.len() {
            break;
        }
        let Some(&slot) = living.by_id.get(&id) else {
            continue;
        };
        let bot = &living.bots[slot];
        if bot.dead
            || bot.hp <= 0.
            || state.char_to_conn.contains_key(&id)
            || members[..count].contains(&id)
            || !may_assist(state, bot_id, id)
        {
            continue;
        }
        if id != bot_id
            && !matches!(
                bot.activity.as_str(),
                "hunting" | "party_companion" | "raid"
            )
        {
            continue;
        }
        if let Some(npc) = position.as_ref() {
            let Some(s) = state.hot_world.get_entity(id as u32) else {
                continue;
            };
            if s.flags & FLAG_ALIVE == 0
                || !is_within_party_reward_radius(
                    f64::from(s.x) - f64::from(npc.x),
                    f64::from(s.y) - f64::from(npc.y),
                    f64::from(s.z) - f64::from(npc.z),
                )
            {
                continue;
            }
        } else if id != bot_id {
            continue;
        }
        members[count] = id;
        levels[count] = f64::from(bot.level.max(1));
        highest = highest.max(bot.level);
        if spoiler.is_none() {
            spoiler = bot.spoiler(world).map(|skill| (slot, skill));
        }
        count += 1;
    }
    if count == 0 {
        return;
    }
    let seed = epoch_now ^ (bot_id as u64).rotate_left(31) ^ killer.kills.rotate_left(47);
    let mut rng = FastRng::from_seed(seed);
    let level = f64::from(level.max(1));
    if exp > 0. {
        let mut rolled = loot::roll(
            world,
            npc_id,
            level,
            epic_level.unwrap_or(highest),
            &rates,
            spoiler.map(|(_, s)| s),
            if count > 1 { count } else { 0 },
            &mut rng,
        );
        if let Some((slot, _)) = spoiler {
            let living = &mut state.sim.living;
            if !rolled.spoil.is_empty() && (count > 1 || living.bots[slot].material_team()) {
                let slots = members[..count]
                    .iter()
                    .map(|id| living.by_id[id])
                    .collect::<Vec<_>>();
                let who = slots.iter().position(|&i| i == slot);
                for item in std::mem::take(&mut rolled.spoil) {
                    if living
                        .agreed_pickup(
                            world,
                            &slots,
                            item.self_id,
                            &item.name,
                            item.amount as i64,
                            item.stackable,
                            living.bots[slot].id,
                            true,
                        )
                        .is_some()
                    {
                        continue;
                    }
                    if !living.material_pickup(
                        world,
                        &slots,
                        item.self_id,
                        &item.name,
                        item.amount as i64,
                        item.stackable,
                        who,
                    ) && !living.gear_pickup(
                        world,
                        &slots,
                        item.self_id,
                        &item.name,
                        item.amount as i64,
                        living.bots[slot].id,
                    ) {
                        living.work.loot_stacks +=
                            living.bots[slot].collect(world, vec![item]) as u64;
                    }
                }
            } else {
                living.work.loot_stacks +=
                    living.bots[slot].collect(world, std::mem::take(&mut rolled.spoil)) as u64;
            }
        }
        if let Some(at) = position
            .as_ref()
            .map(support::point)
            .filter(|_| state.sim.living.bots[idx].activity == "hunting")
        {
            pickup::drop_at(
                world,
                state,
                at,
                &members[..count],
                rolled,
                &mut rng,
                epoch_now,
                outbound,
            );
        } else {
            // Instanced raid rosters leave combat when the boss dies. Their
            // private distribution does not drop items into a deserted field.
            let share = rolled.adena / count as i64;
            let rest = (rolled.adena % count as i64) as usize;
            let living = &mut state.sim.living;
            for (i, id) in members[..count].iter().enumerate() {
                let bot = &mut living.bots[living.by_id[id]];
                bot.adena = bot.adena.saturating_add(share + i64::from(i < rest));
            }
            let owner = living.by_id[&members[rolled.owner]];
            if count > 1 && !rolled.items.is_empty() {
                let slots = members[..count]
                    .iter()
                    .map(|id| living.by_id[id])
                    .collect::<Vec<_>>();
                for item in rolled.items {
                    if living
                        .agreed_pickup(
                            world,
                            &slots,
                            item.self_id,
                            &item.name,
                            item.amount as i64,
                            item.stackable,
                            members[rolled.owner],
                            false,
                        )
                        .is_some()
                    {
                        continue;
                    }
                    if !living.gear_pickup(
                        world,
                        &slots,
                        item.self_id,
                        &item.name,
                        item.amount as i64,
                        members[rolled.owner],
                    ) {
                        living.work.loot_stacks +=
                            living.bots[owner].collect(world, vec![item]) as u64;
                    }
                }
            } else {
                living.work.loot_stacks += living.bots[owner].collect(world, rolled.items) as u64;
            }
        }
    }
    let mut paid = crate::game_server::bots::shared_hunt::Paid::default();
    loot::distribute_xp(
        &levels[..count],
        level,
        (exp, sp),
        &rates,
        overhit,
        &mut rng,
        |i, xp, sp| {
            award_bot_share(world, state, members[i], xp, sp);
            let l = &mut state.sim.living;
            if let Some(&slot) = l.by_id.get(&members[i]) {
                l.bots[slot].gear_progress(&mut l.work, l.last_tick_ms, npc_id, 1, true);
            }
            paid.award(members[i], xp, sp);
        },
    );
    if let Some(npc) = corpse {
        state.sim.living.won_material_fight(idx);
        paid.settle(state, npc);
    }
}

pub(in crate::game_server) fn award_bot_share(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    bot_id: i64,
    gained_exp: i64,
    gained_sp: i64,
) {
    let Some(&idx) = state.sim.living.by_id.get(&bot_id) else {
        return;
    };
    let cap_level = state.sim.config.effective_max_level().max(1);
    let now = state.epoch_now_ms();
    state.sim.living.record_economy_round(world_data, idx, now, 1, false);
    let bot = &mut state.sim.living.bots[idx];
    bot.kills = bot.kills.saturating_add(1);
    let requested_exp = gained_exp.max(0) as u64;
    let (new_level, new_exp) = crate::game_server::bots::living_world::resolve_bot_exp_award(
        world_data,
        bot.level,
        bot.exp,
        requested_exp,
        cap_level,
    );
    let before_fight = bot.fight_facts();
    if bot.near_outcome(true, new_exp, now) {
        state.sim.living.work.risk_hot_blocks += 1;
    }
    let wash = bot.wash_award(new_exp, 0);
    bot.check_fight(&mut state.sim.living.trace, before_fight, now);
    if wash > 0 {
        state.sim.living.work.karma_washed_hot += wash;
        state
            .sim
            .living
            .bot_visibility
            .publish_karma(bot_id, bot.karma);
    }
    bot.exp = new_exp;
    bot.sp = bot.sp.saturating_add(gained_sp.max(0));

    let leveled_vitals = if new_level > bot.level {
        let previous = bot.level;
        bot.level = new_level;
        bot.check_level(
            &mut state.sim.living.trace,
            previous,
            world_data,
            &state.sim.living.hunt_index,
            &state.sim.living.spots,
            now,
        );
        let prev_class = bot.class_id;
        let promoted = crate::game_server::bots::living_world::resolve_profession_class(
            bot.class_id,
            new_level,
            bot.id,
        );
        bot.class_id = promoted;
        if promoted != prev_class {
            bot.role = infer_role(&ActorRoleInput {
                class_id: Some(i64::from(promoted)),
                level: None,
                bot_character_id: Some(bot.id),
            })
            .to_string();
        }
        let (max_hp, max_mp, max_cp) = world_data.vitals_for(bot.class_id, new_level as u32);
        bot.max_hp = max_hp;
        bot.max_mp = max_mp;
        bot.hp = max_hp;
        bot.mp = max_mp;
        Some((max_hp, max_mp, max_cp))
    } else {
        None
    };
    if let Some((max_hp, max_mp, max_cp)) = leveled_vitals {
        // Reuse the same atomic rank/character commit as cold and raid kills.
        state.sim.living.pending_training.insert(bot_id);
        state
            .sim
            .living
            .bot_visibility
            .set_tracked_cp(bot_id, max_cp, max_cp);
        // Drop cached BotActorView so combat picks upgraded class skills/passives
        // and sync_visible_bots rebuilds & broadcasts fresh CharInfo.
        state.sim.living.bot_visibility.invalidate_view(bot_id);
        let _ = state.hot_world.set_vitals(
            bot_id as u32,
            max_hp as f32,
            max_hp as f32,
            max_mp as f32,
            max_mp as f32,
            max_cp as f32,
            max_cp as f32,
        );
    }
}
