use super::*;

pub(in crate::game_server) struct Ticket {
    pub owner: i64,
    pub token: String,
    pub slot: u32,
}
pub(in crate::game_server) fn ticket(
    s: &WorldState,
    id: i64,
    object: u32,
) -> Option<(String, u32)> {
    let t = s.sim.alliance.chests.get(&object)?;
    (t.owner == id).then(|| (t.token.clone(), t.slot))
}

pub(super) fn refresh(
    w: &LoadedWorldData,
    s: &mut WorldState,
    _clan: i64,
    old: Option<&Quest>,
    q: &Quest,
    out: &mut Out,
) {
    let before = old.and_then(|v| v.chests.as_ref());
    let after = q
        .chests
        .as_ref()
        .filter(|c| q.stage == Stage::Gathering && !q.blood_obtained && c.bingo < 4);
    let Some(courier) = q.members.iter().find(|m| m.blood) else {
        return;
    };
    let id = courier.id;
    if before.is_some() && after.is_none_or(|v| Some(&v.token) != before.map(|c| &c.token)) {
        s.sim.alliance.chests.retain(|_, v| v.owner != id);
        npc_world::clear_quest_spawns_for_owner(s, id, Some(QUEST_ID), None, out);
    }
    let Some(round) = after else {
        return;
    };
    if before.is_some_and(|c| c.token == round.token) {
        return;
    }
    let delay = round.deadline.saturating_sub(s.epoch_now_ms());
    if delay <= 0 {
        return;
    }
    // Runtime object IDs are not stable over a restart. Never reroll
    // remaining types, respawn a spent slot or extend the attempt.
    let mut layout = l2_hot_combat_core::CombatRng::new(u64::from(round.layout_seed));
    let mut legacy = round
        .kills
        .iter()
        .filter(|&&k| k > ALLIANCE_CHEST_LOCS.len() as u32)
        .count();
    for (i, [x, y, z]) in ALLIANCE_CHEST_LOCS.into_iter().enumerate() {
        let npc = 5173 + (layout.next_f64() * 5.) as u32;
        let slot = (i + 1) as u32;
        if round.kills.contains(&slot) {
            continue;
        }
        if legacy > 0 {
            legacy -= 1;
            continue;
        }
        if let Some(object) =
            npc_world::spawn_quest_npc(w, s, id, QUEST_ID, npc, x, y, z, delay as u64, out)
        {
            s.sim.alliance.chests.insert(
                object,
                Ticket {
                    owner: id,
                    token: round.token.clone(),
                    slot,
                },
            );
        }
    }
}
