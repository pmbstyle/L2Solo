use super::*;
use l2_hot_combat_core::EffectKind;
pub(in crate::game_server) const KEY: &str = "clan_alliance_poison";

/// Store the visible debuff normally. The journal owns its expiry and the
/// lethal HP clock, so a login cannot restart the hour or double the DoT.
pub(super) fn refresh(
    w: &LoadedWorldData,
    db: &Store,
    s: &mut WorldState,
    q: &Quest,
    out: &mut Out,
) {
    let now = s.epoch_now_ms();
    let id = q.leader_id;
    let Some(&conn) = s.char_to_conn.get(&id) else {
        s.sim.alliance.poison.remove(&id);
        return;
    };
    let Some(p) = s.sessions.get_mut(&conn) else {
        return;
    };
    let ms = s.wall_clock.now_ms();
    let exists = p.effects.iter().any(|e| e.key == KEY);
    if !q.poisoned(now) || !alive(s, id) {
        s.sim.alliance.poison.remove(&id);
        if exists {
            let p = s.sessions.get_mut(&conn).expect("active connection has a session");
            p.effects.retain(|e| e.key != KEY);
            p.next_effect_expiry_ms = effects::next_expiry_ms(&p.effects);
            effects::refresh_player_after_effect_change(w, db, s, conn, ms, true, out);
        }
        return;
    }
    let clock = &mut s.sim.alliance.poison;
    if clock.get(&id).is_none_or(|v| v.0 != conn) {
        clock.insert(id, (conn, now));
    }
    if exists {
        return;
    }
    let end = q
        .poisoned_at
        .expect("poison timer has started")
        .saturating_add(ALLIANCE_POISON_DURATION_MS.into());
    let effect = effects::ActiveEffect {
        key: KEY.into(),
        id: ALLIANCE_POISON_SKILL_ID,
        level: 1,
        name: "Poison of Death".into(),
        kind: EffectKind::Debuff,
        category: KEY.into(),
        stack_family: None,
        stack_order: 0.,
        dispellable: false,
        toggle: false,
        stats: Vec::new(),
        conditional_stats: Vec::new(),
        bool_stats: vec![("immobile".into(), true)],
        dot: None,
        hot: None,
        mana_dot: None,
        mana_hot: None,
        source_playable: false,
        source_id: id as u32,
        expires_at_ms: Some(ms.saturating_add(end.saturating_sub(now).max(0) as u64)),
        sequence: 0,
    };
    let _ = s.hot_world.stop_movement(id as u32);
    s.sessions.get_mut(&conn).expect("active connection has a session").player_approach = None;
    effects::apply_direct_effect_to_player(w, db, s, id as u32, effect, ms, out);
}

pub(super) fn tick(
    w: &LoadedWorldData,
    db: &Store,
    s: &mut WorldState,
    clan: i64,
    now: i64,
    out: &mut Out,
) {
    let Some(q) = s.sim.alliance.trials.get(&clan) else {
        return;
    };
    let id = q.leader_id;
    let Some(&conn) = s.char_to_conn.get(&id) else {
        s.sim.alliance.poison.remove(&id);
        return;
    };
    if s.sessions
        .get(&conn)
        .is_none_or(|p| p.phase != ConnPhase::InWorld)
    {
        return;
    }
    if !alive(s, id) {
        died(w, db, s, id, out);
        return;
    }
    let wanted = q.poisoned(now);
    let active = s.sessions[&conn].effects.iter().any(|e| e.key == KEY);
    if active != wanted || (wanted && s.sim.alliance.poison.get(&id).is_none_or(|c| c.0 != conn)) {
        let q = q.clone();
        refresh(w, db, s, &q, out);
    }
    if !wanted {
        return;
    }
    let Some((_, last)) = s.sim.alliance.poison.get_mut(&id) else {
        return;
    };
    let interval = i64::from(ALLIANCE_POISON_INTERVAL_MS);
    let n = now.saturating_sub(*last) / interval;
    if n > 0 {
        *last = last.saturating_add(n * interval);
        let amount = ALLIANCE_POISON_DAMAGE.saturating_mul(u32::try_from(n).unwrap_or(u32::MAX));
        combat::alliance_sacrifice_or_poison(w, db, s, id as u32, Some(amount), out);
    }
}

pub(in crate::game_server) fn drink(
    rt: &GameRuntime,
    s: &mut WorldState,
    conn: u64,
    id: i64,
    object: i64,
    out: &mut Out,
) -> bool {
    if !load(&rt.world_data, &rt.store, s, out)
        || !online(s, id)
        || s.char_to_conn.get(&id) != Some(&conn)
    {
        return false;
    }
    let Some(&clan) = s.sim.alliance.actors.get(&id) else {
        return false;
    };
    if !s.sim.alliance.trials.get(&clan).is_some_and(|q| {
        q.leader_id == id && q.stage == Stage::Cured && q.item_object_ids.contains(&object)
    }) {
        return false;
    }
    act(
        &rt.world_data,
        &rt.store,
        s,
        clan,
        id,
        Some(Action::Drink),
        out,
    )
    .is_ok()
}
