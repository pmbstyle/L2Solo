use super::*;
#[derive(Clone, Debug)]
pub(super) struct Strike {
    pub at: i64,
    pub object: u32,
    pub npc: u32,
    pub roll: f64,
    pub token: Option<String>,
}

fn active<'a>(s: &'a WorldState, b: &BotState, now: i64) -> Option<(&'a Quest, Duty)> {
    let m = b.courier.as_ref()?;
    if b.activity != "alliance" || b.dead || m.clan != b.clan_id || m.pending.is_some() {
        return None;
    }
    let q = s.sim.alliance.trials.get(&b.clan_id)?;
    let duty = q.duty(b.id, now)?;
    (q.started_at == m.started && m.duty == duty && alliance::online(s, q.leader_id))
        .then_some((q, duty))
}

pub(in crate::game_server::bots) fn chest_target(
    s: &WorldState,
    b: &BotState,
    object: u32,
    now: i64,
) -> bool {
    let Some((q, Duty::HuntChests)) = active(s, b, now) else {
        return false;
    };
    let Some(c) = q.chests.as_ref() else {
        return false;
    };
    s.npc_world
        .quest_spawns
        .get(&object)
        .is_some_and(|v| v.owner_char_id == b.id && v.quest_id == QUEST_ID)
        && s.sim
            .alliance
            .chests
            .get(&object)
            .is_some_and(|t| t.owner == b.id && t.token == c.token && !c.kills.contains(&t.slot))
}

pub(in crate::game_server::bots) fn objective(
    s: &WorldState,
    b: &BotState,
    now: i64,
) -> Option<u32> {
    active(s, b, now)?;
    b.courier.as_ref()?.target
}

/// Capture identity and RNG once on the actual killing blow. A busy SQLite
/// writer may delay settlement, never grant another roll or repeat an attack.
pub(in crate::game_server::bots) fn killed(
    s: &mut WorldState,
    id: i64,
    object: u32,
    npc: u32,
    now: i64,
) {
    if !ALLIANCE_HERBS.iter().any(|h| h.npc_id == npc) && !alliance_is_chest(f64::from(npc)) {
        return;
    }
    let Some(&i) = s.sim.living.by_id.get(&id) else {
        return;
    };
    let b = &s.sim.living.bots[i];
    let Some((_, duty)) = active(s, b, now) else {
        return;
    };
    if s.npc_world
        .npcs
        .get(&object)
        .is_none_or(|n| !n.dead || n.template.self_id != npc)
        || goals::position(s, object).is_none_or(|p| goals::distance(b, p) > 2500.)
    {
        return;
    }
    let (token, object) = match duty {
        Duty::Herb(kind) if kind == npc && !s.npc_world.quest_spawns.contains_key(&object) => {
            (None, object)
        }
        Duty::HuntChests if chest_target(s, b, object, now) => {
            let Some((token, slot)) = alliance::chests::ticket(s, id, object) else {
                return;
            };
            (Some(token), slot)
        }
        _ => return,
    };
    let roll = s.npc_world.rng.next_f64();
    let m = s.sim.living.bots[i].courier.as_mut().expect("bot has an active delivery");
    m.target = None;
    // A failed roll has no durable effect. Avoid an empty transaction.
    if token.is_some() || roll < ALLIANCE_DROP_CHANCE {
        m.pending = Some(Strike {
            npc,
            object,
            roll,
            at: now,
            token,
        });
    }
}
