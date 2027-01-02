//! Commander feedback uses the same learned level and spendable items as
//! the actual cast. Check the relief engineer before reporting a shortage.
use super::*;
use orders::{Kind, Order};

fn notice(w: &LoadedWorldData, s: &WorldState, b: &BotState, cast: Option<u32>) -> Option<String> {
    let mut shortages = Vec::new();
    let mut check = |id: u32, need: i64, reason: &str| {
        if id == 0 || need <= 0 || b.spare(id) >= need {
            return;
        }
        let name = w
            .static_world
            .get_item_meta(id)
            .map(|i| i.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| id.to_string());
        shortages.push(format!("{need} {name} (has {}){reason}", b.spare(id)));
    };
    if let Some(pet) = s
        .npc_world
        .active_summon_for_owner(b.id)
        .and_then(|id| s.npc_world.summons.get(&id))
        .filter(|p| p.weapon.is_some())
    {
        if pet.next_item_consume_time_ms >= 0 {
            check(pet.item_consume_id, pet.item_consume_count, " for upkeep");
        }
    } else {
        let (def, level) = rules::SIEGE_SUMMONS
            .iter()
            .filter_map(|&id| {
                let skill = w.skill_def(id as u32)?;
                let rank = roster::skill(b, id as i32)?;
                let level = skill.resolve_level_def(rank)?;
                Some((skill, level, id as u32))
            })
            .min_by_key(|(_, v, id)| {
                (
                    cast != Some(*id),
                    b.spare(v.item_id as u32) < v.item_count as i64,
                )
            })
            .map(|(d, l, _)| (d, l))?;
        if cast.is_none() {
            check(level.item_id.max(0) as u32, i64::from(level.item_count), "");
        }
        check(
            def.summon_item_id_ot.max(0) as u32,
            i64::from(level.item_count_ot),
            " for upkeep",
        );
    }
    (!shortages.is_empty()).then(|| format!("{} needs {}.", b.name, shortages.join(", ")))
}

pub(super) fn message(
    w: &LoadedWorldData,
    s: &WorldState,
    groups: &[Group],
    order: &Order,
    casts: impl Fn(i64) -> Option<u32>,
) -> Option<String> {
    if order.kind != Kind::Golem {
        return None;
    }
    let mut first = None;
    for id in [order.engineer, order.backup].into_iter().flatten() {
        if !groups
            .iter()
            .any(|g| order.groups.contains(&g.members.group) && g.members.engineers.contains(&id))
        {
            continue;
        }
        let Some(b) = rosters::bot(s, id).filter(|b| !b.dead) else {
            continue;
        };
        let cast = casts(id);
        if let Some(line) = notice(w, s, b, cast) {
            if cast.is_some() || s.npc_world.active_summon_for_owner(id).is_some() {
                return Some(line);
            }
            first.get_or_insert(line);
        } else {
            return None;
        }
    }
    first
}
