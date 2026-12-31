//! Hot-world soulshot/spiritshot stock helpers: auto-shot first charge, manual load,
//! attack/cast reloads, loaded-shot state and the attack-packet grade flag.
//!
//! Pure rules live in `l2-hot-combat-core::shots` and `C4Spec/Shots.lean`; this module
//! binds them to session state, SQLite item rows and the C4 packets.

use l2_c4_protocol::game_responses::encode_skill_started;
use l2_hot_combat_core::shots::{self as rules, LoadedShots, ShotKind, WeaponRank};
use l2_items_core::item_skills;

use super::*;

const SLOT_WEAPON: usize = 7;
const SLOT_TWO_HAND: usize = 14;

/// Outcome of one `try_load_shot` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ShotLoadOutcome {
    pub kind: ShotKind,
    pub charged: bool,
    pub consumed: i64,
    pub skill_id: i32,
}

/// Equipped weapon `selfId` from paperdoll slot 7, else slot 14.
pub(super) fn equipped_weapon_self_id(actor: &PlayerActorView) -> Option<u32> {
    let raw = if actor.paperdoll[SLOT_WEAPON].self_id != 0 {
        actor.paperdoll[SLOT_WEAPON].self_id
    } else {
        actor.paperdoll[SLOT_TWO_HAND].self_id
    };
    let id = u32::try_from(raw).ok()?;
    (id != 0).then_some(id)
}

/// Equipped weapon C4 grade (unknown/missing = `none`).
pub(super) fn actor_weapon_rank(
    world_data: &LoadedWorldData,
    actor: &PlayerActorView,
) -> WeaponRank {
    equipped_weapon_self_id(actor)
        .and_then(|wid| world_data.static_world.get_item_meta(wid))
        .map(|meta| WeaponRank::parse(&meta.rank))
        .unwrap_or(WeaponRank::None)
}

/// `etc.soulshot` or `etc.spiritshot` per-action count of the equipped weapon (0 unarmed).
fn weapon_per_action(world_data: &LoadedWorldData, actor: &PlayerActorView, kind: ShotKind) -> u32 {
    let Some(wid) = equipped_weapon_self_id(actor) else {
        return 0;
    };
    let Some(template) = world_data.static_world.get_item(wid) else {
        return 0;
    };
    rules::weapon_shot_cost(kind, template.soulshots, template.spiritshots)
}

/// Attack-packet grade bits (0..=5) for the actor's equipped weapon rank.
pub(super) fn actor_weapon_grade_flag(world_data: &LoadedWorldData, actor: &PlayerActorView) -> u8 {
    actor_weapon_rank(world_data, actor).grade_flag()
}

/// Current loaded-shot flags for the session.
pub(super) fn loaded_shots(state: &WorldState, conn_id: u64) -> LoadedShots {
    state
        .sessions
        .get(&conn_id)
        .map(|session| LoadedShots {
            soulshot: session.soulshot_loaded,
            spiritshot: session.spiritshot_loaded,
            blessed_spiritshot: session.blessed_spiritshot_loaded,
        })
        .unwrap_or_default()
}

/// Current loaded-shot flags for an actor id (used by effect-land resolution).
pub(super) fn loaded_shots_for_actor(state: &WorldState, actor_id: u32) -> LoadedShots {
    state
        .char_to_conn
        .get(&i64::from(actor_id))
        .and_then(|conn_id| state.sessions.get(conn_id))
        .map(|session| LoadedShots {
            soulshot: session.soulshot_loaded,
            spiritshot: session.spiritshot_loaded,
            blessed_spiritshot: session.blessed_spiritshot_loaded,
        })
        .unwrap_or_default()
}

fn set_loaded_shots(state: &mut WorldState, conn_id: u64, loaded: LoadedShots) {
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.soulshot_loaded = loaded.soulshot;
        session.soulshot_state = if loaded.soulshot {
            if session.soulshot_state == 2 { 2 } else { 1 }
        } else {
            0
        };
        session.spiritshot_loaded = loaded.spiritshot;
        session.blessed_spiritshot_loaded = loaded.blessed_spiritshot;
    }
}

/// Applies the C4 Fatal Blow vs Backstab soulshot state transition on hit.
/// Returns `true` when the blow receives the soulshot P.Atk bonus.
pub(super) fn apply_blow_soulshot_transition(
    state: &mut WorldState,
    conn_id: u64,
    is_backstab: bool,
) -> bool {
    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return false;
    };
    let mut ss_state = session.soulshot_state;
    let boosted = l2_hot_combat_core::shots::apply_blow_soulshot_transition(
        &mut ss_state,
        session.soulshot_loaded,
        is_backstab,
    );
    session.soulshot_state = ss_state;
    session.soulshot_loaded = ss_state != 0;
    boosted
}

/// Returns the raw C4 soulshot sub-state (`0` = empty, `1` = charged, `2` = retained post-blow).
pub(super) fn soulshot_state(state: &WorldState, conn_id: u64) -> u8 {
    state
        .sessions
        .get(&conn_id)
        .map(|session| session.soulshot_state)
        .unwrap_or(0)
}

/// `Backpack.shotChargeInfo`: item-skill id for the shot item, else the 2039/2047 fallback.
pub(super) fn shot_item_skill_id(item_id: i32, kind: ShotKind) -> i32 {
    item_skills::resolve(item_id)
        .map(|skill| skill.skill_id)
        .unwrap_or_else(|| kind.fallback_skill_id())
}

/// Broadcasts the 0x48 `SkillStarted` charge animation for a shot item skill.
pub(super) fn broadcast_shot_charge(
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    skill_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(snap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    let pkt = encode_skill_started(
        player_id as i32,
        player_id as i32,
        skill_id,
        1,
        0,
        0,
        f64_to_i32(f64::from(snap.x)),
        f64_to_i32(f64::from(snap.y)),
        f64_to_i32(f64::from(snap.z)),
    );
    broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
}

/// First auto-enabled compatible shot item of `kind` for the actor.
///
/// JavaScript `fetchAutoShot` walks its insertion-ordered `Set`; the Rust session
/// set is unordered, so the lowest compatible item id is chosen (with one enabled
/// shot per kind the result is identical).
fn auto_shot_item(
    world_data: &LoadedWorldData,
    state: &WorldState,
    conn_id: u64,
    kind: ShotKind,
) -> Option<i32> {
    let session = state.sessions.get(&conn_id)?;
    let actor = session.actor.as_ref()?;
    let rank = actor_weapon_rank(world_data, actor);
    session
        .auto_soulshots
        .iter()
        .copied()
        .filter(|item_id| rules::is_compatible(kind, *item_id, rank.as_str()))
        .min()
}

/// `fetchAutoSpiritshot`: ordinary spiritshot takes priority over blessed.
fn auto_spiritshot_item(
    world_data: &LoadedWorldData,
    state: &WorldState,
    conn_id: u64,
) -> Option<(ShotKind, i32)> {
    for kind in [ShotKind::Spiritshot, ShotKind::BlessedSpiritshot] {
        if let Some(item_id) = auto_shot_item(world_data, state, conn_id, kind) {
            return Some((kind, item_id));
        }
    }
    None
}

/// Attempts one charge of `item_id` for the in-world player on `conn_id`.
///
/// Mirrors `Backpack.consumeSoulshot`/`consumeSpiritshot`: the weapon's per-action
/// cost is consumed transactionally, then the loaded flag is set, the client gets
/// `ItemsList` + load `StatusUpdate`, and the caller broadcasts the 0x48 charge.
pub(super) fn try_load_shot(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    item_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<ShotLoadOutcome> {
    let kind = ShotKind::from_item_id(item_id)?;
    let skill_id = shot_item_skill_id(item_id, kind);
    let Some((char_id, rank, base_cost, miser)) = state.sessions.get(&conn_id).and_then(|session| {
        if session.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = session.actor.as_ref()?;
        let rank = actor_weapon_rank(world_data, actor);
        let cost = weapon_per_action(world_data, actor, kind);
        let miser = kind
            .is_soulshot()
            .then(|| equipped_weapon_self_id(actor))
            .flatten()
            .and_then(|wid| state.sim.weapon_sa_procs.miser.get(&wid))
            .map(|m| (m.count, m.chance));
        Some((actor.char_id, rank, cost, miser))
    }) else {
        return None;
    };
    let cost = match miser {
        Some((miser_count, chance)) if base_cost > 0 => {
            let roll = state.npc_world.rng.next_f64();
            let rolled = l2_hot_combat_core::shots::roll_miser_shots(
                i64::from(base_cost),
                i64::from(miser_count),
                chance,
                roll,
            );
            u32::try_from(rolled.max(0)).unwrap_or(base_cost)
        }
        _ => base_cost,
    };
    if !rules::is_compatible(kind, item_id, rank.as_str()) {
        return Some(ShotLoadOutcome {
            kind,
            charged: false,
            consumed: 0,
            skill_id,
        });
    }
    let mut loaded = loaded_shots(state, conn_id);
    let item_u32 = u32::try_from(item_id).ok();
    let mut charged = false;
    let mut consumed = 0i64;
    {
        let Ok(mut st) = store.lock() else {
            return None;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return None;
        };
        let Some(row) = item_u32.and_then(|self_id| {
            ch.items
                .iter()
                .find(|it| it.self_id == self_id && it.amount > 0)
        }) else {
            return Some(ShotLoadOutcome {
                kind,
                charged: false,
                consumed: 0,
                skill_id,
            });
        };
        let row_id = row.id;
        let owned = row.amount;
        let charge = rules::try_charge_shot(kind, owned, cost, &mut loaded);
        if charge.charged {
            let stackable = item_u32
                .and_then(|self_id| world_data.item_wire.get(&self_id))
                .map(|wire| wire.stackable)
                .unwrap_or(true);
            if st
                .consume_item(char_id, row_id, charge.consumed, stackable)
                .is_err()
            {
                return None;
            }
            charged = true;
            consumed = charge.consumed;
        }
    }
    if charged {
        set_loaded_shots(state, conn_id, loaded);
        let _ = super::items::refresh_actor_equipment_and_stats(
            world_data, store, state, conn_id, false, false, true, outbound,
        );
        super::client_requests::send_self_load_status_update(state, conn_id, outbound);
    }
    Some(ShotLoadOutcome {
        kind,
        charged,
        consumed,
        skill_id,
    })
}

/// `AutoSoulShot.chargeFirstShot`: immediately charge the toggled shot when the
/// matching loaded flag is clear and the weapon-grade shot is compatible.
pub(super) fn charge_first_shot(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    item_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(actor_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|session| session.actor.as_ref().map(|actor| actor.char_id as u32))
    else {
        return false;
    };
    let Some(outcome) = try_load_shot(world_data, store, state, conn_id, item_id, outbound) else {
        return false;
    };
    if outcome.charged {
        broadcast_shot_charge(state, conn_id, actor_id, outcome.skill_id, outbound);
        true
    } else {
        false
    }
}

/// `Attack.chargeShotForSkill` for a cast: physical skills with positive `ssBoost`
/// reload the auto soulshot, magic casts reload the auto spiritshot/blessed shot.
pub(super) fn charge_shot_for_skill(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    magic_skill: bool,
    ss_boost: f64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(kind) = rules::action_shot_kind(magic_skill, ss_boost) else {
        return false;
    };
    let Some(item_id) = (if kind.is_soulshot() {
        auto_shot_item(world_data, state, conn_id, ShotKind::Soulshot)
    } else {
        auto_spiritshot_item(world_data, state, conn_id).map(|(_, item_id)| item_id)
    }) else {
        return false;
    };
    if loaded_shots(state, conn_id).is_loaded(kind) {
        return false;
    }
    let Some(outcome) = try_load_shot(world_data, store, state, conn_id, item_id, outbound) else {
        return false;
    };
    if outcome.charged {
        broadcast_shot_charge(state, conn_id, player_id, outcome.skill_id, outbound);
        true
    } else {
        false
    }
}

/// Auto soulshot reload for a normal melee swing (`Attack.meleeHit`).
pub(super) fn charge_soulshot_for_swing(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if loaded_shots(state, conn_id).soulshot {
        return false;
    }
    let Some(item_id) = auto_shot_item(world_data, state, conn_id, ShotKind::Soulshot) else {
        return false;
    };
    let Some(outcome) = try_load_shot(world_data, store, state, conn_id, item_id, outbound) else {
        return false;
    };
    if outcome.charged {
        broadcast_shot_charge(state, conn_id, player_id, outcome.skill_id, outbound);
        true
    } else {
        false
    }
}

/// `Attack.clearLoadedShot`: clears spiritshot+blessed for a magic cast, soulshot for
/// a physical cast/attack; a resisted or missed branch still clears at landing.
pub(super) fn clear_loaded_shot_for_cast(state: &mut WorldState, conn_id: u64, magic_skill: bool) {
    let mut loaded = loaded_shots(state, conn_id);
    loaded.clear_for_cast(magic_skill);
    set_loaded_shots(state, conn_id, loaded);
}

/// Swing completion discharge: clears the soulshot whenever the swing was started
/// with one, even if it missed.
pub(super) fn finish_melee_soulshot(
    state: &mut WorldState,
    conn_id: u64,
    swung_with_soulshot: bool,
) {
    let mut loaded = loaded_shots(state, conn_id);
    rules::finish_melee_swing(&mut loaded, swung_with_soulshot);
    set_loaded_shots(state, conn_id, loaded);
}

/// Broadcasts the 0x48 `SkillStarted` charge animation originating from a pet/servitor.
pub(super) fn broadcast_beast_shot_charge(
    state: &mut WorldState,
    summon_id: u32,
    owner_char_id: u32,
    skill_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(snap) = state.hot_world.get_entity(summon_id) else {
        return;
    };
    let pkt = encode_skill_started(
        summon_id as i32,
        summon_id as i32,
        skill_id,
        1,
        0,
        0,
        f64_to_i32(f64::from(snap.x)),
        f64_to_i32(f64::from(snap.y)),
        f64_to_i32(f64::from(snap.z)),
    );
    broadcast_to_npc_viewers(state, summon_id, Some(owner_char_id), &pkt, outbound);
}

/// Attempts one beast shot charge (`6645`/`6646`/`6647`) for the owner's active
/// living pet or servitor, consuming 1 shot from the owner's inventory and
/// broadcasting `SkillStarted (0x48)` originating from the summon.
pub(super) fn try_load_beast_shot(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    item_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<ShotLoadOutcome> {
    let kind = ShotKind::from_beast_item_id(item_id)?;
    let skill_id = l2_items_core::item_skills::resolve(item_id)
        .map(|s| s.skill_id)
        .unwrap_or_else(|| kind.beast_skill_id());
    let Some(char_id) = state.sessions.get(&conn_id).and_then(|session| {
        if session.phase != ConnPhase::InWorld
            || session.active_trade.is_some()
            || session.active_warehouse.is_some()
        {
            return None;
        }
        let actor = session.actor.as_ref()?;
        if actor.private_store_type != 0 {
            return None;
        }
        Some(actor.char_id)
    }) else {
        return None;
    };
    let owner_alive = state
        .hot_world
        .get_entity(char_id as u32)
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
    if !owner_alive {
        return None;
    }
    let summon_id = state.npc_world.active_summon_for_owner(char_id)?;
    let (ss_loaded, sps_loaded, bsps_loaded) = state
        .npc_world
        .summons
        .get(&summon_id)
        .map(|s| (s.soulshot_loaded, s.spiritshot_loaded, s.blessed_spiritshot_loaded))?;
    let already_loaded = match kind {
        ShotKind::Soulshot => ss_loaded,
        ShotKind::Spiritshot | ShotKind::BlessedSpiritshot => sps_loaded || bsps_loaded,
    };
    if already_loaded {
        return Some(ShotLoadOutcome {
            kind,
            charged: false,
            consumed: 0,
            skill_id,
        });
    }
    let item_u32 = u32::try_from(item_id).ok()?;
    let consumed_ok = {
        let Ok(mut st) = store.lock() else {
            return None;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return None;
        };
        let Some(row) = ch.items.iter().find(|it| it.self_id == item_u32 && it.amount > 0) else {
            return Some(ShotLoadOutcome {
                kind,
                charged: false,
                consumed: 0,
                skill_id,
            });
        };
        let stackable = world_data
            .item_wire
            .get(&item_u32)
            .map(|wire| wire.stackable)
            .unwrap_or(true);
        st.consume_item(char_id, row.id, 1, stackable).is_ok()
    };
    if !consumed_ok {
        return None;
    }
    if let Some(s) = state.npc_world.summons.get_mut(&summon_id) {
        match kind {
            ShotKind::Soulshot => s.soulshot_loaded = true,
            ShotKind::Spiritshot => {
                s.spiritshot_loaded = true;
                s.blessed_spiritshot_loaded = false;
            }
            ShotKind::BlessedSpiritshot => {
                s.spiritshot_loaded = true;
                s.blessed_spiritshot_loaded = true;
            }
        }
    }
    let _ = super::items::refresh_actor_equipment_and_stats(
        world_data, store, state, conn_id, false, false, true, outbound,
    );
    super::client_requests::send_self_load_status_update(state, conn_id, outbound);
    broadcast_beast_shot_charge(state, summon_id, char_id as u32, skill_id, outbound);
    Some(ShotLoadOutcome {
        kind,
        charged: true,
        consumed: 1,
        skill_id,
    })
}

/// Immediately charges an auto-enabled beast shot (`6645`/`6646`/`6647`) onto the owner's pet/summon.
pub(super) fn charge_first_beast_shot(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    item_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    try_load_beast_shot(world_data, store, state, conn_id, item_id, outbound)
        .is_some_and(|outcome| outcome.charged)
}

/// Reloads auto-enabled Beast Soulshot (`6645`) before a pet/summon melee swing.
pub(super) fn charge_beast_shot_for_attack(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    owner_char_id: i64,
    summon_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if state
        .npc_world
        .summons
        .get(&summon_id)
        .is_some_and(|s| s.soulshot_loaded)
    {
        return true;
    }
    let Some(&owner_conn) = state.char_to_conn.get(&owner_char_id) else {
        return false;
    };
    let auto_enabled = state
        .sessions
        .get(&owner_conn)
        .is_some_and(|s| s.auto_soulshots.contains(&rules::BEAST_SOULSHOT_ID));
    if !auto_enabled {
        return false;
    }
    try_load_beast_shot(
        world_data,
        store,
        state,
        owner_conn,
        rules::BEAST_SOULSHOT_ID,
        outbound,
    )
    .is_some_and(|outcome| outcome.charged)
}

/// Reloads auto-enabled beast shot for a pet/summon skill (`6646` -> `6647` priority for magic,
/// `6645` for physical) and returns `(soulshot, spiritshot, blessed_spiritshot)` currently loaded.
pub(super) fn charge_beast_shot_for_skill(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    owner_char_id: i64,
    summon_id: u32,
    magic_skill: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> (bool, bool, bool) {
    let Some(&owner_conn) = state.char_to_conn.get(&owner_char_id) else {
        return (false, false, false);
    };
    if magic_skill {
        let already = state
            .npc_world
            .summons
            .get(&summon_id)
            .is_some_and(|s| s.spiritshot_loaded || s.blessed_spiritshot_loaded);
        if !already {
            let (want_sps, want_bsps) = state
                .sessions
                .get(&owner_conn)
                .map(|s| {
                    (
                        s.auto_soulshots.contains(&rules::BEAST_SPIRITSHOT_ID),
                        s.auto_soulshots.contains(&rules::BLESSED_BEAST_SPIRITSHOT_ID),
                    )
                })
                .unwrap_or((false, false));
            let sps_charged = want_sps
                && try_load_beast_shot(
                    world_data,
                    store,
                    state,
                    owner_conn,
                    rules::BEAST_SPIRITSHOT_ID,
                    outbound,
                )
                .is_some_and(|outcome| outcome.charged);
            if !sps_charged && want_bsps {
                let _ = try_load_beast_shot(
                    world_data,
                    store,
                    state,
                    owner_conn,
                    rules::BLESSED_BEAST_SPIRITSHOT_ID,
                    outbound,
                );
            }
        }
    } else {
        let _ = charge_beast_shot_for_attack(world_data, store, state, owner_char_id, summon_id, outbound);
    }
    state
        .npc_world
        .summons
        .get(&summon_id)
        .map(|s| (s.soulshot_loaded, s.spiritshot_loaded, s.blessed_spiritshot_loaded))
        .unwrap_or((false, false, false))
}
