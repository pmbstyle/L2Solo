//! Attack.nativeSkillTargets for a server-controlled hunter. Take a stable
//! list before dealing damage, since a kill can remove an entity or change
//! aggro and rewards. Only area casts query the AOI grid.
use super::*;
use crate::game_server::bots::{living_world::raids, tactics::Area};
use l2_hot_combat_core::is_facing;

pub(in crate::game_server::bots::hot_bot_combat) fn controlled_guard(
    s: &WorldState,
    target: u32,
) -> bool {
    let leader = s
        .npc_world
        .minion_leader_by_npc
        .get(&target)
        .copied()
        .unwrap_or(target);
    raids::guard_ids(s, leader).any(|id| raids::controlled(s, id))
}

fn inside(
    s: &mut WorldState,
    area: Area,
    from: &EntitySnapshot,
    center: &EntitySnapshot,
    to: &EntitySnapshot,
    head: i32,
) -> bool {
    let r = area.radius();
    let (dx, dy, dz) = (
        f64::from(center.x - to.x),
        f64::from(center.y - to.y),
        f64::from(center.z - to.z),
    );
    if dx * dx + dy * dy + dz * dz > r * r {
        return false;
    }
    if matches!(area, Area::Front(_))
        && !is_facing(
            from.x.into(),
            from.y.into(),
            head,
            to.x.into(),
            to.y.into(),
            120.,
        )
    {
        return false;
    }
    // A targeted explosion needs line of sight from the epicentre. The
    // separate caster-to-primary check has already passed.
    center.entity_id == to.entity_id
        || s.geodata
            .has_line_of_sight(support::point(center), support::point(to))
}

pub(super) fn victims(
    w: &LoadedWorldData,
    s: &mut WorldState,
    from: &EntitySnapshot,
    primary: &EntitySnapshot,
    area: Area,
    undead_only: bool,
    now: u64,
) -> Vec<i32> {
    let actor = from.entity_id;
    let id = i64::from(actor);
    let target = primary.entity_id;
    let center = if area.centered_on_caster() {
        from
    } else {
        primary
    };
    let head = s.sim.living.bot_visibility.tracked_head(id);
    if !inside(s, area, from, center, primary, head) || controlled_guard(s, target) {
        return Vec::new();
    }
    let mut ids = vec![target as i32];
    s.aoi_scratch_ids.clear();
    s.aoi_grid.query_radius_into(
        center.x.into(),
        center.y.into(),
        area.radius(),
        &mut s.aoi_scratch_ids,
    );
    for slot in 0..s.aoi_scratch_ids.len() {
        let tid = s.aoi_scratch_ids[slot];
        if tid == target || tid == actor {
            continue;
        }
        let Some(npc) = s.npc_world.npcs.get(&tid) else {
            continue;
        };
        // Do not pull a quest object, a separate raid, or a controlled
        // enemy. Keep private fights private, including pending player hits.
        if npc.dead
            || (undead_only && !npc.template.undead)
            || npc.template.raid_boss
            || s.npc_world.quest_spawns.contains_key(&tid)
            || npc.template.self_id == 5181
            || npc
                .combat
                .is_some_and(|c| c.target_id != 0 && !may_assist(s, id, i64::from(c.target_id)))
            || raids::controlled(s, tid)
            || !is_huntable_mob(w, s, actor, tid, now)
        {
            continue;
        }
        if let Some(victim) = s.hot_world.get_entity(tid)
            && inside(s, area, from, center, &victim, head)
        {
            ids.push(tid as i32);
        }
    }
    // Primary comes first. Grid traversal order must not change RNG,
    // over-hit ownership or the target list in MagicSkillLaunched.
    ids[1..].sort_unstable();
    ids.dedup();
    ids
}
