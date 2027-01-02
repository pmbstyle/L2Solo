//! A visible healer can help the speaker without inventing a party.
//! Party and clan spells never get a wider target set through this path.
use super::*;
use crate::game_server::bots::living_world::BotState;
use l2_bot_ai_core::combat_policy::{HealSkillCandidate, skill_select_heal_index};
use l2_bot_ops_core::bot_roles::{ActorRoleInput, is_healer};

#[cfg(test)]
mod tests;

pub(in crate::game_server::bots) fn healer(b: &BotState) -> bool {
    is_healer(&ActorRoleInput {
        class_id: Some(b.class_id.into()),
        ..Default::default()
    }) && b
        .profile
        .as_ref()
        .is_some_and(|p| p.tactics.restores.iter().any(single))
}

fn single(s: &Restore) -> bool {
    !s.self_only && !s.mana && !s.group && !s.clan_only
}

// This exception to party membership is local to an explicit heal.
// An ordinary cast can never fall back to a bystander after a party split.
pub(super) fn target(
    s: &WorldState,
    bot: i64,
    target: i64,
    f: Option<&Feedback>,
) -> Option<EntitySnapshot> {
    if let Some(q) = f.filter(|q| q.outside_party()) {
        if !q.present(s, bot, target) {
            return None;
        }
        let l = &s.sim.living;
        let b = &l.bots[*l.by_id.get(&bot)?];
        if !matches!(b.activity.as_str(), "hunting" | "idle" | "town")
            || b.party_id.is_some()
            || b.errand.is_some()
            || b.dead
            || b.phase != "hot"
            || b.karma > 0
            || b.war_patrol()
            || b.clan_duty()
            || s.char_to_conn.contains_key(&bot)
            || l.bot_visibility.is_retaliating(bot)
        {
            return None;
        }
        let to = s.hot_world.get_entity(u32::try_from(target).ok()?)?;
        let from = s.hot_world.get_entity(u32::try_from(bot).ok()?)?;
        return (to.hp > 0.
            && to.flags & FLAG_ALIVE != 0
            && (from.x - to.x).hypot(from.y - to.y) <= 900.)
            .then_some(to);
    }
    member(s, bot, target)
}

pub(in crate::game_server::bots) fn heal(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    bot: i64,
    ru: bool,
    feedback: impl FnOnce(&mut WorldState, i64) -> Option<Box<Feedback>>,
    out: &mut Vec<OutboundCmd>,
) -> Option<String> {
    let say = |en: &str, rus: &str| Some(if ru { rus.to_owned() } else { en.to_owned() });
    let busy = || say("I can't cast right now.", "Сейчас не могу колдовать.");
    let Some(session) = s.sessions.get(&cid) else {
        return busy();
    };
    let player = session.actor.as_ref()?.char_id;
    let now = s.epoch_now_ms().max(0) as u64;
    let l = &s.sim.living;
    let &i = l.by_id.get(&bot)?;
    let b = &l.bots[i];
    if !arrival::can_aid(s, cid, bot)
        || !b.buffs.can_attack(now)
        || !b
            .buffs
            .available(crate::game_server::bots::recovery::ACTION_LOCK, now)
        || l.bot_visibility.pve.get(&bot).is_some_and(|p| {
            p.engaged()
                || p.resting
                || p.under_attack
                || p.dispute.is_some()
                || p.next_action_ms > now
        })
    {
        return busy();
    }
    let (Some(from), Some(to)) = (member(s, bot, bot), s.hot_world.get_entity(player as u32))
    else {
        return busy();
    };
    if to.hp <= 0. || to.flags & FLAG_ALIVE == 0 {
        return say("You need a resurrection.", "Тебя надо воскресить.");
    }
    if to.hp >= to.max_hp {
        return say(
            "You're already at full health.",
            "У тебя уже полное здоровье.",
        );
    }
    let spells: Vec<_> = b
        .profile
        .as_ref()?
        .tactics
        .restores
        .iter()
        .filter(|v| single(v))
        .copied()
        .collect();
    let options: Vec<_> = spells
        .iter()
        .map(|v| HealSkillCandidate {
            target_kind: "friendly".into(),
            is_battle_heal: rt
                .world_data
                .skill_def(v.id)
                .is_some_and(|def| def.name.to_ascii_lowercase().contains("battle heal")),
            power: v.power,
            consumed_mp: v.cost,
        })
        .collect();
    let spell = spells[skill_select_heal_index(&options, false, false, false)? as usize];
    if !close(&from, &to, spell)
        || (from.x - to.x).hypot(from.y - to.y) > 900.
        || !s.geodata.has_line_of_sight(point(&from), point(&to))
    {
        return say("Get closer so I can cast.", "Подойди поближе.");
    }
    if spell.cost > f64::from(from.mp) {
        return say("I'm low on mana.", "Не хватает маны.");
    }
    if spell.hp_cost >= from.hp as f64
        || !spell.permitted(from.hp as f64, from.max_hp as f64)
        || !b.buffs.available(spell.id, now)
        || !b.buffs.can_cast(now, spell.magic)
        || covered(s, player, spell, now)
        || l.bot_visibility.orders.preference(bot, player, spell.id) == Some(false)
    {
        return busy();
    }
    let Some(response) = feedback(s, player) else {
        return busy();
    };
    if start_heal(
        &rt.world_data,
        &rt.store,
        s,
        i,
        player,
        spell,
        now,
        Some(response),
        out,
    ) {
        None
    } else {
        busy()
    }
}
