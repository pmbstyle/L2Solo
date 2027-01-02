//! Tactics for player-led parties. Ordinary clan parties and clan command
//! groups share one order book per commander and siege window.
use super::*;
use l2_c4_protocol::siege_tactics as wire;
use l2_siege_core::orders;

mod posts;
mod targets;
#[cfg(test)]
mod tests;

use crate::game_server::GameRuntime;
use castle::SiegeFaction as Side;
use rosters::{Captain, Group};

mod book;
mod clear;
mod deployment;
mod field;
mod materials;
pub(super) use clear::advise;
pub(super) use deployment::Force;
mod rosters;

#[derive(Default)]
pub(super) struct Commands {
    posts: posts::Roster,
    ledgers: HashMap<i64, book::Ledger>,
    refresh_at: i64,
}

pub(in crate::game_server) fn preferred(s: &WorldState, clan: i64, name: Option<&str>) -> u32 {
    rosters::preferred(s, clan, name)
}

fn status(s: &WorldState, id: i64, now: i64) -> String {
    let Some(m) = s.sim.living.siege.member(id).filter(|m| m.commanded) else {
        return String::new();
    };
    if let Some(c) = m.cast
        && rules::SIEGE_SUMMONS.contains(&(c.skill as i32))
    {
        return format!("siege_summon:{}", c.release.saturating_sub(now as u64));
    }
    if let Some(pet) = s
        .npc_world
        .active_summon_for_owner(id)
        .and_then(|k| s.npc_world.summons.get(&k))
        && let Some(weapon) = pet.weapon.as_ref()
    {
        return if weapon.casting()
            || pet.control_mode == crate::game_server::summon::SummonControlMode::Attack
        {
            "siege_golem_attacking"
        } else if pet.control_mode == crate::game_server::summon::SummonControlMode::Move {
            "siege_golem_moving"
        } else {
            "siege_golem_ready"
        }
        .into();
    }
    m.status.into()
}

pub(in crate::game_server) fn snapshot(
    rt: &GameRuntime,
    s: &mut WorldState,
    conn: u64,
    castle: u32,
    action: &[&str],
    previous: Option<(i64, bool)>,
) -> wire::Snapshot {
    let mut model = wire::Snapshot {
        id: castle,
        castle: castle::castle_name(castle).into(),
        ..Default::default()
    };
    let Some(captain) = Captain::online(s, conn) else {
        model.message = book::LEADER.into();
        return model;
    };
    let Some(c) = s.sim.sieges.iter().find(|c| c.id == castle) else {
        model.message = "Siege unavailable.".into();
        return model;
    };
    if !s.sim.config.sieges.enabled || !s.sim.config.sieges.bot_sieges {
        model.message = "Siege tactics are disabled.".into();
        return model;
    }
    let now = s.epoch_now_ms();
    let active = c.active && (c.starts_at..c.ends_at).contains(&now);
    let side = rosters::side(s, c, captain.clan);
    let page = book::Page {
        castle,
        action,
        previous,
    };
    let mut commands = std::mem::take(&mut s.sim.living.siege.commands);
    let result = commands.prepare(s, &rt.store, captain, Some(&page), now);
    s.sim.living.siege.commands = commands;
    let brief = match result {
        Ok(v) => v,
        Err(reason) => {
            model.message = reason.into();
            return model;
        }
    };
    model.active = active;
    model.registered = side.is_some();
    model.defending = side == Some(Side::Defender);
    model.ready = brief.groups.iter().any(|g| !g.members.bots.is_empty());
    model.parties = brief
        .groups
        .iter()
        .map(|g| g.wire(s, |id| status(s, id, now)))
        .collect();
    model.message = brief.message.clone();
    if let Some(plan) = brief.plan(castle) {
        if matches!(
            model.message.as_str(),
            "" | "Order issued." | "Golem deployment is already assigned."
        ) && let Some(notice) = plan.active.iter().find_map(|o| {
            materials::message(&rt.world_data, s, &brief.groups, o, |id| {
                s.sim.living.siege.member(id)?.cast.map(|c| c.skill)
            })
        }) {
            model.message = notice;
        }
        model.orders = plan
            .active
            .iter()
            .map(|o| wire::Active {
                id: o.id,
                kind: o.kind.name(),
                target: o.target.clone(),
                groups: o.groups.iter().map(|s| s.key()).collect(),
                engineer: o.engineer,
                backup: o.backup,
            })
            .collect();
    }
    model.targets = brief.boards[&castle]
        .targets
        .iter()
        .map(|t| wire::Target {
            key: t.row.key.clone(),
            label: t.row.label.clone(),
            at: t.row.at,
            flags: t.row.flags,
        })
        .collect();
    model
}
