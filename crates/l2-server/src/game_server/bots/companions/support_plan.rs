//! Explicit support assignments. Auto selections depend on current health,
//! learned ranks and equipment, and never become saved preferences.
use super::WorldState;
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::game_server) struct Assignment {
    pub provider: i64,
    pub target: i64,
    pub skill: u32,
    pub enabled: bool,
}

pub(in crate::game_server) fn decode(
    value: Option<&Value>,
    owner: i64,
    providers: &[i64],
) -> Result<Option<Vec<Assignment>>, &'static str> {
    const ERROR: &str = "Invalid saved support plan. Use .partysave again.";
    let Some(value) = value else { return Ok(None) };
    let mut keys = HashSet::new();
    let mut orders = vec![];
    for v in value.as_array().ok_or(ERROR)? {
        let provider = v["providerId"].as_i64().ok_or(ERROR)?;
        let target = v["targetId"].as_i64().ok_or(ERROR)?;
        let skill = v["skillId"]
            .as_u64()
            .and_then(|id| u32::try_from(id).ok())
            .filter(|&id| id > 0)
            .ok_or(ERROR)?;
        let enabled = v["enabled"].as_bool().ok_or(ERROR)?;
        if !providers.contains(&provider)
            || target != owner && !providers.contains(&target)
            || !keys.insert((provider, target, skill))
        {
            return Err(ERROR);
        }
        orders.push(Assignment {
            provider,
            target,
            skill,
            enabled,
        });
    }
    Ok(Some(orders))
}

pub(in crate::game_server) fn saved(state: &WorldState, owner: i64, main: &[i64]) -> Vec<Value> {
    let mut plan = vec![];
    for &provider in main {
        for ((target, skill), enabled) in state
            .sim
            .living
            .bot_visibility
            .orders
            .preferences(owner, provider)
        {
            if target == owner || main.contains(&target) {
                plan.push(json!({"providerId":provider,"targetId":target,"skillId":skill,"enabled":enabled}));
            }
        }
    }
    plan
}

pub(in crate::game_server) fn apply(
    state: &mut WorldState,
    owner: i64,
    main: &[i64],
    a: Assignment,
) -> bool {
    let Assignment {
        provider,
        target,
        skill,
        enabled,
    } = a;
    if !main.contains(&provider) || target != owner && !main.contains(&target) {
        return false;
    }
    let Some((p, group)) = state.sim.parties.group_for_char(owner) else {
        return false;
    };
    if !group.roster.is_leader(owner)
        || !group.roster.contains(target)
        || !group.roster.contains(provider)
        || state.sim.parties.squad(p).is_some()
    {
        return false;
    }
    let l = &mut state.sim.living;
    let Some(&i) = l.by_id.get(&provider) else {
        return false;
    };
    let b = &l.bots[i];
    let Some(t) = b.profile.as_ref().map(|p| &p.tactics) else {
        return false;
    };
    if b.activity != "party_companion" {
        return false;
    }
    if let Some(buff) = t.buffs.iter().find(|s| s.template.id == skill) {
        if buff.self_only && provider != target {
            return false;
        }
        if enabled {
            for &other in main {
                if let Some(peer) = l
                    .by_id
                    .get(&other)
                    .and_then(|&i| l.bots[i].profile.as_ref())
                {
                    for spell in &peer.tactics.buffs {
                        if buff.matches(&spell.template)
                            && l.bot_visibility
                                .orders
                                .preference(other, target, spell.template.id)
                                == Some(true)
                        {
                            l.bot_visibility.orders.set_preference(
                                owner,
                                other,
                                target,
                                spell.template.id,
                                None,
                            );
                        }
                    }
                }
            }
        }
    } else if !t.restores.iter().any(|s| {
        s.id == skill && (!s.mana || target != provider) && (!s.self_only || target == provider)
    }) {
        return false;
    }
    l.bot_visibility
        .orders
        .set_preference(owner, provider, target, skill, Some(enabled));
    true
}

pub(in crate::game_server) fn restore(
    state: &mut WorldState,
    owner: i64,
    main: &[i64],
    orders: &[Assignment],
) -> usize {
    state
        .sim
        .living
        .bot_visibility
        .orders
        .reset_support(owner, main);
    orders
        .iter()
        .filter(|&&a| apply(state, owner, main, a))
        .count()
}

use super::super::living_world::BotState;
use l2_c4_protocol::party_hub::{Entry, Row, Snapshot};

pub(in crate::game_server) fn snapshot(
    state: &WorldState,
    conn: u64,
    v: &mut Snapshot,
) -> Result<(), &'static str> {
    let owner = state
        .sessions
        .get(&conn)
        .and_then(|s| s.actor.as_ref())
        .ok_or("Player unavailable.")?;
    v.rows.push(Row {
        id: owner.char_id,
        name: owner.name.clone(),
        level: owner.level,
        class_id: Some(owner.class_id),
        ..Default::default()
    });
    let l = &state.sim.living;
    let members = state
        .sim
        .parties
        .group_for_char(owner.char_id)
        .filter(|(_, g)| g.roster.is_leader(owner.char_id))
        .map_or(&[][..], |(_, g)| g.roster.members());
    let bot = |id: &i64| l.by_id.get(id).map(|&i| &l.bots[i]);
    for &id in members {
        if let Some(b) = bot(&id) {
            v.rows.push(Row {
                id,
                name: b.name.clone(),
                level: b.level,
                class_id: Some(b.class_id as i32),
                ..Default::default()
            })
        }
    }
    v.total = v.rows.len();
    let has_healer = members
        .iter()
        .filter_map(bot)
        .any(|b| b.role == "healer" && !b.dead);
    let now = state.epoch_now_ms().max(0) as u64;
    let healer = |b: &BotState| b.role == "healer" || b.role == "buffer" && !has_healer;
    for index in 1..v.rows.len() {
        let Some(b) = bot(&v.rows[index].id) else {
            continue;
        };
        let Some(t) = b.profile.as_ref().map(|p| &p.tactics) else {
            continue;
        };
        let mut add =
            |id, level, kind, options: &dyn Fn(i64, Option<&BotState>) -> (bool, bool)| {
                let mut e = Entry {
                    provider: index,
                    id,
                    level,
                    kind,
                    ..Default::default()
                };
                for (n, row) in v.rows.iter().enumerate() {
                    let (allowed, auto) = options(row.id, bot(&row.id));
                    if !allowed {
                        continue;
                    }
                    let bit = 1 << n;
                    let setting = l.bot_visibility.orders.preference(b.id, row.id, id);
                    e.allowed |= bit;
                    if setting.unwrap_or(auto) {
                        e.assigned |= bit
                    }
                    if setting == Some(true) {
                        e.manual |= bit
                    }
                }
                if e.allowed != 0 {
                    v.plan.push(e)
                }
            };
        for buff in &t.buffs {
            add(
                buff.template.id,
                buff.template.level,
                if buff.group { 'a' } else { 'b' },
                &|id, target| {
                    let shield = target.map_or(owner.combat.shield_p_def > 0., |t| {
                        t.profile
                            .as_ref()
                            .is_some_and(|p| p.stats.shield_p_def > 0.)
                    });
                    let allowed = (!buff.self_only || id == b.id) && buff.accepts_equipment(shield);
                    let role = target.map_or_else(
                        || {
                            l2_bot_ops_core::bot_roles::infer_role(
                                &l2_bot_ops_core::bot_roles::ActorRoleInput {
                                    class_id: Some(owner.class_id as i64),
                                    level: Some(owner.level as f64),
                                    bot_character_id: Some(owner.char_id),
                                },
                            )
                        },
                        |t| t.role.as_str(),
                    );
                    (allowed, buff.useful(role, shield, false, &[], now))
                },
            );
        }
        for spell in &t.restores {
            if spell.mana && b.role != "healer"
                || !spell.mana && !matches!(b.role.as_str(), "healer" | "buffer")
            {
                continue;
            }
            add(
                spell.id,
                spell.level,
                if spell.mana { 'm' } else { 'h' },
                &|id, target| {
                    let clan = target.map_or(owner.clan_id, |t| t.clan_id);
                    let allowed = (!spell.mana || id != b.id)
                        && (!spell.self_only || id == b.id)
                        && (!spell.clan_only || b.clan_id > 0 && b.clan_id == clan);
                    (
                        allowed,
                        if spell.mana {
                            target.is_none_or(|t| {
                                t.profile.as_ref().is_some_and(|p| p.tactics.rest_mana)
                            })
                        } else {
                            healer(b)
                        },
                    )
                },
            )
        }
    }
    if v.plan.len() > 256 {
        return Err("Support list exceeds the party window limit.");
    }
    Ok(())
}

pub(in crate::game_server) fn update(
    state: &mut WorldState,
    conn: u64,
    view: &Snapshot,
    args: Option<&[&str]>,
) -> Result<String, &'static str> {
    let mut live = Snapshot::default();
    snapshot(state, conn, &mut live)?;
    if !live
        .rows
        .iter()
        .map(|r| r.id)
        .eq(view.rows.iter().map(|r| r.id))
    {
        return Err("Party changed. Check assignments.");
    }
    let owner = live.rows[0].id;
    let ids = live.rows[1..].iter().map(|r| r.id).collect::<Vec<_>>();
    let Some(args) = args else {
        state
            .sim
            .living
            .bot_visibility
            .orders
            .reset_support(owner, &ids);
        return Ok("Automatic support restored.".into());
    };
    const INVALID: &str = "Invalid assignment.";
    let [entry, row, enabled @ ("0" | "1")] = args else {
        return Err(INVALID);
    };
    let index = entry.parse::<usize>().map_err(|_| INVALID)?;
    let target = row.parse::<usize>().map_err(|_| INVALID)?;
    let Some((before, current)) = view.plan.get(index).zip(live.plan.get(index)) else {
        return Err(INVALID);
    };
    if (before.provider, before.id, before.level, before.kind)
        != (current.provider, current.id, current.level, current.kind)
    {
        return Err("Skills changed. Check assignments.");
    }
    if target >= live.rows.len() || before.allowed & current.allowed & (1 << target) == 0 {
        return Err("Unavailable target.");
    }
    let a = Assignment {
        provider: live.rows[current.provider].id,
        target: live.rows[target].id,
        skill: current.id,
        enabled: *enabled == "1",
    };
    if !apply(state, owner, &ids, a) {
        return Err(INVALID);
    }
    Ok(String::new())
}

#[cfg(test)]
pub(in crate::game_server) fn test_healer(
    rt: &crate::game_server::GameRuntime,
    state: &mut WorldState,
    id: i64,
) {
    let healer = super::super::living_world::make_bot_with_class(
        &rt.world_data,
        &[],
        &rt.store,
        333,
        "human",
        333,
        Some(60),
        1000,
        78,
        Some(16),
        None,
        None,
    )
    .unwrap();
    let l = &mut state.sim.living;
    let b = &mut l.bots[l.by_id[&id]];
    b.class_id = healer.class_id;
    b.role = "healer".into();
    b.profile = healer.profile;
}
