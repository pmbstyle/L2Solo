#![forbid(unsafe_code)]

//! Player death and resurrection consequences.
//!
//! Mirrors the pre-cutover JS chain `Die` -> `PkDeathDrop` -> `DeathExperience`:
//! PK item drops, the C4 bracket EXP penalty (`death_exp_loss_bps`), the karma
//! wash on lost EXP, `character_death_experience` persistence, and the
//! resurrection/restart entitlement handoff. `RestartPoint` and resurrection
//! skills resolve the pending entitlement via the `clear_*` / `restore_*`
//! helpers in this module.

use l2_c4_rules_core::{
    plan_npc_death_drop, NpcDeathDropCandidate, NpcDeathDropInput,
};
use l2_cold_world_core::death::{
    c4_death_penalty, derive_death_penalty_context, DeathContextInputs, DeathSourceKind,
};
use l2_cold_world_core::karma::death_karma_wash;
use l2_cold_world_core::pk_drop::{
    c4_pk_drop_configured_chance, pk_death_drop_allowed, roll_pk_drop_plan_for_karma,
    PkDeathDropContext, PkDropCandidate, PkDropItemInfo,
};
use l2_progression_verified::level_for_experience;

use crate::persistence::{CharacterRecord, DeathExperienceApplySpec};

use super::*;

/// C4 `Lucky` passive skill id (protects levels 1-4 from the death EXP penalty).
pub(super) const LUCKY_SKILL_ID: i32 = 194;

/// `ConsoleText` / `SystemMessage` 361: overhit EXP bonus notice.
pub(super) const SYSTEM_MESSAGE_OVERHIT: i32 = 361;

/// Resolves a lethal damage source to the `Die.js` source kind and the acting
/// player's character id (the summon/pet owner when the source is a summon;
/// 0 when there is no resolvable acting character).
pub(super) fn resolve_death_source(
    state: &WorldState,
    player_id: u32,
    attacker_id: u32,
) -> (DeathSourceKind, i64) {
    if attacker_id == 0 {
        return (DeathSourceKind::None, 0);
    }
    if attacker_id == player_id {
        return (DeathSourceKind::SelfSource, 0);
    }
    let attacker_char = i64::from(attacker_id);
    if is_online_playable(state, attacker_char) {
        return (DeathSourceKind::Playable, attacker_char);
    }
    if is_bot_char(state, attacker_char) {
        return (DeathSourceKind::Playable, attacker_char);
    }
    if let Some(summon) = state.npc_world.summons.get(&attacker_id) {
        let owner = summon.owner_char_id;
        if owner == i64::from(player_id) {
            return (DeathSourceKind::SelfSource, 0);
        }
        if is_online_playable(state, owner) || is_bot_char(state, owner) {
            return (DeathSourceKind::OwnedSummon, owner);
        }
        // JS falls back to the summon entity (which has fetchKind), so an
        // unresolved owner is non-playable and not a siege guard.
        return (DeathSourceKind::Npc, 0);
    }
    if state.npc_world.npcs.contains_key(&attacker_id) {
        if state.npc_world.siege_runtime.guard_by_object_id.contains_key(&attacker_id) {
            return (DeathSourceKind::SiegeGuard, 0);
        }
        return (DeathSourceKind::Npc, 0);
    }
    // An unresolvable attacker id carries no killer information (for example a
    // synthetic/environmental lethal hit); behave like a no-killer death.
    (DeathSourceKind::None, 0)
}

fn is_online_playable(state: &WorldState, char_id: i64) -> bool {
    state.char_to_conn.get(&char_id).is_some_and(|conn| {
        state.sessions.get(conn).is_some_and(|session| {
            session.phase == ConnPhase::InWorld && session.actor.is_some()
        })
    })
}

fn is_bot_char(state: &WorldState, char_id: i64) -> bool {
    super::bots::contains_bot_id(&state.sim.living, char_id) && !state.char_to_conn.contains_key(&char_id)
}

fn acting_clan_id(state: &WorldState, char_id: i64) -> i64 {
    if let Some(&conn) = state.char_to_conn.get(&char_id) {
        if let Some(clan_id) = state
            .sessions
            .get(&conn)
            .and_then(|session| session.actor.as_ref())
            .map(|actor| actor.clan_id)
        {
            return clan_id;
        }
    }
    super::bots::bot_clan_id(&state.sim.living, char_id).unwrap_or(0)
}

/// Returns `true` when a lethal hit from `attacker_id` against `player_id`
/// originates from a credited playable source (another player, bot, or their summon).
pub(super) fn is_playable_death_source(
    state: &WorldState,
    player_id: u32,
    attacker_id: u32,
) -> bool {
    matches!(
        resolve_death_source(state, player_id, attacker_id).0,
        DeathSourceKind::Playable | DeathSourceKind::OwnedSummon
    )
}

/// `(outgoing, incoming)` clan-war declarations between two clans: checks both
/// the autonomous bot model (`SimClan.at_war_with`) and persisted player clan
/// wars (`WorldSim.player_clan_wars`).
/// Returns `(clan_war, active_siege_battlefield)` for a persistent pet death.
/// Chronicle 4 grants the 1/4 pet death EXP-loss reduction ONLY in an active
/// clan war or active siege battlefield, never on ordinary PvP flag kills.
pub(super) fn pet_death_war_and_siege(
    state: &WorldState,
    pet_npc_id: u32,
    owner_char_id: i64,
    attacker_id: u32,
    x: f64,
    y: f64,
    z: f64,
) -> (bool, bool) {
    let owner_clan_id = acting_clan_id(state, owner_char_id);
    if owner_clan_id <= 0 {
        return (false, false);
    }
    let active_siege =
        super::siege::active_siege_participant(state, owner_clan_id, x, y, z).is_some();
    let (source, killer_char_id) = resolve_death_source(state, pet_npc_id, attacker_id);
    let clan_war = if source.killer_playable()
        && killer_char_id > 0
        && killer_char_id != owner_char_id
    {
        let killer_clan_id = acting_clan_id(state, killer_char_id);
        if killer_clan_id > 0 && killer_clan_id != owner_clan_id {
            let (out_war, in_war) = clan_war_between(state, killer_clan_id, owner_clan_id);
            out_war || in_war
        } else {
            false
        }
    } else {
        false
    };
    (clan_war, active_siege)
}

/// Pure C4 pet death drop planner (`max 5` items, chaotic if owner `karma >= 1` and
/// `pk - pk_drop_offset >= 6`, white `1.0%` non-equipped non-weapon off battlefield).
/// Returns the selected `PetInventoryItemRecord.id` values.
pub(super) fn compute_pet_death_drops(
    world_data: &LoadedWorldData,
    inventory: &[crate::persistence::PetInventoryItemRecord],
    owner_karma: i32,
    owner_pk: i32,
    owner_pk_drop_offset: i32,
    on_battlefield: bool,
    rng: &mut l2_hot_combat_core::CombatRng,
) -> Vec<i64> {
    if inventory.is_empty() {
        return Vec::new();
    }
    let chaotic = owner_karma >= 1 && (owner_pk - owner_pk_drop_offset) >= 6;
    if !chaotic && on_battlefield {
        return Vec::new();
    }
    let max_drops = inventory.len().min(5);
    let raw_rate = (i64::from(owner_karma.max(0)) * 30 / 2480 - 5).clamp(1, 30) as f64;
    let mut bag_rate = raw_rate;
    let mut equip_weapon_rate = ((raw_rate as i64) / 3).max(1) as f64;
    if on_battlefield {
        bag_rate *= 0.25;
        equip_weapon_rate *= 0.25;
    }
    let mut dropped = Vec::new();
    for item in inventory.iter().take(200) {
        if dropped.len() >= max_drops || item.amount <= 0 {
            break;
        }
        // Adena, quest items, pet control items, hero weapons/circlet, castle
        // regalia, and drop-restricted items are excluded (matching deposit rules).
        if item.self_id == 57
            || super::summon::is_pet_deposit_restricted(world_data, item.self_id)
        {
            continue;
        }
        let meta = world_data.static_world.get_item_meta(item.self_id);
        let is_weapon = meta.is_some_and(|m| m.kind.contains("Weapon"));
        if meta.is_some_and(|m| m.kind.contains("Quest")) {
            continue;
        }
        let rate = if chaotic {
            if item.equipped && is_weapon {
                equip_weapon_rate
            } else {
                bag_rate
            }
        } else if item.equipped || is_weapon {
            0.0
        } else {
            1.0
        };
        if rate > 0.0 && rng.next_f64() * 100.0 < rate {
            dropped.push(item.id);
        }
    }
    dropped
}

/// Executes pet death item drops onto the ground at `(x, y, z)`, removing dropped
/// entries from `summon.pet_inventory` and persisting the updated pet state.
#[allow(clippy::too_many_arguments)]
pub(super) fn drop_pet_items_on_death(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    pet_npc_id: u32,
    owner_char_id: i64,
    on_battlefield: bool,
    x: f64,
    y: f64,
    z: f64,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<usize, String> {
    let (live_karma, owner_conn) = state
        .char_to_conn
        .get(&owner_char_id)
        .copied()
        .and_then(|conn| {
            let actor = state.sessions.get(&conn)?.actor.as_ref()?;
            Some((Some(actor.karma), Some(conn)))
        })
        .unwrap_or((None, None));
    let (db_karma, owner_pk) = store
        .lock()
        .map_err(|err| format!("world store lock failed: {err}"))?
        .character_by_id(owner_char_id)
        .map(|c| (c.karma, c.pk))
        .unwrap_or((0, 0));
    let owner_karma = live_karma.unwrap_or(db_karma);
    let Some(inv_snapshot) = state
        .npc_world
        .summons
        .get(&pet_npc_id)
        .filter(|s| s.is_pet)
        .map(|s| s.pet_inventory.clone())
    else {
        return Ok(0);
    };
    let dropped_ids = compute_pet_death_drops(
        world_data,
        &inv_snapshot,
        owner_karma,
        owner_pk,
        0,
        on_battlefield,
        &mut state.npc_world.rng,
    );
    if dropped_ids.is_empty() {
        return Ok(0);
    }
    let dropped_items: Vec<crate::persistence::PetInventoryItemRecord> = {
        let Some(s) = state.npc_world.summons.get_mut(&pet_npc_id) else {
            return Ok(0);
        };
        let mut taken = Vec::with_capacity(dropped_ids.len());
        s.pet_inventory.retain(|it| {
            if dropped_ids.contains(&it.id) {
                taken.push(it.clone());
                false
            } else {
                true
            }
        });
        taken
    };
    if dropped_items.is_empty() {
        return Ok(0);
    }
    if let Err(err) = super::summon::persist_pet_state_checked(store, state, pet_npc_id) {
        if let Some(s) = state.npc_world.summons.get_mut(&pet_npc_id) {
            s.pet_inventory = inv_snapshot;
        }
        return Err(err);
    }
    let aoi_radius = super::combat::WORLD_CLIENT_VIEW_RADIUS;
    let gx = super::f64_to_i32(x);
    let gy = super::f64_to_i32(y);
    let gz = super::f64_to_i32(z);
    for item in &dropped_items {
        let wire = world_data.item_wire.get(&item.self_id);
        let meta = world_data.static_world.get_item_meta(item.self_id);
        let template = world_data.static_world.get_item(item.self_id);
        let name = wire
            .map(|w| w.name.clone())
            .filter(|n| !n.is_empty())
            .or_else(|| meta.map(|m| m.name.clone()))
            .unwrap_or_else(|| item.name.clone());
        let stackable = wire
            .map(|w| w.stackable)
            .or_else(|| template.map(|t| t.is_stackable_strict()))
            .unwrap_or(item.amount > 1);
        let mass = wire
            .map(|w| w.mass)
            .or_else(|| template.map(|t| t.mass))
            .unwrap_or(0.0);
        let enchant = if stackable { 0 } else { item.enchant };
        super::ground_items::spawn_ground_item_and_notify_with_pet(
            state,
            owner_conn,
            aoi_radius,
            item.self_id,
            name,
            item.amount,
            enchant,
            stackable,
            mass,
            gx,
            gy,
            gz,
            None,
            outbound,
        );
    }
    Ok(dropped_items.len())
}

pub(super) fn clan_war_between(
    state: &WorldState,
    killer_clan_id: i64,
    victim_clan_id: i64,
) -> (bool, bool) {
    super::bots::bot_clan_war_directions(state, killer_clan_id, victim_clan_id)
}

pub(super) fn penalty_json(
    ctx: l2_cold_world_core::death::DeathPenaltyContext, level: i32,
) -> serde_json::Value {
    serde_json::json!({
        "killerPlayable": ctx.killer_playable,
        "killerSiegeNpc": ctx.killer_siege_npc,
        "arena": ctx.arena,
        "event": ctx.event,
        "duel": ctx.duel,
        "pvpZone": ctx.pvp_zone,
        "siegeZone": ctx.siege_zone,
        "siegeParticipant": ctx.siege_participant,
        "clanWar": ctx.clan_war,
        "festival": ctx.festival,
        "explicitNoPenalty": ctx.explicit_no_penalty,
        "explicitReason": ctx.explicit_reason,
        "lucky": ctx.lucky || (ctx.lucky_skill && level <= 4),
    })
}

/// Builds the `Die.js` death-context derivation inputs from live runtime state.
/// Resolve the killer through its owner or its live siege spawn slot.
/// Combat and death use the same battlefield and membership checks.
fn derive_death_context_inputs(
    world_data: &LoadedWorldData,
    state: &WorldState,
    conn_id: u64,
    player_id: u32,
    attacker_id: u32,
    ch: &CharacterRecord,
    known_lucky: bool,
) -> DeathContextInputs {
    let victim_clan_id = state
        .sessions
        .get(&conn_id)
        .and_then(|session| session.actor.as_ref())
        .map(|actor| actor.clan_id)
        .unwrap_or(ch.clan_id);
    let (x, y, z) = state
        .hot_world
        .get_entity(player_id)
        .map(|snap| (f64::from(snap.x), f64::from(snap.y), f64::from(snap.z)))
        .unwrap_or((f64::from(ch.loc_x), f64::from(ch.loc_y), f64::from(ch.loc_z)));
    combat_death_inputs(world_data, state, player_id, attacker_id, victim_clan_id, (x,y,z), known_lucky)
}

/// Both session actors and autonomous characters participate in the same war,
/// arena and siege rules. A bot has no connection from which to read its clan.
pub(super) fn combat_death_inputs(
    world_data: &LoadedWorldData,
    state: &WorldState,
    player_id: u32,
    attacker_id: u32,
    victim_clan_id: i64,
    (x, y, z): (f64, f64, f64),
    known_lucky: bool,
) -> DeathContextInputs {
    let (source, killer_char_id) = resolve_death_source(state, player_id, attacker_id);
    let killer_clan_id = if source.killer_playable() {
        acting_clan_id(state, killer_char_id)
    } else {
        0
    };
    let (clan_war_outgoing, clan_war_incoming) = clan_war_between(state, killer_clan_id, victim_clan_id);
    // `Siege.Runtime.restartOptions(actor)` is non-null only for an active siege
    // participant: inside an active castle battlefield, holding a side, and not
    // an attacker that already owns another castle.
    let active_siege_participant =
        super::siege::active_siege_participant(state, victim_clan_id, x, y, z).is_some();
    DeathContextInputs {
        source,
        victim_clan_id,
        killer_clan_id,
        clan_war_outgoing,
        clan_war_incoming,
        active_siege_participant,
        arena: l2_world_data::zones::is_in_giran_arena(x, y, z)
            || l2_world_data::zones::is_in_other_arena(x, y, z),
        explicit_duel: super::arena::check_arena_interaction(state, attacker_id, player_id).1
            || super::arena::is_arena_death(state, player_id)
            || super::olympiad::check_olympiad_interaction(state, attacker_id, player_id)
                .is_some_and(|(_, suppress)| suppress)
            || super::olympiad::is_in_active_olympiad_match(state, i64::from(player_id)),
        event: false,
        festival: world_data
            .special_zones
            .ssq_zone_at(x, y, z)
            .is_some_and(|sz| sz.exp_penalty_pct == 25),
        pvp_zone: false,
        explicit_clan_war: false,
        explicit_siege_zone: false,
        explicit_siege_participant: false,
        explicit_killer_siege_npc: false,
        explicit_no_penalty: false,
        explicit_reason: None,
        lucky: false,
        lucky_skill: known_lucky,
        ..Default::default()
    }
}

/// Runs the player-facing consequences of a lethal hit on a player:
/// 1. context derivation (`Die.js`) from live state: playable/owner-resolved
///    killer, active siege participant, outgoing clan war, Lucky skill;
/// 2. PK death drop (`PkDeathDrop.drop`) when the character has karma and >= 6 PKs,
///    skipping active siege/arena-duel deaths and C4 guards;
/// 3. C4 death EXP penalty with `character_death_experience` persistence;
/// 4. karma wash on the lost EXP (same 1-per-260 rule as EXP gains, suppressed in
///    a PvP zone by the derived context), with
///    `CharInfo`/`RelationChanged` refresh for nearby players.
///
/// Called before the `Die` packet (matching JS `Die.js`: drops, then penalty,
/// then effects/Die). Returns the `death_experience` outcome for tests/observers;
/// errors degrade to "death still happens" so a failed write can never leave a
/// living body at 0 HP.
#[allow(clippy::too_many_arguments)]
pub(super) fn on_player_died(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    attacker_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<l2_cold_world_core::death::DeathPenaltyOutcome> {
    let mut ch_before = super::progression::load_actor_record_for_refresh(
        store,
        state,
        conn_id,
        i64::from(player_id),
    )?;
    let char_id = ch_before.id;
    let epoch_ms = state.epoch_now_ms();
    #[cfg(feature = "bots")]
    super::bots::companions::died(state, char_id);
    super::alliance::died(world_data, store, state, char_id, outbound);
    super::fishing::on_player_died(state, conn_id, outbound);
    if let Some((kx, ky, kz)) = super::vehicles::on_player_died(store, state, conn_id, outbound) {
        ch_before.loc_x = kx;
        ch_before.loc_y = ky;
        ch_before.loc_z = kz;
    }
    super::siege::on_player_died(state, conn_id, outbound);
    super::rift::on_player_died(state, char_id);
    super::sepulchers::on_player_died(state, char_id);
    super::summon::force_dismount_if_mounted(state, conn_id, outbound);

    // 1. Derive the C4/JS death-penalty context from live state (`arena` uses
    // Giran Arena bounds). Duel, event, festival, PvP-zone, killer-siege-NPC
    // and explicit no-penalty flags have no native model/caller yet and stay
    // false/None (issue 295).
    let known_lucky = state
        .sessions
        .get(&conn_id)
        .is_some_and(|s| s.known_skills.contains_key(&LUCKY_SKILL_ID));
    let inputs = derive_death_context_inputs(
        world_data, state, conn_id, player_id, attacker_id, &ch_before, known_lucky,
    );
    let derived = derive_death_penalty_context(inputs);
    let ctx = derived.context;
    let clan_war_incoming = inputs.clan_war_incoming;
    let pk_drop_guards = PkDeathDropContext {
        // Die.js: `!siege && !duelForActor(actor)` (plus ephemeral arena sessions).
        siege_or_arena: derived.pk_drop_suppressed,
        // C4 onDieDropItem: a PvP-zone death with a playable killer skips the drop.
        pvp_zone_with_playable_killer: ctx.pvp_zone && ctx.killer_playable,
        // C4 onDieDropItem: either-direction clan war (killer clan at war with
        // victim OR victim clan at war with killer) with a playable killer
        // returns early when the victim has no karma (the karma branch requires
        // karma > 0).
        clan_war_either_direction: ctx.killer_playable
            && inputs.victim_clan_id > 0
            && inputs.killer_clan_id > 0
            && (inputs.clan_war_outgoing || clan_war_incoming),
    };

    let (death_x, death_y, death_z) = state
        .hot_world
        .get_entity(player_id)
        .map(|snap| (f64::from(snap.x), f64::from(snap.y), f64::from(snap.z)))
        .unwrap_or((
            f64::from(ch_before.loc_x),
            f64::from(ch_before.loc_y),
            f64::from(ch_before.loc_z),
        ));
    let ssq_no_item_drop = world_data
        .special_zones
        .ssq_zone_at(death_x, death_y, death_z)
        .is_some_and(|sz| !sz.item_drop);

    // 2. PK death drop (JS Die -> PkDeathDrop.drop before the EXP penalty).
    // C4 `ssq_zone` entries with `item_drop=off` suppress both PK and NPC drops.
    if !ssq_no_item_drop {
        apply_pk_death_drop(
            world_data,
            store,
            state,
            conn_id,
            &ch_before,
            pk_drop_guards,
            outbound,
        );
    }

    // 2b. Non-karma NPC-kill item drop (`death.npc_kill_item_drop`, default 1% / max 5 / Lv>4).
    if ch_before.karma <= 0
        && !derived.pk_drop_suppressed
        && !ssq_no_item_drop
        && attacker_id != 0
        && attacker_id != player_id
        && !ctx.killer_playable
    {
        apply_npc_death_drop(
            world_data,
            store,
            state,
            conn_id,
            attacker_id,
            &ch_before,
            &ctx,
            pk_drop_guards,
            outbound,
        );
    }

    // 3. Death EXP penalty (C4 brackets, quartered in clan war/festival).
    // Record the raw unreduced EXP loss and active castle EXP_RESTORE percentage
    // in `death_context` so restart applies `max(castle, clan_hall)` once without
    // double-stacking with Clan Hall EXP_RESTORE or Resurrection spells.
    let max_level = state.sim.config.general.max_level;
    let effective_cap = state.sim.config.effective_max_level().max(1);
    let thresholds = &world_data.static_world.experience().levels;
    let outcome = c4_death_penalty(ch_before.exp, ch_before.level, max_level, thresholds, ctx);
    let castle_exp_restore_pct = if outcome.eligible && inputs.victim_clan_id > 0 {
        match store.lock() {
            Ok(st) => super::clan_hall::castle_exp_restore_pct_at(
                state,
                &st,
                inputs.victim_clan_id,
                f64_to_i32(death_x),
                f64_to_i32(death_y),
                f64_to_i32(death_z),
                epoch_ms,
            ),
            Err(_) => {
                eprintln!(
                    "l2-server: store lock poisoned while reading castle EXP_RESTORE for char {char_id}"
                );
                0
            }
        }
    } else {
        0
    };

    if !outcome.eligible {
        // JS clears any stale pending entitlement when the death is not penalized.
        if let Ok(mut st) = store.lock() {
            let _ = st.clear_character_death_experience(char_id, outcome.reason, epoch_ms);
        }
        return Some(outcome);
    }

    let resolved_level = level_for_experience(
        outcome.exp_after.max(0) as u64,
        ch_before.level.max(1) as u32,
        effective_cap,
        thresholds,
    ) as i32;
    // Never downgrade an over-cap character below its existing level (native
    // over-cap policy shared with kill/quest awards).
    let new_level = if ch_before.level > effective_cap as i32 {
        ch_before.level
    } else {
        resolved_level
    };
    let washed = death_karma_wash(
        ch_before.karma,
        outcome.exp_lost,
        new_level,
        ctx.pvp_zone,
    );
    let karma_after = if washed > 0 {
        Some(ch_before.karma.saturating_sub(washed).max(0))
    } else {
        None
    };
    let mut death_context = penalty_json(ctx, outcome.level);
    death_context["castleExpRestorePct"] = serde_json::json!(castle_exp_restore_pct);
    let death_context = death_context.to_string();
    let spec = DeathExperienceApplySpec {
        character_id: char_id,
        level: new_level,
        exp_before_death: outcome.exp_before,
        exp_lost: outcome.exp_lost,
        exp_after_death: outcome.exp_after,
        death_context,
        penalty_applied_at: epoch_ms,
        sp: None,
        karma: karma_after,
    };
    let applied = match store.lock() {
        Ok(mut st) => st.apply_death_experience(&spec),
        Err(_) => return Some(outcome),
    };
    if applied.is_err() {
        return Some(outcome);
    }
    // Persist the dead vitals immediately so a crash/relogin before the next hot
    // flush never resurrects the character at positive HP.
    if let Some(snap) = state.hot_world.get_entity(player_id) {
        if let Ok(mut st) = store.lock() {
            let _ = st.record_vitals(
                char_id,
                0.0,
                f64::from(snap.max_hp),
                f64::from(snap.mp),
                f64::from(snap.max_mp),
                f64::from(snap.cp),
                true,
            );
        }
    }

    super::seven_signs::on_festival_member_exit(state, char_id, outbound);
    // Refresh the dead actor's authoritative record with the new EXP/level/karma
    // while keeping the hot-world dead vitals (HP 0).
    refresh_actor_view_with_hot_vitals(
        world_data, store, state, conn_id, player_id, now_ms, outbound,
    );
    if washed > 0 {
        super::progression::broadcast_karma_change(world_data, store, state, conn_id, outbound);
    }
    Some(outcome)
}

/// Rebuilds the actor view/UserInfo from the persisted record overlaid with the
/// current hot-world vitals (dead HP 0, or revived 70% HP), without filling
/// vitals or touching the death entitlement.
fn refresh_actor_view_with_hot_vitals(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(mut ch) =
        super::progression::load_actor_record_for_refresh(store, state, conn_id, i64::from(player_id))
    else {
        return;
    };
    if let Some(snap) = state.hot_world.get_entity(player_id) {
        ch.hp = f64::from(snap.hp);
        ch.max_hp = f64::from(snap.max_hp);
        ch.mp = f64::from(snap.mp);
        ch.max_mp = f64::from(snap.max_mp);
        ch.cp = f64::from(snap.cp);
        ch.max_cp = f64::from(snap.max_cp);
    }
    let Some((user_info_pkt, view, _, _, _)) =
        super::progression::build_actor_user_info_with_effects(state, conn_id, world_data, &ch, now_ms)
    else {
        return;
    };
    if !super::progression::is_pending_appear(state, conn_id) {
        queue_send(&mut state.sessions, conn_id, &user_info_pkt, outbound);
    }
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.actor = Some(view);
    }
}

/// Canonical C4 chaotic death drop: a chaotic character (`karma > 0`, `pk >= 6`)
/// rolls each eligible item directly against its karma-scaled rate
/// (`bag/armor = clamp((karma * 30) / 2480 - 5, 1, 30)%`, `weapon = max(1, bag/3)%`,
/// scaled by `0.25` on battlefield deaths) up to 5 items. `General.pkDeathDropChance`
/// defaults to `1.0` (no separate global roll gate).
/// `guards` carries the death-context exemptions (active siege / arena-duel,
/// plus C4 PvP-zone and either-direction clan-war guards).
fn apply_pk_death_drop(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    ch: &CharacterRecord,
    guards: PkDeathDropContext,
    outbound: &mut Vec<OutboundCmd>,
) {
    let drop_chance = c4_pk_drop_configured_chance(state.sim.config.general.pk_death_drop_chance);
    if !pk_death_drop_allowed(ch.karma, ch.pk, guards) {
        return;
    }
    let starter_ids: HashSet<u32> = world_data
        .starter_items
        .values()
        .flat_map(|items| items.iter().map(|spec| spec.self_id))
        .collect();
    let mut eligible: Vec<(&crate::persistence::ItemRecord, PkDropCandidate)> = Vec::new();
    let pet_locked_ids: HashSet<i64> = {
        let Ok(st) = store.lock() else {
            return;
        };
        ch.items
            .iter()
            .filter(|item| super::summon::is_pet_control_item_locked(state, &st, ch.id, item.id))
            .map(|item| item.id)
            .collect()
    };
    for item in &ch.items {
        let meta = world_data.static_world.get_item_meta(item.self_id);
        let template = world_data.static_world.get_item(item.self_id);
        let kind = meta.map(|m| m.kind.as_str()).unwrap_or("");
        let is_quest =
            template.is_some_and(|t| t.is_quest()) || kind.eq_ignore_ascii_case("Other.Quest");
        let info = PkDropItemInfo {
            self_id: item.self_id,
            kind,
            amount: item.amount,
            is_quest,
            // Runtime item metadata has no shadow/newbie flags yet; hero, starter,
            // and summoned/dead pet-control locks are enforced live.
            is_shadow: false,
            is_hero: l2_siege_core::olympiad::is_hero_weapon_id(i64::from(item.self_id)),
            is_starter: starter_ids.contains(&item.self_id),
            is_newbie: false,
            droppable: !super::olympiad::is_hero_weapon_undroppable(item.self_id)
                && !super::olympiad::is_hero_circlet(item.self_id)
                && !super::olympiad::is_noblesse_tiara(item.self_id),
            pet_locked: pet_locked_ids.contains(&item.id),
        };
        if !info.eligible() {
            continue;
        }
        let is_weapon = kind.contains("Weapon");
        eligible.push((
            item,
            PkDropCandidate {
                equipped: item.equipped,
                is_weapon,
            },
        ));
    }
    if eligible.is_empty() {
        return;
    }
    let candidates: Vec<PkDropCandidate> = eligible.iter().map(|(_, c)| *c).collect();
    let picks = {
        let mut rng = l2_cold_world_core::rng::FnRng(|| state.npc_world.rng.next_f64());
        roll_pk_drop_plan_for_karma(&candidates, ch.karma, false, drop_chance, &mut rng)
    };
    if picks.is_empty() {
        return;
    }
    let (x, y, z) = state
        .hot_world
        .get_entity(ch.id as u32)
        .map(|snap| {
            (
                f64_to_i32(f64::from(snap.x)),
                f64_to_i32(f64::from(snap.y)),
                f64_to_i32(f64::from(snap.z)),
            )
        })
        .unwrap_or((ch.loc_x, ch.loc_y, ch.loc_z));
    let aoi_radius = state.npc_world.aoi_radius;
    let mut dropped_any = false;
    for index in picks {
        let Some((item, _)) = eligible.get(index) else {
            continue;
        };
        let wire = world_data.item_wire.get(&item.self_id);
        let meta = world_data.static_world.get_item_meta(item.self_id);
        let template = world_data.static_world.get_item(item.self_id);
        let name = wire
            .map(|w| w.name.clone())
            .or_else(|| meta.map(|m| m.name.clone()))
            .unwrap_or_else(|| item.name.clone());
        let stackable = wire
            .map(|w| w.stackable)
            .or_else(|| template.map(|t| t.is_stackable_strict()))
            .unwrap_or(item.amount > 1);
        let mass = wire
            .map(|w| w.mass)
            .or_else(|| template.map(|t| t.mass))
            .unwrap_or(0.0);
        let enchant = if stackable { 0 } else { item.enchant };
        // Consume the full row atomically while taking any attached `pet_data`
        // (and its inventory) so dropping an unsummoned pet collar never wipes it.
        let taken_pet = match store.lock() {
            Ok(mut st) => match st.consume_item_taking_pet_data(ch.id, item.id, item.amount, stackable) {
                Ok((_, pet)) => pet,
                Err(_) => continue,
            },
            Err(_) => return,
        };
        super::ground_items::spawn_ground_item_and_notify_with_pet(
            state,
            Some(conn_id),
            aoi_radius,
            item.self_id,
            name,
            item.amount,
            enchant,
            stackable,
            mass,
            x,
            y,
            z,
            taken_pet,
            outbound,
        );
        dropped_any = true;
    }
    if dropped_any {
        // A dropped worn item changes the paperdoll/load: refresh the view, send
        // ItemsList and broadcast CharInfo to viewers.
        let _ = super::items::refresh_actor_equipment_and_stats(
            world_data, store, state, conn_id, true, true, true, outbound,
        );
    }
}

/// Non-karma NPC-killer death drop (`death.npc_kill_item_drop`), delegating
/// branch/limit/eligibility rolls to `l2_c4_rules_core::plan_npc_death_drop`.
#[allow(clippy::too_many_arguments)]
fn apply_npc_death_drop(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    attacker_id: u32,
    ch: &CharacterRecord,
    ctx: &l2_cold_world_core::death::DeathPenaltyContext,
    guards: PkDeathDropContext,
    outbound: &mut Vec<OutboundCmd>,
) {
    let rate_pct = state.sim.config.general.player_rate_drop;
    let limit = state.sim.config.general.player_drop_limit;
    if rate_pct <= 0.0 || limit == 0 || ch.items.is_empty() {
        return;
    }
    let starter_ids: HashSet<u32> = world_data
        .starter_items
        .values()
        .flat_map(|items| items.iter().map(|spec| spec.self_id))
        .collect();
    let pet_locked_ids: HashSet<i64> = {
        let Ok(st) = store.lock() else {
            return;
        };
        ch.items
            .iter()
            .filter(|item| super::summon::is_pet_control_item_locked(state, &st, ch.id, item.id))
            .map(|item| item.id)
            .collect()
    };
    let mut rows: Vec<(&crate::persistence::ItemRecord, NpcDeathDropCandidate)> = Vec::new();
    for item in &ch.items {
        let meta = world_data.static_world.get_item_meta(item.self_id);
        let template = world_data.static_world.get_item(item.self_id);
        let kind = meta.map(|m| m.kind.as_str()).unwrap_or("");
        let is_quest =
            template.is_some_and(|t| t.is_quest()) || kind.eq_ignore_ascii_case("Other.Quest");
        let info = PkDropItemInfo {
            self_id: item.self_id,
            kind,
            amount: item.amount,
            is_quest,
            is_shadow: false,
            is_hero: l2_siege_core::olympiad::is_hero_weapon_id(i64::from(item.self_id)),
            is_starter: starter_ids.contains(&item.self_id),
            is_newbie: false,
            droppable: !super::olympiad::is_hero_weapon_undroppable(item.self_id)
                && !super::olympiad::is_hero_circlet(item.self_id)
                && !super::olympiad::is_noblesse_tiara(item.self_id),
            pet_locked: pet_locked_ids.contains(&item.id),
        };
        if !info.eligible() {
            continue;
        }
        rows.push((
            item,
            NpcDeathDropCandidate {
                item_id: item.id,
                eligible: true,
                equipped: item.equipped,
                is_weapon: kind.contains("Weapon"),
            },
        ));
    }
    if rows.is_empty() {
        return;
    }
    let candidates: Vec<NpcDeathDropCandidate> = rows.iter().map(|(_, c)| *c).collect();
    let mut rolls = Vec::with_capacity(candidates.len() + 1);
    for _ in 0..=candidates.len() {
        rolls.push(state.npc_world.rng.next_f64());
    }
    let killer_is_raid = state
        .npc_world
        .npcs
        .get(&attacker_id)
        .is_some_and(|n| n.template.raid_boss);
    let has_drop_penalty_reduction = state
        .sessions
        .get(&conn_id)
        .is_some_and(|s| {
            let now_ms = state.wall_clock.now_ms();
            super::effects::has_active_effect_key(&s.effects, "fortune_of_noblesse", now_ms)
                || s.effects.iter().any(|e| {
                    e.key == "charm_of_luck"
                        && e.expires_at_ms.is_none_or(|exp| exp > now_ms)
                        && l2_skills_core::lifecycle::charm_of_luck_covers_level(
                            e.level,
                            ch.level,
                        )
                })
        });
    let outcome = plan_npc_death_drop(&NpcDeathDropInput {
        killer_kind: "npc",
        level: i64::from(ch.level),
        gm: false,
        mutual_clan_war: guards.clan_war_either_direction,
        pvp_zone_playable_killer: guards.pvp_zone_with_playable_killer,
        festival: ctx.festival,
        lucky_vs_raid: (ctx.lucky_skill || has_drop_penalty_reduction) && killer_is_raid,
        player_rate_drop_pct: rate_pct,
        player_drop_limit: limit,
        candidates: &candidates,
        rolls: &rolls,
    });
    if outcome.dropped.is_empty() {
        return;
    }
    let (x, y, z) = state
        .hot_world
        .get_entity(ch.id as u32)
        .map(|snap| {
            (
                f64_to_i32(f64::from(snap.x)),
                f64_to_i32(f64::from(snap.y)),
                f64_to_i32(f64::from(snap.z)),
            )
        })
        .unwrap_or((ch.loc_x, ch.loc_y, ch.loc_z));
    let aoi_radius = state.npc_world.aoi_radius;
    let mut dropped_any = false;
    for item_obj_id in outcome.dropped {
        let Some((item, _)) = rows.iter().find(|(it, _)| it.id == item_obj_id) else {
            continue;
        };
        let wire = world_data.item_wire.get(&item.self_id);
        let meta = world_data.static_world.get_item_meta(item.self_id);
        let template = world_data.static_world.get_item(item.self_id);
        let name = wire
            .map(|w| w.name.clone())
            .or_else(|| meta.map(|m| m.name.clone()))
            .unwrap_or_else(|| item.name.clone());
        let stackable = wire
            .map(|w| w.stackable)
            .or_else(|| template.map(|t| t.is_stackable_strict()))
            .unwrap_or(item.amount > 1);
        let mass = wire
            .map(|w| w.mass)
            .or_else(|| template.map(|t| t.mass))
            .unwrap_or(0.0);
        let enchant = if stackable { 0 } else { item.enchant };
        let taken_pet = match store.lock() {
            Ok(mut st) => match st.consume_item_taking_pet_data(ch.id, item.id, item.amount, stackable) {
                Ok((_, pet)) => pet,
                Err(_) => continue,
            },
            Err(_) => return,
        };
        super::ground_items::spawn_ground_item_and_notify_with_pet(
            state,
            Some(conn_id),
            aoi_radius,
            item.self_id,
            name,
            item.amount,
            enchant,
            stackable,
            mass,
            x,
            y,
            z,
            taken_pet,
            outbound,
        );
        dropped_any = true;
    }
    if dropped_any {
        let _ = super::items::refresh_actor_equipment_and_stats(
            world_data, store, state, conn_id, true, true, true, outbound,
        );
    }
}

/// `Revive` non-resurrection recovery (`restart_to_town` / clan hall): resolves
/// the pending death entitlement without restoring EXP.
pub(super) fn clear_pending_restoration_on_restart(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    char_id: i64,
    reason: &str,
) -> bool {
    let resolved_at = state.epoch_now_ms();
    match store.lock() {
        Ok(mut st) => st
            .clear_character_death_experience(char_id, reason, resolved_at)
            .unwrap_or(false),
        Err(_) => false,
    }
}

/// `DeathExperience.restoreFromResurrection` + `Database.restoreCharacterDeathExperience`:
/// restores `restore_percent` of the death's lost EXP (capped at `expBeforeDeath`),
/// persists the resolved level/EXP, and emits the refreshed `UserInfo`.
/// Returns the persisted outcome when a pending entitlement existed.
pub(super) fn restore_on_resurrection(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    restore_percent: f64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<crate::persistence::DeathExperienceRestoreOutcome> {
    let resolved_at = state.epoch_now_ms();
    let max_level = state.sim.config.effective_max_level().max(1);
    let outcome = match store.lock() {
        Ok(mut st) => st
            .restore_character_death_experience(char_id, restore_percent, resolved_at, max_level)
            .ok()
            .flatten(),
        Err(_) => None,
    };
    // Refresh the (now alive) actor's UserInfo with restored EXP/level whether or
    // not a pending entitlement existed.
    let now_ms = state.wall_clock.now_ms();
    refresh_actor_view_with_hot_vitals(
        world_data,
        store,
        state,
        conn_id,
        char_id as u32,
        now_ms,
        outbound,
    );
    outcome
}

/// Sends `RelationChanged` for `conn_id`'s actor to all known actors, using the
/// actor's current karma (`autoAttackable` = karma > 0) and clan relation mask.
pub(super) fn broadcast_relation_changed_to_neighbors(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, karma, clan_id, neighbors)) = state.sessions.get(&conn_id).and_then(|s| {
        let actor = s.actor.as_ref()?;
        Some((
            actor.char_id,
            actor.karma,
            actor.clan_id,
            s.known_actors.iter().copied().collect::<Vec<_>>(),
        ))
    }) else {
        return;
    };
    let relation = if clan_id != 0 {
        store
            .lock()
            .ok()
            .and_then(|st| {
                st.clan_by_id(clan_id).map(|clan| {
                    super::clan::relation_mask_for_target(clan_id, char_id, clan.leader_id)
                })
            })
            .unwrap_or(0)
    } else {
        0
    };
    for other_id in neighbors {
        if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
            let viewer_clan_id = state
                .sessions
                .get(&other_conn)
                .and_then(|s| s.actor.as_ref())
                .map(|a| a.clan_id)
                .unwrap_or(0);
            let (war_bits, war_attackable) =
                super::clan::clan_war_relation_for_viewer(state, viewer_clan_id, clan_id);
            let rel = relation | war_bits;
            let aa = i32::from(karma > 0 || war_attackable);
            let pkt = encode_relation_changed(char_id as i32, rel, aa, karma, 0);
            queue_send(&mut state.sessions, other_conn, &pkt, outbound);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use l2_c4_protocol::unframe_body;
    use l2_c4_protocol::wire::PacketReader;
    use l2_hot_world_core::{EntitySpec, DEFAULT_SPATIAL_CELL_SIZE, FLAG_ALIVE, FLAG_REAL_PLAYER};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Condvar;

    static DEATH_TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    struct LocalTempDir {
        path: PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let seq = DEATH_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2_death_test_{tag}_{}_{}",
                std::process::id(),
                seq
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }
    }

    impl Drop for LocalTempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_player(
        world_data: &Arc<LoadedWorldData>,
        store: &Arc<Mutex<WorldStore>>,
        hot_world: &mut HotWorldEngine,
        aoi_grid: &mut SpatialGrid2D,
        account: &str,
        name: &str,
        level: i32,
        exp: i64,
        x: f64,
        y: f64,
    ) -> i64 {
        let chars = {
            let mut db = store.lock().unwrap();
            db.create_character(NewCharacterSpec {
                username: account.to_string(),
                name: name.to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level,
                hp: 80.0,
                max_hp: 80.0,
                mp: 30.0,
                max_mp: 30.0,
                cp: 32.0,
                max_cp: 32.0,
                loc_x: f64_to_i32(x),
                loc_y: f64_to_i32(y),
                loc_z: -3104,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap()
        };
        let char_id = chars.id;
        let (max_hp, max_mp, max_cp) = world_data.vitals_for(0, level.max(1) as u32);
        let (hp, mp, cp) = (max_hp, max_mp, max_cp);
        {
            let mut db = store.lock().unwrap();
            db.record_experience(char_id, level, exp, 0, true).unwrap();
            db.record_vitals(char_id, hp, max_hp, mp, max_mp, cp, true)
                .unwrap();
        }
        let ch = store.lock().unwrap().character_by_id(char_id).unwrap();
        let (_, view) = build_user_info_and_view(&ch, world_data, 0);
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: char_id as u32,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: max_hp as f32,
                max_hp: max_hp as f32,
                mp: max_mp as f32,
                max_mp: max_mp as f32,
                cp: max_cp as f32,
                max_cp: max_cp as f32,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: x as f32,
                y: y as f32,
                z: -3104.0,
                move_speed: view.run_speed as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        aoi_grid.upsert(char_id as u32, x, y);
        char_id
    }

    fn setup_runtime(
        level: i32,
        exp: i64,
        karma: i32,
        pk: i32,
        with_lucky: bool,
    ) -> (LocalTempDir, GameRuntime, u64, i64) {
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let temp = LocalTempDir::new("death");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
        store.ensure_account("headless_2", "test").unwrap();
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let char_id = spawn_player(
            &world_data,
            &store,
            &mut hot_world,
            &mut aoi_grid,
            "headless_1",
            "DeathHero",
            level,
            exp,
            -71338.0,
            258271.0,
        );
        let conn_id = 1u64;
        store
            .lock()
            .unwrap()
            .update_character_pvp_pk_karma(char_id, 0, pk, karma)
            .unwrap();
        let ch = store.lock().unwrap().character_by_id(char_id).unwrap();
        let (_, view) = build_user_info_and_view(&ch, &world_data, 0);
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.username = Some("headless_1".to_string());
        session.selected_char_id = Some(char_id);
        session.actor = Some(view);
        if with_lucky {
            session.known_skills.insert(LUCKY_SKILL_ID, (1, true));
        }
        let mut sessions = HashMap::new();
        sessions.insert(conn_id, session);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(char_id, conn_id);
        let state = WorldState {
            sim: WorldSim::default(),
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid,
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        (temp, runtime, conn_id, char_id)
    }

    fn mark_dead(state: &mut WorldState, player_id: u32) {
        let snap = state.hot_world.get_entity(player_id).unwrap();
        let _ = state
            .hot_world
            .set_flags(player_id, snap.flags & !FLAG_ALIVE);
        let _ = state.hot_world.set_vitals(
            player_id,
            0.0,
            snap.max_hp,
            snap.mp,
            snap.max_mp,
            snap.cp,
            snap.max_cp,
        );
    }

    /// Adds an online playable character/session (used as a killer or summon owner).
    fn add_other_player(
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
        account: &str,
        name: &str,
        level: i32,
        clan_id: i64,
    ) -> i64 {
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let char_id = spawn_player(
            &world_data,
            &store,
            &mut state.hot_world,
            &mut state.aoi_grid,
            account,
            name,
            level,
            0,
            -71338.0,
            258271.0,
        );
        let ch = store.lock().unwrap().character_by_id(char_id).unwrap();
        let (_, mut view) = build_user_info_and_view(&ch, &world_data, 0);
        view.clan_id = clan_id;
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.username = Some(account.to_string());
        session.selected_char_id = Some(char_id);
        session.actor = Some(view);
        state.sessions.insert(conn_id, session);
        state.char_to_conn.insert(char_id, conn_id);
        char_id
    }

    fn set_actor_clan(state: &mut WorldState, conn_id: u64, clan_id: i64) {
        state
            .sessions
            .get_mut(&conn_id)
            .expect("session")
            .actor
            .as_mut()
            .expect("actor")
            .clan_id = clan_id;
    }

    fn add_char_items(
        store: &Arc<Mutex<WorldStore>>,
        char_id: i64,
        items: &[(u32, &str, i64, bool)],
    ) {
        let mut st = store.lock().unwrap();
        for (self_id, name, amount, stackable) in items {
            st.add_item(
                char_id,
                crate::persistence::AddItemSpec {
                    self_id: *self_id,
                    name: name.to_string(),
                    amount: *amount,
                    enchant: 0,
                    slot: 0,
                    stackable: *stackable,
                },
            )
            .unwrap();
        }
    }

    /// Positions a player inside the Gludio castle siege battlefield.
    fn move_into_gludio_battlefield(state: &mut WorldState, player_id: u32) {
        assert!(
            state
                .hot_world
                .set_position(player_id, -18_000.0, 110_000.0, -3_000.0),
            "victim must move into the Gludio battlefield"
        );
    }

    /// Pushes an active Gludio (castle id 1) siege state into the simulation.
    fn activate_gludio_siege(state: &mut WorldState, registrations: Vec<(i64, &str)>) {
        state
            .sim
            .sieges
            .push(super::super::siege::CastleState {
                id: 1,
                name: "Gludio".to_string(),
                starts_at: 0,
                ends_at: 0,
                active: true,
                owner_clan_id: None,
                attacker_clan_id: None,
                tax_percent: 15,
                treasury: 0,
                registrations: registrations
                    .into_iter()
                    .map(|(id, side)| (id, side.to_string()))
                    .collect(),
                score: 0.0,
                herald_x: 0,
                herald_y: 0,
                herald_z: 0,
                interval_ms: 1,
                lead_ms: 0,
                duration_ms: 1,
                route: None,
                route_requested: false,
            });
    }

    fn add_sim_clan(state: &mut WorldState, id: i64, leader_id: i64, at_war_with: Vec<i64>) {
        #[cfg(feature = "bots")]
        state
            .sim
            .living
            .clans
            .push(super::super::bots::living_world::SimClan {
                id,
                name: format!("Clan{id}"),
                level: 4,
                leader_id,
                members: vec![leader_id],
                founded_at: 0,
                at_war_with,
            });
        #[cfg(not(feature = "bots"))]
        {
            let _ = leader_id;
            for target in at_war_with {
                state.sim.player_clan_wars.insert((id, target));
            }
        }
    }

    fn add_summon_owned_by(state: &mut WorldState, owner_char_id: i64) -> u32 {
        let summon_id = state.npc_world.allocate_id();
        state.npc_world.summons.insert(
            summon_id,
            super::super::summon::SummonState::new_servitor(
                owner_char_id,
                0,
                super::super::summon::SummonControlMode::Follow,
                true,
                60_000,
                60_000,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
            ),
        );
        state
            .npc_world
            .owner_to_summon
            .insert(owner_char_id, summon_id);
        summon_id
    }

    fn bodies(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => unframe_body(frame).ok().map(|b| b.to_vec()),
                _ => None,
            })
            .collect()
    }


    fn real_world() -> Arc<LoadedWorldData> {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data"))
    }

    fn console_texts(outbound: &[OutboundCmd]) -> Vec<(i32, Vec<i32>)> {
        bodies(outbound)
            .iter()
            .filter_map(|b| {
                if b.first().copied() != Some(0x64) {
                    return None;
                }
                let mut r = PacketReader::new(b);
                let id = r.read_d().ok()?;
                let count = r.read_d().ok()?;
                let mut params = Vec::new();
                for _ in 0..count.max(0) {
                    if r.read_d().ok()? != 1 {
                        return None;
                    }
                    params.push(r.read_d().ok()?);
                }
                Some((id, params))
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_real_player(
        world_data: &Arc<LoadedWorldData>,
        store: &Arc<Mutex<WorldStore>>,
        hot_world: &mut HotWorldEngine,
        aoi_grid: &mut SpatialGrid2D,
        account: &str,
        name: &str,
        class_id: i32,
        level: i32,
        exp: i64,
        x: f64,
        y: f64,
        equipped_weapon: Option<u32>,
    ) -> (i64, super::super::PlayerActorView) {
        let char_id = {
            let mut db = store.lock().unwrap();
            db.ensure_account(account, "test").unwrap();
            let ch = db
                .create_character(NewCharacterSpec {
                    username: account.to_string(),
                    name: name.to_string(),
                    class_id,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level,
                    hp: 80.0,
                    max_hp: 80.0,
                    mp: 30.0,
                    max_mp: 30.0,
                    cp: 32.0,
                    max_cp: 32.0,
                    loc_x: f64_to_i32(x),
                    loc_y: f64_to_i32(y),
                    loc_z: -3104,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap();
            // Active-skill requirements (weapon kind/mask) are enforced since the
            // combat/effects track; seed a no-grade sword so the overhit request
            // reaches the cast without an Expertise grade penalty.
            if let Some(self_id) = equipped_weapon {
                let items = db
                    .add_item(
                        ch.id,
                        crate::persistence::AddItemSpec {
                            self_id,
                            name: "Short Sword".to_string(),
                            amount: 1,
                            enchant: 0,
                            slot: 0,
                            stackable: false,
                        },
                    )
                    .unwrap();
                let item = items.into_iter().next().expect("equipped weapon row");
                db.set_item_equip_state(ch.id, item.id, true, 7).unwrap();
            }
            db.record_experience(ch.id, level, exp, 0, true).unwrap();
            let (max_hp, max_mp, max_cp) = world_data.vitals_for(class_id as u32, level.max(1) as u32);
            db.record_vitals(ch.id, max_hp, max_hp, max_mp, max_mp, max_cp, true)
                .unwrap();
            ch.id
        };
        let ch = store.lock().unwrap().character_by_id(char_id).unwrap();
        let (_, view) = build_user_info_and_view(&ch, world_data, 0);
        let (max_hp, max_mp, max_cp) = world_data.vitals_for(class_id as u32, level.max(1) as u32);
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: char_id as u32,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: max_hp as f32,
                max_hp: max_hp as f32,
                mp: max_mp.max(2000.0) as f32,
                max_mp: max_mp.max(2000.0) as f32,
                cp: max_cp as f32,
                max_cp: max_cp as f32,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: x as f32,
                y: y as f32,
                z: -3104.0,
                move_speed: view.run_speed as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        aoi_grid.upsert(char_id as u32, x, y);
        (char_id, view)
    }

    fn setup_real_cast_runtime(
        caster_class: i32,
        caster_skill_level: i32,
    ) -> (LocalTempDir, GameRuntime, u64, i64, u64, i64) {
        let world_data = real_world();
        let temp = LocalTempDir::new("real_cast");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let (victim_id, victim_view) = spawn_real_player(
            &world_data,
            &store,
            &mut hot_world,
            &mut aoi_grid,
            "headless_1",
            "VictimHero",
            0,
            10,
            55_000,
            -71338.0,
            258271.0,
            None,
        );
        let (caster_id, caster_view) = spawn_real_player(
            &world_data,
            &store,
            &mut hot_world,
            &mut aoi_grid,
            "headless_2",
            "OracleHero",
            caster_class,
            70,
            0,
            -71338.0,
            258271.0,
            None,
        );
        let victim_conn = 1u64;
        let caster_conn = 2u64;
        let mut victim = ConnSession::new([0u8; 8]);
        victim.phase = ConnPhase::InWorld;
        victim.username = Some("headless_1".to_string());
        victim.selected_char_id = Some(victim_id);
        victim.actor = Some(victim_view);
        let mut caster = ConnSession::new([0u8; 8]);
        caster.phase = ConnPhase::InWorld;
        caster.username = Some("headless_2".to_string());
        caster.selected_char_id = Some(caster_id);
        caster.actor = Some(caster_view);
        caster.known_skills.insert(1016, (caster_skill_level, false));
        caster.known_actors.insert(victim_id);
        caster.target_id = Some(victim_id as i32);
        let mut sessions = HashMap::new();
        sessions.insert(victim_conn, victim);
        sessions.insert(caster_conn, caster);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(victim_id, victim_conn);
        char_to_conn.insert(caster_id, caster_conn);
        let state = WorldState {
            sim: WorldSim::default(),
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid,
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        (temp, runtime, victim_conn, victim_id, caster_conn, caster_id)
    }

    // Kills the victim through the real damage path, then casts a resurrection
    // skill through the real request handler and ticks the cast to landing.
    fn kill_and_cast_resurrect(
        world_data: &Arc<LoadedWorldData>,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        victim_id: i64,
        caster_conn: u64,
        skill_id: i32,
    ) -> Vec<OutboundCmd> {
        let t0 = state.wall_clock.now_ms() + 10;
        let mut death_out = Vec::new();
        let dealt = super::super::combat::apply_damage_with_stats(
            world_data,
            store,
            state,
            1_000_000,
            victim_id as u32,
            9999,
            t0,
            &mut death_out,
        );
        assert!(dealt > 0);
        assert!(
            bodies(&death_out).iter().any(|b| b[0] == 0x06),
            "victim death must emit Die before resurrection"
        );
        let mut cast_out = Vec::new();
        super::super::skills::handle_skill_use_request(
            world_data, store, state, caster_conn, skill_id, false, &mut cast_out,
        );
        let cast = state
            .sessions
            .get(&caster_conn)
            .and_then(|session| session.combat.active_cast)
            .expect("real request handler must start the resurrection cast");
        assert!(cast.is_resurrect_skill, "resurrection cast flag");
        assert_eq!(cast.target_id, victim_id as u32);
        let land = cast.land_at_ms;
        let mut land_out = Vec::new();
        super::super::combat::tick_combat(
            world_data,
            store,
            state,
            land.saturating_add(10),
            &mut land_out,
        );
        // Accept the emitted ConfirmDlg (0xed) on the victim session.
        if let Some(&vconn) = state.char_to_conn.get(&victim_id) {
            if let Some(offer) = state.sessions.get(&vconn).and_then(|s| s.pending_resurrect) {
                super::super::skills::on_dlg_answer(
                    world_data,
                    store,
                    state,
                    vconn,
                    1510,
                    1,
                    offer.requester_id,
                    &mut land_out,
                );
            }
        }
        land_out
    }

    fn expected_restored_exp(lost: i64, percent: f64) -> i64 {
        l2_cold_world_core::rng::js_round(lost as f64 * percent / 100.0) as i64
    }

    #[test]
    fn restart_point_clears_pending_death_entitlement_and_refreshes_user_info() {
        let (_temp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 0, 0, false);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        let now_ms = state.wall_clock.now_ms();
        let mut died_out = Vec::new();
        let outcome = on_player_died(
            &world_data,
            &store,
            &mut state,
            conn_id,
            char_id as u32,
            1_000_000,
            now_ms,
            &mut died_out,
        )
        .expect("death penalty outcome");
        assert!(outcome.eligible);
        assert_eq!(outcome.exp_lost, 2_038);
        mark_dead(&mut state, char_id as u32);
        let snap = state.hot_world.get_entity(char_id as u32).unwrap();
        let expected_respawn_hp = (f64::from(snap.max_hp) * 0.7).round();

        let pending = store
            .lock()
            .unwrap()
            .fetch_character_death_experience(char_id)
            .unwrap()
            .expect("pending row");
        assert!(pending.pending_restoration);

        // RestartPoint(0) -> regional town gatekeeper: clears the pending
        // entitlement without restoring EXP, revives at 70% max HP, sends
        // Revive -> SocialAction 9 -> UserInfo -> TeleportTo, and teleports to
        // the C4 region destination (cell 17_25 -> ti_village + (50, 0)), not
        // to the class starter spawn. JS `actor.fallingUntil` is not reset by
        // RestartPoint/Revive/TeleportTo, so the deadline must survive restart.
        let falling_before = state.wall_clock.now_ms() + 42_000;
        state.sessions.get_mut(&conn_id).unwrap().falling_until_ms = falling_before;
        let mut restart_out = Vec::new();
        runtime.on_restart_point(&mut state, conn_id, 0, &mut restart_out);
        assert_eq!(
            state.sessions.get(&conn_id).unwrap().falling_until_ms,
            falling_before,
            "restart must not reset the JS fallingUntil deadline"
        );
        drop(state);
        let pkt_bodies = bodies(&restart_out);
        let ops: Vec<u8> = pkt_bodies.iter().map(|b| b[0]).collect();
        assert!(ops.contains(&0x0e), "StatusUpdate after restart: {ops:?}");
        assert!(ops.contains(&0x07), "Revive after restart: {ops:?}");
        assert!(ops.contains(&0x28), "TeleportToLocation after restart: {ops:?}");
        assert!(!ops.contains(&0x04), "UserInfo must wait for Appearing (0x30): {ops:?}");
        let pos = |op: u8| {
            ops.iter()
                .position(|&o| o == op)
                .unwrap_or_else(|| panic!("missing op {op:#x} in {ops:?}"))
        };
        assert!(pos(0x07) < pos(0x2d), "Revive before SocialAction 9: {ops:?}");
        assert!(pos(0x2d) < pos(0x28), "SocialAction 9 before TeleportTo: {ops:?}");
        let social = &pkt_bodies[pos(0x2d)];
        let mut sr = PacketReader::new(social);
        assert_eq!(sr.read_d().unwrap(), char_id as i32);
        assert_eq!(sr.read_d().unwrap(), 9, "Revive delay 0 sends SocialAction 9");
        let tp = &pkt_bodies[pos(0x28)];
        let mut tr = PacketReader::new(tp);
        assert_eq!(tr.read_d().unwrap(), char_id as i32);
        // (-71338, 258271) is region cell 17_25 -> ti_village; the Talking
        // Island gatekeeper is (-84108 + 50, 244604, -3728).
        assert_eq!(tr.read_d().unwrap(), -84058);
        assert_eq!(tr.read_d().unwrap(), 244604);
        assert_eq!(tr.read_d().unwrap(), -3728);
        let mut appear_out = Vec::new();
        let mut state = runtime.state.lock().unwrap();
        runtime.on_appeared(&mut state, conn_id, &mut appear_out);
        drop(state);
        assert!(
            bodies(&appear_out).iter().any(|b| b[0] == 0x04),
            "UserInfo (0x04) must arrive on Appearing (0x30)"
        );

        let row = store
            .lock()
            .unwrap()
            .fetch_character_death_experience(char_id)
            .unwrap()
            .expect("resolved row");
        assert!(!row.pending_restoration);
        assert_eq!(row.resolution_reason, "restart_to_town");
        assert!(row.resolved_at.is_some());
        let ch = store.lock().unwrap().character_by_id(char_id).unwrap();
        assert_eq!((ch.level, ch.exp), (10, 52_962), "restart does not restore EXP");
        assert!((ch.hp - expected_respawn_hp).abs() <= 0.001);
    }

    #[test]
    fn restart_point_with_karma_restarts_at_regional_chaotic_point() {
        let (_temp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 240, 0, false);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        let now_ms = state.wall_clock.now_ms();
        let mut died_out = Vec::new();
        on_player_died(
            &world_data,
            &store,
            &mut state,
            conn_id,
            char_id as u32,
            1_000_000,
            now_ms,
            &mut died_out,
        )
        .expect("death penalty outcome");
        mark_dead(&mut state, char_id as u32);
        let karma = state
            .sessions
            .get(&conn_id)
            .unwrap()
            .actor
            .as_ref()
            .unwrap()
            .karma;
        assert!(
            karma > 0,
            "death EXP wash must leave positive karma for the chaotic branch: {karma}"
        );
        let seed = 0x5EED_u64;
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
        let mut probe = l2_hot_combat_core::CombatRng::new(seed);
        let first_roll = probe.next_f64();
        let second_roll = probe.next_f64();
        // (-71338, 258271, -3104) is region cell 17_25 -> ti_village chaotic table.
        assert_eq!(
            l2_world_data::restart::region_group(-71338, 258271, Some(-3104)),
            Some("ti_village")
        );
        let expected = l2_world_data::restart::chaotic_respawn_coords(
            -71338,
            258271,
            Some(-3104),
            first_roll,
        );
        let town_dest = l2_world_data::restart::respawn_coords(-71338, 258271, Some(-3104));
        assert_ne!(
            (expected.loc_x, expected.loc_y),
            (town_dest.loc_x, town_dest.loc_y),
            "the chaotic PK point must be outside the town gatekeeper destination"
        );
        let mut restart_out = Vec::new();
        runtime.on_restart_point(&mut state, conn_id, 0, &mut restart_out);
        // JS `getChaoticRespawnCoords` calls `Math.random()` once for the index.
        assert_eq!(
            state.npc_world.rng.next_f64(),
            second_roll,
            "karma restart consumes exactly one RNG draw"
        );
        drop(state);
        let pkt_bodies = bodies(&restart_out);
        let ops: Vec<u8> = pkt_bodies.iter().map(|b| b[0]).collect();
        assert!(ops.contains(&0x07) && ops.contains(&0x2d), "Revive + SocialAction 9: {ops:?}");
        let tp = pkt_bodies
            .iter()
            .find(|b| b[0] == 0x28)
            .expect("TeleportToLocation");
        let mut tr = PacketReader::new(tp);
        assert_eq!(tr.read_d().unwrap(), char_id as i32);
        assert_eq!(tr.read_d().unwrap(), expected.loc_x);
        assert_eq!(tr.read_d().unwrap(), expected.loc_y);
        assert_eq!(tr.read_d().unwrap(), expected.loc_z);
    }

    #[test]
    fn resurrection_skill_1016_elven_oracle_scales_restore_by_wit() {
        let (_temp, runtime, victim_conn, victim_id, caster_conn, _caster_id) =
            setup_real_cast_runtime(29, 7);
        let _ = victim_conn;
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        let wit = state
            .sessions
            .get(&caster_conn)
            .unwrap()
            .actor
            .as_ref()
            .unwrap()
            .combat
            .wit;
        assert_eq!(wit, 23, "Elven Oracle (class 29) effective WIT");
        let percent = l2_c4_rules_core::calc_resurrect_restore_pct(60.0, wit);
        assert!(
            (percent - 69.6).abs() < 1e-9,
            "power 60 / WIT 23 recovery must be 69.6%, got {percent}"
        );
        let land_out =
            kill_and_cast_resurrect(&world_data, &store, &mut state, victim_id, caster_conn, 1016);
        let snap = state.hot_world.get_entity(victim_id as u32).unwrap();
        assert_ne!(snap.flags & FLAG_ALIVE, 0, "victim must be revived");
        let expected_hp = (f64::from(snap.max_hp) * 0.7).round();
        assert!(
            (f64::from(snap.hp) - expected_hp).abs() <= 0.001,
            "revive HP must be 70% max HP"
        );
        drop(state);

        let restored = expected_restored_exp(2_038, percent);
        assert_eq!(restored, 1_418, "2038 * 69.6% rounds to 1418");
        let expected_total = 55_000i64.min(55_000 - 2_038 + restored);
        assert_eq!(expected_total, 54_380);
        let row = store
            .lock()
            .unwrap()
            .fetch_character_death_experience(victim_id)
            .unwrap()
            .expect("death row");
        assert!(!row.pending_restoration);
        assert_eq!(row.resolution_reason, "resurrection");
        let ch = store.lock().unwrap().character_by_id(victim_id).unwrap();
        assert_eq!((ch.level, ch.exp), (10, 54_380));
        let pkt_bodies = bodies(&land_out);
        let ops: Vec<u8> = pkt_bodies.iter().map(|b| b[0]).collect();
        assert!(ops.contains(&0x07), "Revive packet after 1016 landing: {ops:?}");
        assert!(
            pkt_bodies.iter().any(|b| {
                b[0] == 0x2d
                    && b.len() >= 9
                    && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == victim_id as i32
                    && i32::from_le_bytes([b[5], b[6], b[7], b[8]]) == 9
            }),
            "SocialAction 9 stand-up: {ops:?}"
        );
        assert!(ops.contains(&0x04), "UserInfo refresh with restored EXP: {ops:?}");
    }

    #[test]
    fn resurrection_skill_1016_shillien_oracle_scales_restore_by_wit() {
        let (_temp, runtime, _victim_conn, victim_id, caster_conn, _caster_id) =
            setup_real_cast_runtime(42, 9);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        let wit = state
            .sessions
            .get(&caster_conn)
            .unwrap()
            .actor
            .as_ref()
            .unwrap()
            .combat
            .wit;
        assert_eq!(wit, 19, "Shillien Oracle (class 42) effective WIT");
        let percent = l2_c4_rules_core::calc_resurrect_restore_pct(70.0, wit);
        let expected_pct = 70.0 * l2_c4_rules_core::base_stat_mod(l2_c4_rules_core::STAT_WIT, wit);
        assert!(
            (percent - expected_pct).abs() < 1e-9,
            "power 70 / WIT 19 must scale by WIT below base recovery ({expected_pct}), got {percent}"
        );
        let _ = kill_and_cast_resurrect(&world_data, &store, &mut state, victim_id, caster_conn, 1016);
        drop(state);

        let restored = expected_restored_exp(2_038, percent);
        assert_eq!(restored, 1_355, "2038 * 66.5% rounds to 1355");
        let expected_total = 55_000i64.min(55_000 - 2_038 + restored);
        assert_eq!(expected_total, 54_317);
        let ch = store.lock().unwrap().character_by_id(victim_id).unwrap();
        assert_eq!((ch.level, ch.exp), (10, 54_317));
        let row = store
            .lock()
            .unwrap()
            .fetch_character_death_experience(victim_id)
            .unwrap()
            .expect("death row");
        assert!(!row.pending_restoration);
        assert_eq!(row.resolution_reason, "resurrection");
    }

    #[test]
    fn resurrection_skill_1016_uses_effective_wit_from_buff() {
        let (_temp, runtime, _victim_conn, victim_id, caster_conn, _caster_id) =
            setup_real_cast_runtime(29, 7);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        {
            let session = state.sessions.get_mut(&caster_conn).unwrap();
            session.effects.push(super::super::effects::ActiveEffect {
                key: "test_wit_buff".to_string(),
                id: 9_001,
                level: 1,
                name: "Test WIT buff".to_string(),
                kind: l2_hot_combat_core::EffectKind::Buff,
                category: "buff".to_string(),
                stack_family: None,
                stack_order: 0.0,
                dispellable: true,
                toggle: false,
                stats: vec![("WIT".to_string(), 4.0)],
                conditional_stats: Vec::new(),
                bool_stats: Vec::new(),
                dot: None,
                hot: None,
                mana_dot: None,
                mana_hot: None,
                source_id: 0,
                source_playable: false,
                expires_at_ms: None,
                sequence: 1,
            });
        }
        let mut refresh_out = Vec::new();
        let _ = super::super::items::refresh_actor_equipment_and_stats(
            &world_data,
            &store,
            &mut state,
            caster_conn,
            false,
            false,
            false,
            &mut refresh_out,
        );
        let wit = state
            .sessions
            .get(&caster_conn)
            .unwrap()
            .actor
            .as_ref()
            .unwrap()
            .combat
            .wit;
        assert_eq!(wit, 27, "WIT buff must update effective caster WIT (23 + 4)");
        let percent = l2_c4_rules_core::calc_resurrect_restore_pct(60.0, wit);
        assert!(
            (percent - 80.0).abs() < 1e-9,
            "power 60 / WIT 27 is capped at base+20 = 80%, got {percent}"
        );
        let _ = kill_and_cast_resurrect(&world_data, &store, &mut state, victim_id, caster_conn, 1016);
        drop(state);

        let restored = expected_restored_exp(2_038, percent);
        assert_eq!(restored, 1_630, "2038 * 80% rounds to 1630");
        let expected_total = 55_000i64.min(55_000 - 2_038 + restored);
        assert_eq!(expected_total, 54_592);
        let ch = store.lock().unwrap().character_by_id(victim_id).unwrap();
        assert_eq!((ch.level, ch.exp), (10, 54_592));
    }

    #[test]
    fn pet_resurrection_on_player_corpse_is_rejected() {
        let (_temp, runtime, _victim_conn, victim_id, caster_conn, _caster_id) =
            setup_real_cast_runtime(29, 2);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        {
            let caster = state.sessions.get_mut(&caster_conn).unwrap();
            caster.known_skills.insert(2179, (1, false));
        }
        let t0 = state.wall_clock.now_ms() + 10;
        let mut death_out = Vec::new();
        let dealt = super::super::combat::apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            1_000_000,
            victim_id as u32,
            9999,
            t0,
            &mut death_out,
        );
        assert!(dealt > 0);
        for skill_id in [2179] {
            let mut out = Vec::new();
            super::super::skills::handle_skill_use_request(
                &world_data,
                &store,
                &mut state,
                caster_conn,
                skill_id,
                false,
                &mut out,
            );
            let pkts = bodies(&out);
            assert!(
                pkts.iter().any(|p| p[0] == 0x25),
                "rejected resurrect {skill_id} on player corpse must emit ActionFailed: {pkts:?}"
            );
            assert!(
                state
                    .sessions
                    .get(&caster_conn)
                    .unwrap()
                    .combat
                    .active_cast
                    .is_none(),
                "pet resurrect {skill_id} on player corpse must not start a cast"
            );
            assert_eq!(
                state.hot_world.get_entity(victim_id as u32).unwrap().flags & FLAG_ALIVE,
                0,
                "victim must stay dead after rejected {skill_id}"
            );
        }
        drop(state);
        let row = store
            .lock()
            .unwrap()
            .fetch_character_death_experience(victim_id)
            .unwrap()
            .expect("death row");
        assert!(
            row.pending_restoration,
            "rejected resurrect must not consume the death entitlement"
        );
    }

    #[test]
    fn overhit_skill_kill_through_request_emits_361_and_bonus_exp() {
        let world_data = real_world();
        let temp = LocalTempDir::new("overhit_req");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let (player_id, player_view) = spawn_real_player(
            &world_data,
            &store,
            &mut hot_world,
            &mut aoi_grid,
            "headless_1",
            "OverhitHero",
            0,
            1,
            0,
            -71338.0,
            258271.0,
            Some(1), // Short Sword (no-grade) satisfies Power Strike's sword requirement
        );
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.username = Some("headless_1".to_string());
        session.selected_char_id = Some(player_id);
        session.actor = Some(player_view);
        session.known_skills.insert(3, (1, false));
        // Physical damage skill 4124 (NPC Spear Attack template) has no OverHit
        // flag and no active-skill requirements, making it a clean negative control.
        session.known_skills.insert(4124, (1, false));
        let mut sessions = HashMap::new();
        sessions.insert(1u64, session);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(player_id, 1u64);
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid,
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let mut gremlin_base = (**world_data
            .npc_templates
            .get(&5198)
            .expect("Gremlin template"))
        .clone();
        // Zero defenses keep the deterministic 1-HP overkill independent of
        // unarmed level-1 attack spread (physical skills do not roll to miss).
        gremlin_base.p_def = 0.0;
        gremlin_base.m_def = 0.0;
        let gremlin_template = Arc::new(gremlin_base);
        let spawn_gremlin = |state: &mut WorldState| -> u32 {
            let id = state.npc_world.allocate_id();
            state.npc_world.npcs.insert(
                id,
                NpcInstance {
                    id,
                    template: Arc::clone(&gremlin_template),
                    blueprint: None,
                    head: 0,
                    dead: false,
                    state_run: false,
                    state_attack: false,
                    show_summon_animation: false,
                    combat: None,
                    spoil: None,
                sown: None,
                    home_x: 0,
                    home_y: 0,
                    home_z: 0,
                },
            );
            state
                .hot_world
                .upsert_entity(EntitySpec {
                    entity_id: id,
                    flags: FLAG_ALIVE,
                    hp: 1.0,
                    max_hp: 1.0,
                    mp: 44.0,
                    max_mp: 44.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    hp_regen: 0.0,
                    mp_regen: 0.0,
                    cp_regen: 0.0,
                    x: -71338.0,
                    y: 258271.0,
                    z: -3104.0,
                    move_speed: 0.0,
                    aggro_radius: 0.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                })
                .unwrap();
            state.aoi_grid.upsert(id, -71338.0, 258271.0);
            id
        };
        let cast_and_land = |state: &mut WorldState, skill_id: i32| -> Vec<OutboundCmd> {
            let npc_id = spawn_gremlin(state);
            {
                let session = state.sessions.get_mut(&1).unwrap();
                session.known_npcs.insert(npc_id);
                session.target_id = Some(npc_id as i32);
            }
            let mut out = Vec::new();
            super::super::skills::handle_skill_use_request(
                &world_data,
                &store,
                state,
                1,
                skill_id,
                false,
                &mut out,
            );
            let cast = state
                .sessions
                .get(&1)
                .and_then(|session| session.combat.active_cast)
                .expect("real request must start the skill cast");
            let land = cast.land_at_ms;
            let mut land_out = Vec::new();
            super::super::combat::tick_combat(
                &world_data,
                &store,
                state,
                land.saturating_add(10),
                &mut land_out,
            );
            // A landed damage cast remains active until its cool time elapses;
            // advance one more tick so the next request is not queued behind it.
            if let Some(cool_end) = state
                .sessions
                .get(&1)
                .and_then(|session| session.combat.active_cast)
                .map(|cast| cast.cool_end_ms)
            {
                super::super::combat::tick_combat(
                    &world_data,
                    &store,
                    state,
                    cool_end.saturating_add(10),
                    &mut land_out,
                );
            }
            assert!(
                state.npc_world.npcs.get(&npc_id).unwrap().dead,
                "Gremlin must die; npc_id={npc_id} hp={:?} ops={:?}",
                state.hot_world.get_entity(npc_id).map(|s| s.hp),
                bodies(&land_out).iter().map(|b| b[0]).collect::<Vec<_>>()
            );
            land_out
        };

        // Positive: Power Strike (skill 3) has overHit; Gremlin max HP 1 so the
        // kill is an overkill capped at ratio 0.25: 29 + round(29*0.25)=7 => 36 EXP / 2 SP.
        let land_out = cast_and_land(&mut state, 3);
        let texts = console_texts(&land_out);
        assert!(
            texts.contains(&(361, vec![])),
            "overhit kill must emit SystemMessage 361: {texts:?}"
        );
        assert_eq!(
            texts.iter().find(|(id, _)| *id == 95).map(|(_, p)| p.clone()),
            Some(vec![36, 2]),
            "overhit EXP bonus applies before rates (36/2)"
        );
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(player_id).unwrap();
            assert_eq!((ch.level, ch.exp, ch.sp), (1, 36, 2));
        }
        assert!(state.npc_world.overhit_context.is_empty());

        // Negative control: physical damage skill 4124 has no overHit flag; the
        // same 1-HP target yields base 29/2 only and no SystemMessage 361.
        let land_out = cast_and_land(&mut state, 4124);
        let texts = console_texts(&land_out);
        assert!(!texts.iter().any(|(id, _)| *id == 361));
        assert_eq!(
            texts.iter().find(|(id, _)| *id == 95).map(|(_, p)| p.clone()),
            Some(vec![29, 2]),
            "non-overhit kill gives base EXP only"
        );
        let st = store.lock().unwrap();
        let ch = st.character_by_id(player_id).unwrap();
        assert_eq!((ch.level, ch.exp, ch.sp), (1, 65, 4));
    }

    #[test]
    fn siege_participant_death_is_exempt_and_skips_pk_drop() {
        let (_temp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 240, 6, false);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        set_actor_clan(&mut state, conn_id, 100);
        move_into_gludio_battlefield(&mut state, char_id as u32);
        activate_gludio_siege(&mut state, vec![(100, "attacker")]);
        let killer_id =
            add_other_player(&runtime, &mut state, 2, "headless_2", "KillerHero", 10, 200);
        add_char_items(
            &store,
            char_id,
            &[
                (1060, "Lesser Healing Potion", 2, true),
                (1835, "Soulshot: No Grade", 1, true),
            ],
        );
        state.sim.config.general.pk_death_drop_chance = 1.0;
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(42_424);
        let now_ms = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let outcome = on_player_died(
            &world_data,
            &store,
            &mut state,
            conn_id,
            char_id as u32,
            killer_id as u32,
            now_ms,
            &mut out,
        )
        .expect("death outcome");
        assert!(
            !outcome.eligible,
            "active siege participant death must be exempt: {outcome:?}"
        );
        assert_eq!(outcome.reason, "siege_participant");
        assert_eq!(outcome.exp_lost, 0);
        assert_eq!(outcome.exp_after, 55_000);
        assert_eq!(
            state.ground_items.len(),
            0,
            "Die.js skips PkDeathDrop.drop in an active siege"
        );
        let st = store.lock().unwrap();
        let ch = st.character_by_id(char_id).unwrap();
        assert_eq!((ch.level, ch.exp, ch.karma), (10, 55_000, 240));
        assert!(ch.items.iter().any(|item| item.self_id == 1060), "bag item must stay");
        assert!(ch.items.iter().any(|item| item.self_id == 1835), "bag item must stay");
        let row = st.fetch_character_death_experience(char_id).unwrap();
        assert!(
            row.is_none() || !row.unwrap().pending_restoration,
            "exempt death keeps no pending entitlement"
        );
    }

    #[test]
    fn non_siege_pk_death_drop_and_penalty_still_apply() {
        use l2_cold_world_core::pk_drop::{roll_pk_drop_plan_for_karma, PkDropCandidate};
        use l2_cold_world_core::rng::FnRng;
        let (_temp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 240, 6, false);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        let killer_id =
            add_other_player(&runtime, &mut state, 2, "headless_2", "KillerHero", 10, 0);
        add_char_items(
            &store,
            char_id,
            &[
                (1060, "Lesser Healing Potion", 2, true),
                (1835, "Soulshot: No Grade", 1, true),
            ],
        );
        state.sim.config.general.pk_death_drop_chance = 1.0;
        let candidates = [
            PkDropCandidate { equipped: false, is_weapon: false },
            PkDropCandidate { equipped: false, is_weapon: false },
        ];
        // Pick the first deterministic seed that drops at least one item at karma=240 (1% bag rate).
        let (seed, expected) = (1u64..10_000)
            .find_map(|s| {
                let mut probe = l2_hot_combat_core::CombatRng::new(s);
                let mut rng = FnRng(|| probe.next_f64());
                let picks = roll_pk_drop_plan_for_karma(&candidates, 240, false, 1.0, &mut rng);
                (!picks.is_empty()).then_some((s, picks))
            })
            .expect("find seed dropping at karma=240");
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
        let now_ms = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let outcome = on_player_died(
            &world_data,
            &store,
            &mut state,
            conn_id,
            char_id as u32,
            killer_id as u32,
            now_ms,
            &mut out,
        )
        .expect("death outcome");
        assert!(outcome.eligible);
        assert_eq!(outcome.exp_lost, 2_038);
        assert_eq!(state.ground_items.len(), expected.len());
        let st = store.lock().unwrap();
        let ch = st.character_by_id(char_id).unwrap();
        // lv 10: floor((2038 / 2.285526643) / 15.0) = 59
        assert_eq!((ch.level, ch.exp, ch.karma), (10, 55_000 - 2_038, 240 - 59));
        for (i, self_id) in [1060u32, 1835].into_iter().enumerate() {
            let present = ch.items.iter().any(|item| item.self_id == self_id);
            assert_eq!(present, !expected.contains(&i), "item {self_id} drop state");
        }
    }

    #[test]
    fn clan_war_declare_and_withdraw_runtime_gates() {
        let (_temp, runtime, conn_id, leader_a) = setup_runtime(40, 0, 0, 0, false);
        let mut state = runtime.state.lock().unwrap();
        let (clan_a, clan_b, leader_b) = {
            let mut st = runtime.store.lock().unwrap();
            let leader_b = st
                .create_bot_character("bot_wb_0", "LeaderB", 0, 0, 0, 40, (0, 0, 0), 100.0, 100.0, 100.0, 100.0)
                .unwrap();
            let clan_a = st.create_clan("AlphaClan", leader_a).unwrap();
            let clan_b = st.create_clan("BetaClan", leader_b).unwrap();
            st.set_clan_level(clan_a.id, 3).unwrap();
            st.set_clan_level(clan_b.id, 3).unwrap();
            (clan_a, clan_b, leader_b)
        };
        let sess = state.sessions.get_mut(&conn_id).unwrap();
        sess.actor.as_mut().unwrap().clan_id = clan_a.id;
        sess.actor.as_mut().unwrap().clan_privileges = 0;

        // 1. No privilege -> refused (no DB row, ActionFailed emitted).
        let mut out = Vec::new();
        runtime.on_clan_war_declare(&mut state, conn_id, Some("BetaClan"), &mut out);
        assert!(state.sim.player_clan_wars.is_empty());
        let expected_af_len = 2 + l2_c4_protocol::game_responses::encode_action_failed().len();
        assert!(out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(_, bytes) if bytes.get(2) == Some(&0x25) && bytes.len() == expected_af_len)));
        assert!(out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(_, bytes) if bytes.get(2) == Some(&0x4a) && bytes.len() >= 11 && i32::from_le_bytes([bytes[7], bytes[8], bytes[9], bytes[10]]) == 10)));

        // Grant CLAN_PRIV_CL_CLAN_WAR (1024).
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().clan_privileges =
            l2_clan_core::lifecycle::CLAN_PRIV_CL_CLAN_WAR;

        // 2. Own clan -> refused.
        out.clear();
        runtime.on_clan_war_declare(&mut state, conn_id, Some("AlphaClan"), &mut out);
        assert!(state.sim.player_clan_wars.is_empty());

        // 3. Clan members < 15 -> refused.
        out.clear();
        runtime.on_clan_war_declare(&mut state, conn_id, Some("BetaClan"), &mut out);
        assert!(state.sim.player_clan_wars.is_empty());

        // Populate clan_a to 15 members and clan_b to 15 members.
        {
            let mut st = runtime.store.lock().unwrap();
            for i in 1..15 {
                let m = st
                    .create_bot_character(&format!("bot_wa_{i}"), &format!("MemA{i}"), 0, 0, 0, 20, (0, 0, 0), 100.0, 100.0, 100.0, 100.0)
                    .unwrap();
                st.add_clan_member(m, clan_a.id, 0).unwrap();
            }
            for i in 1..15 {
                let m = st
                    .create_bot_character(&format!("bot_wb_{i}"), &format!("MemB{i}"), 0, 0, 0, 20, (0, 0, 0), 100.0, 100.0, 100.0, 100.0)
                    .unwrap();
                st.add_clan_member(m, clan_b.id, 0).unwrap();
            }
        }

        // 4. Clan level < 3 -> refused.
        runtime.store.lock().unwrap().set_clan_level(clan_a.id, 2).unwrap();
        out.clear();
        runtime.on_clan_war_declare(&mut state, conn_id, Some("BetaClan"), &mut out);
        assert!(state.sim.player_clan_wars.is_empty());
        runtime.store.lock().unwrap().set_clan_level(clan_a.id, 3).unwrap();

        // 5. Valid declare -> persisted + cached.
        out.clear();
        runtime.on_clan_war_declare(&mut state, conn_id, Some("betaclan"), &mut out);
        assert!(state.sim.player_clan_wars.contains(&(clan_a.id, clan_b.id)));
        assert!(runtime.store.lock().unwrap().has_clan_war(clan_a.id, clan_b.id).unwrap());

        // 6. Duplicate declare -> refused (stays size 1).
        out.clear();
        runtime.on_clan_war_declare(&mut state, conn_id, Some("BetaClan"), &mut out);
        assert_eq!(state.sim.player_clan_wars.len(), 1);
        assert!(out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(_, bytes) if bytes.get(2) == Some(&0x25) && bytes.len() == expected_af_len)));

        // 7. Withdraw without privilege -> refused.
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().clan_privileges = 0;
        out.clear();
        runtime.on_clan_war_withdraw(&mut state, conn_id, Some("BetaClan"), &mut out);
        assert!(state.sim.player_clan_wars.contains(&(clan_a.id, clan_b.id)));

        // 8. Withdraw with privilege -> removes from DB + cache; repeat refused.
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().clan_privileges =
            l2_clan_core::lifecycle::CLAN_PRIV_CL_CLAN_WAR;
        out.clear();
        runtime.on_clan_war_withdraw(&mut state, conn_id, Some("BetaClan"), &mut out);
        assert!(state.sim.player_clan_wars.is_empty());
        assert!(!runtime.store.lock().unwrap().has_clan_war(clan_a.id, clan_b.id).unwrap());
        out.clear();
        runtime.on_clan_war_withdraw(&mut state, conn_id, Some("BetaClan"), &mut out);
        assert!(out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(_, bytes) if bytes.get(2) == Some(&0x25) && bytes.len() == expected_af_len)));

        // 9. Reply exemption: clan_c (already attacking clan_a) can be answered even with < 15 members in clan_c.
        {
            let mut st = runtime.store.lock().unwrap();
            let leader_c = st
                .create_bot_character("bot_wc_0", "LeaderC", 0, 0, 0, 40, (0, 0, 0), 100.0, 100.0, 100.0, 100.0)
                .unwrap();
            let clan_c = st.create_clan("TinyTarget", leader_c).unwrap();
            st.set_clan_level(clan_c.id, 3).unwrap();
            st.declare_clan_war(clan_c.id, clan_a.id, 999).unwrap();
            state.sim.player_clan_wars.insert((clan_c.id, clan_a.id));
            drop(st);
            let _ = leader_b;
            out.clear();
            runtime.on_clan_war_declare(&mut state, conn_id, Some("TinyTarget"), &mut out);
            assert!(state.sim.player_clan_wars.contains(&(clan_a.id, clan_c.id)));
            assert!(runtime.store.lock().unwrap().has_clan_war(clan_a.id, clan_c.id).unwrap());
        }
    }

    #[test]
    fn player_clan_war_both_directions_quarter_death_exp() {
        let (_temp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 0, 0, false);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        set_actor_clan(&mut state, conn_id, 100);
        let killer_id =
            add_other_player(&runtime, &mut state, 2, "headless_2", "KillerHero", 10, 200);
        // Outgoing war in WorldSim.player_clan_wars quarters the loss (no SimClan needed).
        state.sim.player_clan_wars.insert((200, 100));
        let now_ms = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let outcome = on_player_died(
            &world_data,
            &store,
            &mut state,
            conn_id,
            char_id as u32,
            killer_id as u32,
            now_ms,
            &mut out,
        )
        .expect("death outcome");
        assert!(outcome.eligible);
        assert_eq!(outcome.exp_lost, 509);
        let st = store.lock().unwrap();
        let row = st.fetch_character_death_experience(char_id).unwrap().unwrap();
        assert!(row.death_context.contains("\"clanWar\":true"));
        drop(st);

        // Incoming-only one-sided war also quarters death EXP in C4.
        let (_temp2, runtime2, conn_id2, char_id2) = setup_runtime(10, 55_000, 0, 0, false);
        let wd2 = Arc::clone(&runtime2.world_data);
        let st2 = Arc::clone(&runtime2.store);
        let mut state2 = runtime2.state.lock().unwrap();
        set_actor_clan(&mut state2, conn_id2, 100);
        let killer_id2 =
            add_other_player(&runtime2, &mut state2, 2, "headless_2", "KillerHero", 10, 200);
        state2.sim.player_clan_wars.insert((100, 200));
        let now2 = state2.wall_clock.now_ms() + 10;
        let mut out2 = Vec::new();
        let outcome2 = on_player_died(
            &wd2,
            &st2,
            &mut state2,
            conn_id2,
            char_id2 as u32,
            killer_id2 as u32,
            now2,
            &mut out2,
        )
        .expect("incoming death outcome");
        assert_eq!(outcome2.exp_lost, 509);
        let st2_locked = st2.lock().unwrap();
        let row2 = st2_locked
            .fetch_character_death_experience(char_id2)
            .unwrap()
            .unwrap();
        assert!(row2.death_context.contains("\"clanWar\":true"));
        drop(st2_locked);
        drop(state2);

        // Negative control: neutral playable killer keeps full death EXP loss.
        let (_temp3, runtime3, conn_id3, char_id3) = setup_runtime(10, 55_000, 0, 0, false);
        let wd3 = Arc::clone(&runtime3.world_data);
        let st3 = Arc::clone(&runtime3.store);
        let mut state3 = runtime3.state.lock().unwrap();
        set_actor_clan(&mut state3, conn_id3, 100);
        let killer_id3 =
            add_other_player(&runtime3, &mut state3, 2, "headless_2", "NeutralHero", 10, 200);
        let now3 = state3.wall_clock.now_ms() + 10;
        let mut out3 = Vec::new();
        let outcome3 = on_player_died(
            &wd3, &st3, &mut state3, conn_id3, char_id3 as u32, killer_id3 as u32, now3, &mut out3,
        )
        .expect("neutral death outcome");
        assert_eq!(outcome3.exp_lost, 2_038);
        let row3 = st3.lock().unwrap().fetch_character_death_experience(char_id3).unwrap().unwrap();
        assert!(row3.death_context.contains("\"clanWar\":false"));
    }

    #[test]
    fn broadcast_relation_changed_emits_clan_war_bits_and_auto_attackable() {
        let (_temp, runtime, conn_target, target_id) = setup_runtime(40, 0, 0, 0, false);
        let mut state = runtime.state.lock().unwrap();
        set_actor_clan(&mut state, conn_target, 100);
        let viewer_id = add_other_player(&runtime, &mut state, 2, "headless_2", "ViewerHero", 40, 200);
        state
            .sessions
            .get_mut(&conn_target)
            .unwrap()
            .known_actors
            .insert(viewer_id);
        let decode_relation = |out: &[OutboundCmd]| -> (i32, i32) {
            out.iter()
                .find_map(|cmd| match cmd {
                    OutboundCmd::Send(2, bytes) if bytes.get(2) == Some(&0xce) && bytes.len() >= 15 => {
                        let rel = i32::from_le_bytes([bytes[7], bytes[8], bytes[9], bytes[10]]);
                        let aa = i32::from_le_bytes([bytes[11], bytes[12], bytes[13], bytes[14]]);
                        Some((rel, aa))
                    }
                    _ => None,
                })
                .expect("RelationChanged packet to viewer")
        };

        // Incoming-only (target 100 -> viewer 200): no war bits, not auto-attackable.
        state.sim.player_clan_wars.insert((100, 200));
        let mut out = Vec::new();
        super::super::clan::broadcast_relation_changed_for(&mut state, conn_target, 100, Some(target_id), &mut out);
        let (rel_in, aa_in) = decode_relation(&out);
        assert_eq!(rel_in & 0x18000, 0);
        assert_eq!(aa_in, 0);

        // One-way outgoing (viewer 200 -> target 100): 0x10000 and auto_attackable=1.
        state.sim.player_clan_wars.clear();
        state.sim.player_clan_wars.insert((200, 100));
        out.clear();
        super::super::clan::broadcast_relation_changed_for(&mut state, conn_target, 100, Some(target_id), &mut out);
        let (rel_out, aa_out) = decode_relation(&out);
        assert_eq!(rel_out & 0x18000, 0x10000);
        assert_eq!(aa_out, 1);

        // Mutual war (both directions): 0x18000 and auto_attackable=1.
        state.sim.player_clan_wars.insert((100, 200));
        out.clear();
        super::super::clan::broadcast_relation_changed_for(&mut state, conn_target, 100, Some(target_id), &mut out);
        let (rel_mut, aa_mut) = decode_relation(&out);
        assert_eq!(rel_mut & 0x18000, 0x18000);
        assert_eq!(aa_mut, 1);
    }

    #[test]
    fn outgoing_clan_war_quarters_death_exp() {
        let (_temp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 0, 0, false);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        set_actor_clan(&mut state, conn_id, 100);
        let killer_id =
            add_other_player(&runtime, &mut state, 2, "headless_2", "KillerHero", 10, 200);
        add_sim_clan(&mut state, 200, killer_id, vec![100]);
        let now_ms = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let outcome = on_player_died(
            &world_data,
            &store,
            &mut state,
            conn_id,
            char_id as u32,
            killer_id as u32,
            now_ms,
            &mut out,
        )
        .expect("death outcome");
        assert!(outcome.eligible);
        assert_eq!(
            outcome.exp_lost, 509,
            "outgoing clan war quarters the level-10 loss 2038 -> 509"
        );
        let st = store.lock().unwrap();
        let ch = st.character_by_id(char_id).unwrap();
        assert_eq!((ch.level, ch.exp), (10, 55_000 - 509));
        let row = st
            .fetch_character_death_experience(char_id)
            .unwrap()
            .expect("pending row");
        assert!(row.pending_restoration);
        assert!(
            row.death_context.contains("\"clanWar\":true"),
            "clanWar must be persisted: {}",
            row.death_context
        );
        assert!(
            row.death_context.contains("\"killerPlayable\":true"),
            "killerPlayable must be persisted: {}",
            row.death_context
        );
    }

    #[test]
    fn incoming_only_clan_war_quarters_death_exp() {
        let (_temp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 0, 0, false);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        set_actor_clan(&mut state, conn_id, 100);
        let killer_id =
            add_other_player(&runtime, &mut state, 2, "headless_2", "KillerHero", 10, 200);
        // One-sided war (victim's clan declared on killer's clan): C4Spec/Proofs/Clan.lean
        // and death-context-derivation.json ("incoming-only-clan-war") quarter loss either way.
        add_sim_clan(&mut state, 100, char_id, vec![200]);
        let now_ms = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let outcome = on_player_died(
            &world_data,
            &store,
            &mut state,
            conn_id,
            char_id as u32,
            killer_id as u32,
            now_ms,
            &mut out,
        )
        .expect("death outcome");
        assert!(outcome.eligible);
        assert_eq!(outcome.exp_lost, 509, "incoming-only war quarters death EXP 2038 -> 509");
        let st = store.lock().unwrap();
        let row = st
            .fetch_character_death_experience(char_id)
            .unwrap()
            .expect("pending row");
        assert!(
            row.death_context.contains("\"clanWar\":true"),
            "incoming-only war must set clanWar: {}",
            row.death_context
        );
        assert!(
            row.death_context.contains("\"killerPlayable\":true"),
            "{}",
            row.death_context
        );
    }

    #[test]
    fn summon_owner_resolves_for_siege_participant_exemption() {
        let (_temp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 0, 0, false);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        set_actor_clan(&mut state, conn_id, 100);
        move_into_gludio_battlefield(&mut state, char_id as u32);
        activate_gludio_siege(&mut state, vec![(100, "attacker")]);
        let owner_id =
            add_other_player(&runtime, &mut state, 2, "headless_2", "OwnerHero", 10, 200);
        let summon_id = add_summon_owned_by(&mut state, owner_id);
        let now_ms = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let outcome = on_player_died(
            &world_data,
            &store,
            &mut state,
            conn_id,
            char_id as u32,
            summon_id,
            now_ms,
            &mut out,
        )
        .expect("death outcome");
        assert!(
            !outcome.eligible,
            "a summon owner is playable; siege participant must be exempt: {outcome:?}"
        );
        assert_eq!(outcome.reason, "siege_participant");
        assert_eq!(outcome.exp_lost, 0);
    }

    #[test]
    fn summon_owner_resolves_for_clan_war_quartering() {
        let (_temp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 0, 0, false);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        set_actor_clan(&mut state, conn_id, 100);
        let owner_id =
            add_other_player(&runtime, &mut state, 2, "headless_2", "OwnerHero", 10, 200);
        add_sim_clan(&mut state, 200, owner_id, vec![100]);
        let summon_id = add_summon_owned_by(&mut state, owner_id);
        let now_ms = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let outcome = on_player_died(
            &world_data,
            &store,
            &mut state,
            conn_id,
            char_id as u32,
            summon_id,
            now_ms,
            &mut out,
        )
        .expect("death outcome");
        assert!(outcome.eligible);
        assert_eq!(
            outcome.exp_lost, 509,
            "owner-resolved clan war must quarter the level-10 loss"
        );
        let st = store.lock().unwrap();
        let row = st
            .fetch_character_death_experience(char_id)
            .unwrap()
            .expect("pending row");
        assert!(
            row.death_context.contains("\"killerPlayable\":true"),
            "{}",
            row.death_context
        );
        assert!(
            row.death_context.contains("\"clanWar\":true"),
            "{}",
            row.death_context
        );
    }

    #[test]
    fn no_killer_death_in_active_siege_is_penalized_but_pk_drop_is_skipped() {
        let (_temp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 240, 6, false);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        set_actor_clan(&mut state, conn_id, 100);
        move_into_gludio_battlefield(&mut state, char_id as u32);
        activate_gludio_siege(&mut state, vec![(100, "attacker")]);
        add_char_items(
            &store,
            char_id,
            &[
                (1060, "Lesser Healing Potion", 2, true),
                (1835, "Soulshot: No Grade", 1, true),
            ],
        );
        state.sim.config.general.pk_death_drop_chance = 1.0;
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(42_424);
        let now_ms = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        // Attacker id 0: a lethal/trap/fall-style death with no killer.
        let outcome = on_player_died(
            &world_data,
            &store,
            &mut state,
            conn_id,
            char_id as u32,
            0,
            now_ms,
            &mut out,
        )
        .expect("death outcome");
        assert!(outcome.eligible, "no-killer death is not a siege-participant exemption");
        assert_eq!(outcome.exp_lost, 2_038);
        assert_eq!(
            state.ground_items.len(),
            0,
            "active siege still skips the PK item drop"
        );
        let st = store.lock().unwrap();
        let ch = st.character_by_id(char_id).unwrap();
        assert!(ch.items.iter().any(|item| item.self_id == 1060), "item must not drop");
        let row = st
            .fetch_character_death_experience(char_id)
            .unwrap()
            .expect("pending row");
        assert!(
            row.death_context.contains("\"killerPlayable\":false"),
            "{}",
            row.death_context
        );
        assert!(
            row.death_context.contains("\"siegeZone\":true"),
            "{}",
            row.death_context
        );
        assert!(
            row.death_context.contains("\"siegeParticipant\":true"),
            "{}",
            row.death_context
        );
    }

    #[test]
    fn death_karma_wash_applies_on_non_pvp_death() {
        let (_temp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 500, 0, false);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        let now_ms = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let outcome = on_player_died(
            &world_data,
            &store,
            &mut state,
            conn_id,
            char_id as u32,
            0,
            now_ms,
            &mut out,
        )
        .expect("death outcome");
        assert!(outcome.eligible);
        assert_eq!(outcome.exp_lost, 2_038);
        let st = store.lock().unwrap();
        let ch = st.character_by_id(char_id).unwrap();
        // lv 10: floor((2038 / 2.285526643) / 15.0) = 59
        assert_eq!(ch.karma, 500 - 59, "death EXP loss washes karma by C4 level table");
        let row = st
            .fetch_character_death_experience(char_id)
            .unwrap()
            .expect("pending row");
        assert!(
            row.death_context.contains("\"pvpZone\":false"),
            "{}",
            row.death_context
        );
    }

    fn add_test_items(store: &Arc<Mutex<WorldStore>>, char_id: i64, self_id: u32, amount: i64) {
        store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                crate::persistence::AddItemSpec {
                    self_id,
                    name: format!("test item {self_id}"),
                    amount,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
    }

    fn item_count(store: &Arc<Mutex<WorldStore>>, char_id: i64, self_id: u32) -> i64 {
        store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .filter(|item| item.self_id == self_id)
            .map(|item| item.amount)
            .sum()
    }

    fn learn_skills(state: &mut WorldState, conn_id: u64, skills: &[i32]) {
        let session = state.sessions.get_mut(&conn_id).unwrap();
        for skill_id in skills {
            session.known_skills.insert(*skill_id, (1, false));
        }
    }

    #[test]
    fn resurrection_scrolls_2014_2049_2062_use_raw_power_and_consume_scroll_items() {
        for (skill_id, item_id, expected_restored) in [
            (2014, 737u32, 0i64),
            (2049, 3936, 2_038),
            (2062, 3959, 2_038),
        ] {
            let (_temp, runtime, _victim_conn, victim_id, caster_conn, caster_id) =
                setup_real_cast_runtime(29, 7);
            let world_data = Arc::clone(&runtime.world_data);
            let store = Arc::clone(&runtime.store);
            let mut state = runtime.state.lock().unwrap();
            learn_skills(&mut state, caster_conn, &[skill_id]);
            add_test_items(&store, caster_id, item_id, 2);
            let land_out = kill_and_cast_resurrect(
                &world_data,
                &store,
                &mut state,
                victim_id,
                caster_conn,
                skill_id,
            );
            let snap = state.hot_world.get_entity(victim_id as u32).unwrap();
            assert_ne!(
                snap.flags & FLAG_ALIVE,
                0,
                "scroll {skill_id} must revive the victim"
            );
            let expected_hp = (f64::from(snap.max_hp) * 0.7).round();
            assert!(
                (f64::from(snap.hp) - expected_hp).abs() <= 0.001,
                "scroll {skill_id} must revive at 70% max HP"
            );
            drop(state);

            let ch = store.lock().unwrap().character_by_id(victim_id).unwrap();
            let expected_total = 55_000i64 - 2_038 + expected_restored;
            assert_eq!(
                (ch.level, ch.exp),
                (10, expected_total),
                "scroll {skill_id} raw power restore (0/100/100)"
            );
            let row = store
                .lock()
                .unwrap()
                .fetch_character_death_experience(victim_id)
                .unwrap()
                .expect("death row");
            assert!(!row.pending_restoration, "scroll {skill_id} consumes the entitlement");
            assert_eq!(row.resolution_reason, "resurrection");
            assert_eq!(
                item_count(&store, caster_id, item_id),
                1,
                "scroll {skill_id} must consume exactly one item {item_id}"
            );
            let ops: Vec<u8> = bodies(&land_out).iter().map(|b| b[0]).collect();
            assert!(ops.contains(&0x07), "Revive packet for scroll {skill_id}: {ops:?}");
            assert!(ops.contains(&0x04), "UserInfo refresh for scroll {skill_id}: {ops:?}");
        }
    }

    #[test]
    fn resurrection_scroll_requires_its_scroll_item() {
        let (_temp, runtime, _victim_conn, victim_id, caster_conn, _caster_id) =
            setup_real_cast_runtime(29, 7);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        learn_skills(&mut state, caster_conn, &[2049]);
        let t0 = state.wall_clock.now_ms() + 10;
        let mut death_out = Vec::new();
        let dealt = super::super::combat::apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            1_000_000,
            victim_id as u32,
            9999,
            t0,
            &mut death_out,
        );
        assert!(dealt > 0);
        let mut out = Vec::new();
        super::super::skills::handle_skill_use_request(
            &world_data,
            &store,
            &mut state,
            caster_conn,
            2049,
            false,
            &mut out,
        );
        let pkts = bodies(&out);
        assert!(
            pkts.iter().any(|b| b[0] == 0x25),
            "missing scroll 3936 must send ActionFailed: {pkts:?}"
        );
        assert!(
            state
                .sessions
                .get(&caster_conn)
                .unwrap()
                .combat
                .active_cast
                .is_none(),
            "a scroll cast without its reagent must not start"
        );
        assert_eq!(
            state.hot_world.get_entity(victim_id as u32).unwrap().flags & FLAG_ALIVE,
            0,
            "victim stays dead without the scroll"
        );
        drop(state);
        let row = store
            .lock()
            .unwrap()
            .fetch_character_death_experience(victim_id)
            .unwrap()
            .expect("death row");
        assert!(row.pending_restoration, "failed scroll must not consume the entitlement");
    }

    #[test]
    fn non_penalty_death_clears_stale_pending_entitlement() {
        let (_temp, runtime, conn_id, char_id) = setup_runtime(4, 500, 0, 0, true);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        // Seed a stale pending row (for example from an earlier death) and then
        // let the Lucky 194 non-penalized death clear it with its reason.
        store
            .lock()
            .unwrap()
            .apply_death_experience(&crate::persistence::DeathExperienceApplySpec {
                character_id: char_id,
                level: 4,
                exp_before_death: 500,
                exp_lost: 50,
                exp_after_death: 450,
                death_context: "{}".to_string(),
                penalty_applied_at: 1,
                sp: None,
                karma: None,
            })
            .unwrap();
        mark_dead(&mut state, char_id as u32);
        let mut out = Vec::new();
        let now_ms = state.wall_clock.now_ms();
        let outcome = on_player_died(
            &world_data,
            &store,
            &mut state,
            conn_id,
            char_id as u32,
            1_000_000,
            now_ms,
            &mut out,
        )
        .expect("death outcome");
        assert!(!outcome.eligible);
        assert_eq!(outcome.reason, "lucky");
        let row = store
            .lock()
            .unwrap()
            .fetch_character_death_experience(char_id)
            .unwrap()
            .expect("resolved row");
        assert!(!row.pending_restoration, "non-penalized death clears the stale pending row");
        assert_eq!(row.resolution_reason, "lucky");
    }

    #[test]
    fn resurrection_scroll_rejects_non_player_corpse_targets_without_consuming_reagent() {
        let (_temp, runtime, _victim_conn, _victim_id, caster_conn, caster_id) =
            setup_real_cast_runtime(29, 7);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        learn_skills(&mut state, caster_conn, &[2049]);
        add_test_items(&store, caster_id, 3936, 1);

        // 1) Dead NPC corpse target: a player resurrection scroll cannot revive it
        // and must be rejected before the cast starts (no reagent consumption).
        let npc_id = state.npc_world.allocate_id();
        let template = Arc::new(
            (**world_data
                .npc_templates
                .get(&5198)
                .expect("Gremlin template"))
                .clone(),
        );
        state.npc_world.npcs.insert(
            npc_id,
            NpcInstance {
                id: npc_id,
                template,
                blueprint: None,
                head: 0,
                dead: true,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: npc_id,
                flags: 0,
                hp: 0.0,
                max_hp: 1.0,
                mp: 0.0,
                max_mp: 0.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: -71338.0,
                y: 258271.0,
                z: -3104.0,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.aoi_grid.upsert(npc_id, -71338.0, 258271.0);
        {
            let caster = state.sessions.get_mut(&caster_conn).unwrap();
            caster.known_npcs.insert(npc_id);
            caster.target_id = Some(npc_id as i32);
        }
        let mut out = Vec::new();
        super::super::skills::handle_skill_use_request(
            &world_data,
            &store,
            &mut state,
            caster_conn,
            2049,
            false,
            &mut out,
        );
        let pkts = bodies(&out);
        assert!(
            pkts.iter().any(|b| b[0] == 0x25),
            "dead NPC corpse target must ActionFailed: {pkts:?}"
        );
        assert!(
            state
                .sessions
                .get(&caster_conn)
                .unwrap()
                .combat
                .active_cast
                .is_none(),
            "dead NPC corpse target must not start a resurrection cast"
        );
        assert_eq!(
            item_count(&store, caster_id, 3936),
            1,
            "dead-NPC rejection must not consume the scroll"
        );

        // 2) Dead actor with no player session (disconnected corpse / bot actor):
        // the scroll must not be spent on a no-op revive either.
        let ghost_id = 424_242u32;
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: ghost_id,
                flags: 0,
                hp: 0.0,
                max_hp: 100.0,
                mp: 0.0,
                max_mp: 0.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: -71338.0,
                y: 258271.0,
                z: -3104.0,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.aoi_grid.upsert(ghost_id, -71338.0, 258271.0);
        {
            let caster = state.sessions.get_mut(&caster_conn).unwrap();
            caster.known_actors.insert(i64::from(ghost_id));
            caster.target_id = Some(ghost_id as i32);
        }
        let mut out2 = Vec::new();
        super::super::skills::handle_skill_use_request(
            &world_data,
            &store,
            &mut state,
            caster_conn,
            2049,
            false,
            &mut out2,
        );
        let pkts2 = bodies(&out2);
        assert!(
            pkts2.iter().any(|b| b[0] == 0x25),
            "disconnected corpse target must ActionFailed: {pkts2:?}"
        );
        assert!(
            state
                .sessions
                .get(&caster_conn)
                .unwrap()
                .combat
                .active_cast
                .is_none(),
            "disconnected corpse target must not start a resurrection cast"
        );
        assert_eq!(
            item_count(&store, caster_id, 3936),
            1,
            "disconnected-corpse rejection must not consume the scroll"
        );
    }

    #[test]
    fn giran_arena_death_suppresses_exp_penalty_and_outside_penalizes() {
        // Positive control: death inside Giran Arena bounds incurs no XP penalty.
        let (_temp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 0, 0, false);
        let wd = Arc::clone(&runtime.world_data);
        let st = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        let _ = state
            .hot_world
            .set_position(char_id as u32, 72_800.0, 142_700.0, -3_700.0);
        let killer_id =
            add_other_player(&runtime, &mut state, 2, "headless_2", "ArenaFoe", 10, 0);
        let now_ms = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let inside = on_player_died(
            &wd,
            &st,
            &mut state,
            conn_id,
            char_id as u32,
            killer_id as u32,
            now_ms,
            &mut out,
        )
        .expect("arena death outcome");
        assert!(!inside.eligible);
        assert_eq!(inside.exp_lost, 0);

        // Negative control: same death just outside Giran Arena incurs normal penalty.
        let (_temp2, runtime2, conn_id2, char_id2) = setup_runtime(10, 55_000, 0, 0, false);
        let wd2 = Arc::clone(&runtime2.world_data);
        let st2 = Arc::clone(&runtime2.store);
        let mut state2 = runtime2.state.lock().unwrap();
        let _ = state2
            .hot_world
            .set_position(char_id2 as u32, 72_000.0, 142_700.0, -3_700.0);
        let killer_id2 =
            add_other_player(&runtime2, &mut state2, 2, "headless_2", "ArenaFoe2", 10, 0);
        let now2 = state2.wall_clock.now_ms() + 10;
        let mut out2 = Vec::new();
        let outside = on_player_died(
            &wd2,
            &st2,
            &mut state2,
            conn_id2,
            char_id2 as u32,
            killer_id2 as u32,
            now2,
            &mut out2,
        )
        .expect("outside death outcome");
        assert!(outside.eligible);
        assert!(outside.exp_lost > 0);
    }

    #[test]
    fn ssq_zone_suppresses_pk_and_npc_drops_and_distinguishes_25_vs_100_exp_penalty() {
        use l2_cold_world_core::pk_drop::{roll_pk_drop_plan_for_karma, PkDropCandidate};
        use l2_cold_world_core::rng::FnRng;
        use l2_world_data::zones::{PolygonZone, SsqZoneDef, ZonePoint};

        let sq = |min_x, max_x, min_y, max_y| {
            vec![
                ZonePoint { x: min_x, y: min_y },
                ZonePoint { x: max_x, y: min_y },
                ZonePoint { x: max_x, y: max_y },
                ZonePoint { x: min_x, y: max_y },
            ]
        };
        let ssq_wd = || {
            let mut wd = LoadedWorldData::minimal_builtin();
            wd.special_zones.ssq = vec![
                SsqZoneDef {
                    id: 1,
                    name: "ssq_quarter_test".to_string(),
                    shape: PolygonZone::new(-100, 100, sq(0, 100, 0, 100)),
                    exp_penalty_pct: 25,
                    item_drop: false,
                },
                SsqZoneDef {
                    id: 2,
                    name: "ssq_full_test".to_string(),
                    shape: PolygonZone::new(-100, 100, sq(200, 300, 0, 100)),
                    exp_penalty_pct: 100,
                    item_drop: false,
                },
            ];
            Arc::new(wd)
        };
        let pk_seed = (1u64..10_000)
            .find(|&s| {
                let mut probe = l2_hot_combat_core::CombatRng::new(s);
                let mut rng = FnRng(|| probe.next_f64());
                let cands = [
                    PkDropCandidate { equipped: false, is_weapon: false },
                    PkDropCandidate { equipped: false, is_weapon: false },
                ];
                !roll_pk_drop_plan_for_karma(&cands, 240, false, 1.0, &mut rng).is_empty()
            })
            .expect("deterministic PK drop seed");

        let run_npc_case = |x: f32| -> (i64, i64) {
            let (_tmp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 0, 0, false);
            let wd = ssq_wd();
            let st = Arc::clone(&runtime.store);
            let mut state = runtime.state.lock().unwrap();
            let _ = state.hot_world.set_position(char_id as u32, x, 50.0, 0.0);
            state.sim.config.general.player_rate_drop = 100.0;
            state.sim.config.general.player_drop_limit = 3;
            add_char_items(&st, char_id, &[(1872, "Animal Bone", 2, true)]);
            let now_ms = state.wall_clock.now_ms() + 10;
            let mut out = Vec::new();
            let res = on_player_died(&wd, &st, &mut state, conn_id, char_id as u32, 9_999_012, now_ms, &mut out)
                .expect("npc death outcome");
            (res.exp_lost, item_count(&st, char_id, 1872))
        };
        let (npc_loss_25, npc_items_25) = run_npc_case(50.0);
        let (npc_loss_100, npc_items_100) = run_npc_case(250.0);
        let (npc_loss_out, npc_items_out) = run_npc_case(500.0);
        assert!(npc_loss_out > 0 && npc_loss_100 == npc_loss_out, "100% ssq_zone keeps full EXP loss");
        assert!(npc_loss_25 > 0 && npc_loss_25 * 4 <= npc_loss_out + 3, "25% ssq_zone quarters EXP loss");
        assert!(npc_loss_25 < npc_loss_100);
        assert_eq!(npc_items_25, 2, "25% ssq_zone suppresses NPC drop");
        assert_eq!(npc_items_100, 2, "100% ssq_zone suppresses NPC drop");
        assert!(npc_items_out < 2, "outside ssq_zone allows NPC drop");

        let run_pk_case = |x: f32| -> (i64, i64) {
            let (_tmp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 240, 6, false);
            let wd = ssq_wd();
            let st = Arc::clone(&runtime.store);
            let mut state = runtime.state.lock().unwrap();
            let killer_id = add_other_player(&runtime, &mut state, 2, "headless_2", "SsqKiller", 10, 0);
            let _ = state.hot_world.set_position(char_id as u32, x, 50.0, 0.0);
            add_char_items(
                &st,
                char_id,
                &[
                    (1060, "Lesser Healing Potion", 2, true),
                    (1835, "Soulshot: No Grade", 1, true),
                ],
            );
            state.sim.config.general.pk_death_drop_chance = 1.0;
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(pk_seed);
            let now_ms = state.wall_clock.now_ms() + 10;
            let mut out = Vec::new();
            let res = on_player_died(&wd, &st, &mut state, conn_id, char_id as u32, killer_id as u32, now_ms, &mut out)
                .expect("pk death outcome");
            let total_left = item_count(&st, char_id, 1060) + item_count(&st, char_id, 1835);
            (res.exp_lost, total_left)
        };
        let (pk_loss_25, pk_items_25) = run_pk_case(50.0);
        let (pk_loss_100, pk_items_100) = run_pk_case(250.0);
        let (pk_loss_out, pk_items_out) = run_pk_case(500.0);
        assert!(pk_loss_out > 0 && pk_loss_100 == pk_loss_out, "100% ssq_zone keeps full PK EXP loss");
        assert!(pk_loss_25 > 0 && pk_loss_25 < pk_loss_100, "25% ssq_zone quarters PK EXP loss");
        assert_eq!(pk_items_25, 3, "25% ssq_zone suppresses PK drop");
        assert_eq!(pk_items_100, 3, "100% ssq_zone suppresses PK drop");
        assert!(pk_items_out < 3, "outside ssq_zone allows PK drop");
    }

    #[test]
    fn siege_restart_routes_owner_and_defender_to_castle_and_denies_non_owner() {
        let (_temp, runtime, conn_id, char_id) = setup_runtime(40, 1_000_000, 0, 0, false);
        let mut state = runtime.state.lock().unwrap();

        // Gludio castle id=1; owner clan 77.
        let gludio_restart = super::super::siege::castle_defender_restart_coords(1).unwrap();
        state.sim.sieges.push(super::super::siege::CastleState {
            id: 1,
            name: "Gludio".to_string(),
            starts_at: 0,
            ends_at: 0,
            active: false,
            owner_clan_id: Some(77),
            attacker_clan_id: None,
            tax_percent: 0,
            treasury: 0,
            registrations: Vec::new(),
            score: 0.0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            interval_ms: 0,
            lead_ms: 0,
            duration_ms: 0,
            route: None,
            route_requested: false,
        });

        // Negative control: non-owner cannot restart at castle (location 2).
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().clan_id = 99;
        let _ = state.hot_world.set_flags(char_id as u32, FLAG_REAL_PLAYER); // dead
        let (can_castle_non, _, _) = super::super::siege::can_restart_at_castle(&state, 99, 0.0, 0.0, 0.0);
        assert!(!can_castle_non);
        let mut out = Vec::new();
        runtime.on_restart_point(&mut state, conn_id, 2, &mut out);
        assert!(
            out.iter().any(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => unframe_body(frame).is_ok_and(|b| b.first() == Some(&0x25)),
                _ => false,
            }),
            "non-owner RestartPoint(2) must send ActionFailed"
        );

        // Positive: castle owner outside siege gets defenderCastle -> castle restart button enabled.
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().clan_id = 77;
        let (dest_peace, active_peace, cid_peace) =
            super::super::siege::siege_restart_info(&state, 77, 0.0, 0.0, 0.0);
        assert_eq!((dest_peace, active_peace, cid_peace), ("defenderCastle", false, Some(1)));
        let (can_castle_owner, _, _) = super::super::siege::can_restart_at_castle(&state, 77, 0.0, 0.0, 0.0);
        assert!(can_castle_owner);
        out.clear();
        runtime.on_restart_point(&mut state, conn_id, 2, &mut out);
        let snap = state.hot_world.get_entity(char_id as u32).unwrap();
        assert_eq!((snap.x as i32, snap.y as i32, snap.z as i32), gludio_restart);
        assert_ne!(snap.flags & FLAG_ALIVE, 0);

        // Positive: active siege routes owner to massPlatform -> still castle restart enabled.
        state.sim.sieges[0].active = true;
        let (dest_war, active_war, cid_war) =
            super::super::siege::siege_restart_info(&state, 77, 0.0, 0.0, 0.0);
        assert_eq!((dest_war, active_war, cid_war), ("massPlatform", true, Some(1)));

        // Positive: non-owner routed to town on location 0.
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().clan_id = 0;
        let _ = state.hot_world.set_flags(char_id as u32, FLAG_REAL_PLAYER); // dead
        let (dest_town, _, _) = super::super::siege::siege_restart_info(&state, 0, 0.0, 0.0, 0.0);
        assert_eq!(dest_town, "town");
        out.clear();
        runtime.on_restart_point(&mut state, conn_id, 0, &mut out);
        let snap_town = state.hot_world.get_entity(char_id as u32).unwrap();
        assert_ne!((snap_town.x as i32, snap_town.y as i32, snap_town.z as i32), gludio_restart);
        assert_ne!(snap_town.flags & FLAG_ALIVE, 0);
    }

    #[test]
    fn non_karma_npc_death_drop_respects_level_and_item_eligibility() {
        let (_dir, runtime, conn_id, char_id) = setup_runtime(4, 1_000, 0, 0, false);
        let mut state = runtime.state.lock().unwrap();
        state.sim.config.general.player_rate_drop = 100.0;
        state.sim.config.general.player_drop_limit = 3;
        {
            let mut st = runtime.store.lock().unwrap();
            // Add Adena (exempt) and an eligible non-starter item (Animal Bone 1872).
            st.add_item(
                char_id,
                crate::persistence::AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: 500,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            st.add_item(
                char_id,
                crate::persistence::AddItemSpec {
                    self_id: 1872,
                    name: "Animal Bone".to_string(),
                    amount: 2,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        }
        let npc_id = 9_999_012u32;
        let mut ch_lv4 = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        ch_lv4.level = 4;
        ch_lv4.karma = 0;
        let ctx = l2_cold_world_core::death::DeathPenaltyContext::default();
        let guards = PkDeathDropContext {
            siege_or_arena: false,
            pvp_zone_with_playable_killer: false,
            clan_war_either_direction: false,
        };
        let mut out = Vec::new();
        apply_npc_death_drop(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            conn_id,
            npc_id,
            &ch_lv4,
            &ctx,
            guards,
            &mut out,
        );
        let after_lv4 = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        assert!(
            after_lv4.items.iter().any(|i| i.self_id == 1872 && i.amount == 2),
            "Lv4 player must be exempt from non-karma NPC-kill item drop"
        );

        // Positive control: Lv5 player drops Animal Bone (1872), never Adena (57).
        let mut ch_lv5 = after_lv4;
        ch_lv5.level = 5;
        let mut dropped_bone = false;
        for seed in 1..64u64 {
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
            apply_npc_death_drop(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                npc_id,
                &ch_lv5,
                &ctx,
                guards,
                &mut out,
            );
            let now = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
            assert!(
                now.items.iter().any(|i| i.self_id == 57 && i.amount == 500),
                "Adena must never drop on non-karma NPC death"
            );
            if !now.items.iter().any(|i| i.self_id == 1872) {
                dropped_bone = true;
                break;
            }
        }
        assert!(dropped_bone, "Lv5 non-karma player with playerRateDrop=100 must drop eligible item");
    }

    #[test]
    fn request_use_item_resurrection_scrolls_2014_2049_2062_dispatch_and_single_consume() {
        let scroll_wit11_pct = l2_c4_rules_core::calc_resurrect_restore_pct(100.0, 11);
        let scroll_wit11_restored =
            l2_cold_world_core::resurrect::death_restoration(2_038, 55_000, 55_000 - 2_038, scroll_wit11_pct)
                .restored_exp;
        assert!(scroll_wit11_restored < 2_038 && scroll_wit11_restored > 0);
        for (item_id, expected_skill_id, expected_restored) in [
            (737u32, 2014u32, 0i64),
            (3936, 2049, scroll_wit11_restored),
            (3959, 2062, scroll_wit11_restored),
        ] {
            let (_temp, runtime, victim_conn, victim_id, caster_conn, caster_id) =
                setup_real_cast_runtime(29, 7);
            let world_data = Arc::clone(&runtime.world_data);
            let store = Arc::clone(&runtime.store);
            let mut state = runtime.state.lock().unwrap();
            // Force low WIT (11) fighter without learning any scroll skills:
            // canonical C4 applies caster WIT scaling to all `i_resurrection` scrolls.
            if let Some(actor) = state
                .sessions
                .get_mut(&caster_conn)
                .and_then(|s| s.actor.as_mut())
            {
                actor.combat.wit = 11;
            }
            add_test_items(&store, caster_id, item_id, 2);
            let scroll_obj_id = store
                .lock()
                .unwrap()
                .character_by_id(caster_id)
                .unwrap()
                .items
                .into_iter()
                .find(|it| it.self_id == item_id)
                .expect("scroll object")
                .id as i32;

            // Negative control 1: using scroll on living player fails and keeps count at 2.
            let mut neg_live = Vec::new();
            runtime.on_use_item(&mut state, caster_conn, scroll_obj_id, &mut neg_live);
            assert!(
                bodies(&neg_live).iter().any(|b| b[0] == 0x25),
                "scroll {item_id} on living target must emit ActionFailed"
            );
            assert_eq!(item_count(&store, caster_id, item_id), 2);
            assert!(state.sessions.get(&caster_conn).unwrap().combat.active_cast.is_none());

            // Kill victim legitimately for positive/range controls.
            let t0 = state.wall_clock.now_ms() + 10;
            let mut death_out = Vec::new();
            let dealt = super::super::combat::apply_damage_with_stats(
                &world_data,
                &store,
                &mut state,
                1_000_000,
                victim_id as u32,
                9999,
                t0,
                &mut death_out,
            );
            assert!(dealt > 0);

            // Negative control 2: out-of-range (>400u) scroll use fails and keeps count at 2.
            let caster_snap = state.hot_world.get_entity(caster_id as u32).unwrap();
            let _ = state.hot_world.set_position(
                caster_id as u32,
                caster_snap.x + 1_000.0,
                caster_snap.y,
                caster_snap.z,
            );
            let mut neg_range = Vec::new();
            runtime.on_use_item(&mut state, caster_conn, scroll_obj_id, &mut neg_range);
            assert!(
                bodies(&neg_range).iter().any(|b| b[0] == 0x25),
                "out-of-range scroll {item_id} must emit ActionFailed"
            );
            assert_eq!(item_count(&store, caster_id, item_id), 2);
            assert!(state.sessions.get(&caster_conn).unwrap().combat.active_cast.is_none());

            // Move back in range and use scroll via RequestUseItem path.
            let _ = state
                .hot_world
                .set_position(caster_id as u32, caster_snap.x, caster_snap.y, caster_snap.z);
            let mut start_out = Vec::new();
            runtime.on_use_item(&mut state, caster_conn, scroll_obj_id, &mut start_out);
            assert!(
                bodies(&start_out).iter().any(|b| b[0] == 0x48),
                "scroll {item_id} must emit MagicSkillUse (0x48)"
            );
            assert_eq!(
                item_count(&store, caster_id, item_id),
                1,
                "scroll {item_id} must consume 1 at cast start"
            );
            let land_ms = {
                let cast = state
                    .sessions
                    .get(&caster_conn)
                    .unwrap()
                    .combat
                    .active_cast
                    .as_ref()
                    .expect("active cast for scroll");
                assert_eq!(cast.skill_id, expected_skill_id);
                assert_eq!(
                    cast.consume_item_id, 0,
                    "scroll {item_id} cast must not re-consume at landing"
                );
                cast.land_at_ms
            };
            let mut land_out = Vec::new();
            super::super::skills::tick_player_skill_cast(
                &world_data,
                &store,
                &mut state,
                caster_conn,
                caster_id as u32,
                true,
                land_ms + 1,
                &mut land_out,
            );
            assert_eq!(
                item_count(&store, caster_id, item_id),
                1,
                "scroll {item_id} must not double-consume at landing"
            );
            assert!(
                bodies(&land_out).iter().any(|b| b[0] == 0xed),
                "scroll {item_id} must send ConfirmDlg (0xed)"
            );
            let mut accept_out = Vec::new();
            super::super::skills::on_dlg_answer(
                &world_data,
                &store,
                &mut state,
                victim_conn,
                1510,
                1,
                caster_id as i32,
                &mut accept_out,
            );
            let snap = state.hot_world.get_entity(victim_id as u32).unwrap();
            assert_ne!(snap.flags & FLAG_ALIVE, 0, "scroll {item_id} must revive victim");
            drop(state);
            let ch = store.lock().unwrap().character_by_id(victim_id).unwrap();
            assert_eq!(
                ch.exp,
                55_000i64 - 2_038 + expected_restored,
                "scroll {item_id} (skill {expected_skill_id}) WIT-scaled restore with low WIT=11"
            );
            let row = store
                .lock()
                .unwrap()
                .fetch_character_death_experience(victim_id)
                .unwrap()
                .expect("death row");
            assert!(!row.pending_restoration);
        }
    }

    #[test]
    fn fortune_of_noblesse_suppresses_raid_boss_death_item_drop() {
        let (_dir, runtime, conn_id, char_id) = setup_runtime(40, 1_000, 0, 0, false);
        let mut state = runtime.state.lock().unwrap();
        state.sim.config.general.player_rate_drop = 100.0;
        state.sim.config.general.player_drop_limit = 3;
        {
            let mut st = runtime.store.lock().unwrap();
            st.add_item(
                char_id,
                crate::persistence::AddItemSpec {
                    self_id: 1872,
                    name: "Animal Bone".to_string(),
                    amount: 2,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        }
        let raid_id = 9_100_001u32;
        state.npc_world.npcs.insert(
            raid_id,
            crate::game_server::npc_world::NpcInstance {
                id: raid_id,
                template: Arc::new(crate::data_loader::NpcTemplate {
                    self_id: 25_001,
                    display_id: None,
                    kind: "Monster".to_string(),
                    name: "Test Raid Boss".to_string(),
                    title: String::new(),
                    level: 40,
                    hostile: true,
                    raid_boss: true,
                    base_str: 40,
                    base_dex: 30,
                    base_con: 40,
                    base_int: 20,
                    base_wit: 20,
                    base_men: 30,
                    p_atk: 500.0,
                    p_atk_rnd: 10.0,
                    p_def: 300.0,
                    m_atk: 200.0,
                    m_def: 200.0,
                    accur: 50.0,
                    evasion: 0.0,
                    crit: 40.0,
                    atk_spd: 253,
                    cast_spd: 333,
                    atk_radius: 40,
                    walk_spd: 60,
                    run_spd: 120,
                    max_hp: 100_000.0,
                    max_mp: 1_000.0,
                    rev_hp: 1.0,
                    rev_mp: 1.0,
                    corpse_time_ms: 7_000,
                    radius: 20.0,
                    size: 50.0,
                    weapon: 0,
                    shield: 0,
                    armor: 0,
                    reuse_time: 0,
                    exp: 0.0,
                    sp: 0,
                    strong_type_max_hp_mul: 1.0,
                    strong_type_skill_ids: Vec::new(),
                    race: "demon".to_string(),
                    undead: false,
                    passive_damage_modifiers: l2_hot_combat_core::damage_modifiers::DamageModifierStats::default(),
                    passive_abnormal_mods: Default::default(),
                }),
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        let ch = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        let ctx = l2_cold_world_core::death::DeathPenaltyContext::default();
        let guards = PkDeathDropContext {
            siege_or_arena: false,
            pvp_zone_with_playable_killer: false,
            clan_war_either_direction: false,
        };
        // Positive control: Fortune of Noblesse (1325) prevents raid-boss death item drop.
        let now_ms = state.wall_clock.now_ms() + 100;
        state.sessions.get_mut(&conn_id).unwrap().effects.push(
            crate::game_server::effects::ActiveEffect {
                key: "fortune_of_noblesse".to_string(),
                id: 1325,
                level: 1,
                name: "Fortune of Noblesse".to_string(),
                kind: l2_hot_combat_core::effects::EffectKind::Buff,
                category: "buff".to_string(),
                stack_family: None,
                stack_order: 1.0,
                dispellable: true,
                toggle: false,
                stats: Vec::new(),
                conditional_stats: Vec::new(),
                bool_stats: Vec::new(),
                dot: None,
                hot: None,
                mana_dot: None,
                mana_hot: None,
                source_id: char_id as u32,
                source_playable: false,
                expires_at_ms: Some(now_ms + 3_600_000),
                sequence: 1,
            },
        );
        let mut out = Vec::new();
        for seed in 1..32u64 {
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
            apply_npc_death_drop(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                raid_id,
                &ch,
                &ctx,
                guards,
                &mut out,
            );
        }
        let protected = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        assert!(
            protected.items.iter().any(|i| i.self_id == 1872 && i.amount == 2),
            "Fortune of Noblesse must protect items from raid-boss death drop"
        );
        // Second positive control: grade-matched Charm of Luck (2168) suppresses raid-boss death drop.
        let matching_charm_lv = match ch.level {
            1..=19 => 1,
            20..=39 => 2,
            40..=51 => 3,
            52..=60 => 4,
            61..=75 => 5,
            _ => 6,
        };
        state.sessions.get_mut(&conn_id).unwrap().effects[0].key = "charm_of_luck".to_string();
        state.sessions.get_mut(&conn_id).unwrap().effects[0].id = 2168;
        state.sessions.get_mut(&conn_id).unwrap().effects[0].level = matching_charm_lv;
        state.sessions.get_mut(&conn_id).unwrap().effects[0].name = "Charm of Luck".to_string();
        for seed in 1..32u64 {
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
            apply_npc_death_drop(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                raid_id,
                &ch,
                &ctx,
                guards,
                &mut out,
            );
        }
        let protected_charm = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        assert!(
            protected_charm.items.iter().any(|i| i.self_id == 1872 && i.amount == 2),
            "Charm of Luck matching player grade must protect items from raid-boss death drop"
        );
        // Negative control for bracket gating: lv-80 player with No-Grade Charm of Luck (2168:1) must NOT be protected.
        let mut ch_lv80 = ch.clone();
        ch_lv80.level = 80;
        state.sessions.get_mut(&conn_id).unwrap().effects[0].level = 1;
        let mut dropped_wrong_grade = false;
        for seed in 1..64u64 {
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
            apply_npc_death_drop(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                raid_id,
                &ch_lv80,
                &ctx,
                guards,
                &mut out,
            );
            let cur = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
            if cur.items.iter().all(|i| i.self_id != 1872 || i.amount < 2) {
                dropped_wrong_grade = true;
                break;
            }
        }
        assert!(
            dropped_wrong_grade,
            "No-Grade Charm of Luck (2168:1) must not protect a lv 80 player from raid-boss death drop"
        );
        // Restore Animal Bone count for the no-buff negative control below.
        {
            let mut st = runtime.store.lock().unwrap();
            let cur = st.character_by_id(char_id).unwrap();
            let have = cur.items.iter().find(|i| i.self_id == 1872).map_or(0, |i| i.amount);
            if have < 2 {
                st.add_item(
                    char_id,
                    crate::persistence::AddItemSpec {
                        self_id: 1872,
                        name: "Animal Bone".to_string(),
                        amount: 2 - have,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            }
        }
        // Negative control: without Fortune of Noblesse or Charm of Luck, raid-boss death drops Animal Bone (1872).
        state.sessions.get_mut(&conn_id).unwrap().effects.clear();
        let ch = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        let mut dropped = false;
        for seed in 1..64u64 {
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
            apply_npc_death_drop(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                raid_id,
                &ch,
                &ctx,
                guards,
                &mut out,
            );
            let now = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
            if !now.items.iter().any(|i| i.self_id == 1872) {
                dropped = true;
                break;
            }
        }
        assert!(dropped, "without Fortune of Noblesse, raid-boss death must drop eligible item");
    }

    #[test]
    fn restart_point_drains_known_ch_doors_and_syncs_env_zones() {
        let (_temp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 0, 0, false);
        let mut world_data = LoadedWorldData::minimal_builtin();
        world_data.env_zones.mother_tree.push(l2_world_data::zones::MotherTreeZoneDef {
            id: 99,
            name: "test_ti_mt".to_string(),
            shape: l2_world_data::zones::PolygonZone::new(
                -4000,
                -3500,
                vec![
                    l2_world_data::zones::ZonePoint { x: -84200, y: 244500 },
                    l2_world_data::zones::ZonePoint { x: -83900, y: 244500 },
                    l2_world_data::zones::ZonePoint { x: -83900, y: 244700 },
                    l2_world_data::zones::ZonePoint { x: -84200, y: 244700 },
                ],
            ),
            affected_race: Some(0),
            hp_regen_bonus: 2.0,
            mp_regen_bonus: 1.0,
            enter_msg_id: 114,
            leave_msg_id: 115,
        });
        let world_data = Arc::new(world_data);
        runtime.store.lock().unwrap().set_world_data(Arc::clone(&world_data));
        let inner_state = runtime.state.into_inner().unwrap();
        let runtime = GameRuntime {
            opts: runtime.opts,
            world_data,
            store: runtime.store,
            admissions: runtime.admissions,
            state: Mutex::new(inner_state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let mut state = runtime.state.lock().unwrap();
        mark_dead(&mut state, char_id as u32);
        let door_oid = 600_044u32;
        state.npc_world.clan_hall_doors.insert(
            door_oid,
            super::super::clan_hall::ClanHallDoorState {
                object_id: door_oid,
                door_id: 22_220_012,
                hall_id: Some(44),
                x: -84058.0,
                y: 244604.0,
                z: -3728.0,
                max_hp: 126_600,
                open: false,
            },
        );
        {
            let st = &mut *state;
            super::siege::hydrate_all_castle_doors(
                1.0,
                &mut st.npc_world.siege_runtime,
                &mut st.aoi_grid,
            );
        }
        let castle_door_oid = *state
            .npc_world
            .siege_runtime
            .doors
            .keys()
            .next()
            .expect("peacetime castle doors must be hydrated");
        state.sessions.get_mut(&conn_id).unwrap().known_doors.insert(castle_door_oid);
        state.sessions.get_mut(&conn_id).unwrap().known_ch_doors.insert(door_oid);
        let mut out = Vec::new();
        runtime.on_restart_point(&mut state, conn_id, 0, &mut out);
        assert!(
            state.sessions[&conn_id].env_mother_tree.is_none(),
            "Mother Tree sync must wait for Appearing (0x30)"
        );
        let pre_pkts = bodies(&out);
        assert!(
            pre_pkts.iter().any(|b| b.len() >= 5 && b[0] == 0x12 && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == castle_door_oid as i32),
            "restart_point must emit DeleteObject (0x12) for previously known castle door"
        );
        assert!(
            pre_pkts.iter().any(|b| b.len() >= 5 && b[0] == 0x12 && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == door_oid as i32),
            "restart_point must emit DeleteObject (0x12) for previously known CH door"
        );
        let mut app_out = Vec::new();
        runtime.on_appeared(&mut state, conn_id, &mut app_out);
        let app_pkts = bodies(&app_out);
        assert!(
            !state.sessions[&conn_id].known_doors.contains(&castle_door_oid)
                || app_pkts.iter().any(|b| b.len() >= 9 && b[0] == 0x4c && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == castle_door_oid as i32),
            "restart_point must drain known_doors and only keep doors re-sent via DoorInfo (0x4c)"
        );
        assert_eq!(
            state.sessions[&conn_id].env_mother_tree,
            Some((99, 2.0, 1.0, 115)),
            "restart_point must sync Mother Tree zone at destination after Appearing (0x30)"
        );
        assert!(
            app_pkts.iter().any(|b| b.len() >= 9 && b[0] == 0x4c && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == door_oid as i32),
            "restart_point must re-emit DoorInfo (0x4c) for CH door in range at destination after Appearing (0x30)"
        );
        assert!(
            app_pkts.iter().any(|b| b.len() >= 5 && b[0] == 0x64 && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == 114),
            "restart_point must emit SystemMessage 114 on entering Mother Tree after Appearing (0x30)"
        );
    }

    #[test]
    fn restart_point_after_death_in_healing_zone_restores_baseline_hot_world_regen() {
        let (_temp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 0, 0, false);
        let mut world_data = LoadedWorldData::minimal_builtin();
        world_data.env_zones.mother_tree.push(l2_world_data::zones::MotherTreeZoneDef {
            id: 6,
            name: "test_devil_healing_zone".to_string(),
            shape: l2_world_data::zones::PolygonZone::new(
                -4000,
                -3000,
                vec![
                    l2_world_data::zones::ZonePoint { x: -72000, y: 258000 },
                    l2_world_data::zones::ZonePoint { x: -70000, y: 258000 },
                    l2_world_data::zones::ZonePoint { x: -70000, y: 259000 },
                    l2_world_data::zones::ZonePoint { x: -72000, y: 259000 },
                ],
            ),
            affected_race: None,
            hp_regen_bonus: 2.0,
            mp_regen_bonus: 1.0,
            enter_msg_id: 1054,
            leave_msg_id: 1055,
        });
        let world_data = Arc::new(world_data);
        runtime.store.lock().unwrap().set_world_data(Arc::clone(&world_data));
        let inner_state = runtime.state.into_inner().unwrap();
        let runtime = GameRuntime {
            opts: runtime.opts,
            world_data,
            store: runtime.store,
            admissions: runtime.admissions,
            state: Mutex::new(inner_state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let mut state = runtime.state.lock().unwrap();
        let now_ms = state.wall_clock.now_ms();
        // Enter healing zone with zero dispellable effects -> boosted hot_world regen.
        let mut out = Vec::new();
        super::super::movement::sync_environmental_zones(
            &runtime.world_data, &runtime.store, &mut state, conn_id, -71338, 258271, -3500, now_ms, &mut out,
        );
        assert_eq!(state.sessions[&conn_id].env_mother_tree, Some((6, 2.0, 1.0, 1055)));
        let boosted_hp_per_s = state.sessions[&conn_id].actor.as_ref().unwrap().hp_regen_per_s;
        // Simulate lethal env death clearing env_mother_tree with zero effects.
        state.sessions.get_mut(&conn_id).unwrap().effects.clear();
        state.sessions.get_mut(&conn_id).unwrap().env_mother_tree = None;
        mark_dead(&mut state, char_id as u32);
        // Restart to non-healing TI village (-84058, 244604, -3728).
        out.clear();
        runtime.on_restart_point(&mut state, conn_id, 0, &mut out);
        assert!(state.sessions[&conn_id].env_mother_tree.is_none());
        let baseline_hp_per_s = state.sessions[&conn_id].actor.as_ref().unwrap().hp_regen_per_s;
        assert!(
            boosted_hp_per_s - baseline_hp_per_s > 0.6,
            "expected boosted ({boosted_hp_per_s}) > baseline ({baseline_hp_per_s}) + 0.6"
        );
        let snap = state.hot_world.get_entity(char_id as u32).unwrap();
        let _ = state.hot_world.set_vitals(char_id as u32, 10.0, snap.max_hp, 10.0, snap.max_mp, 0.0, snap.max_cp);
        let _ = state.hot_world.step_vitals(3.0, false);
        let after = state.hot_world.get_entity(char_id as u32).unwrap();
        let gained = f64::from(after.hp) - 10.0;
        let expected_base = baseline_hp_per_s * 3.0 * 1.1;
        assert!(
            (gained - expected_base).abs() < 0.05,
            "hot_world leaked boosted regen after restart: gained={gained:.3}, expected_base={expected_base:.3}"
        );
    }

    #[test]
    fn pk_and_npc_death_drops_lock_summoned_and_dead_collars_and_preserve_unsummoned_pet_data() {
        let (_dir, runtime, conn_id, char_id) = setup_runtime(20, 50_000, 1_500, 6, false);
        let mut state = runtime.state.lock().unwrap();
        state.sim.config.general.pk_death_drop_chance = 1.0;
        state.sim.config.general.player_rate_drop = 100.0;
        state.sim.config.general.player_drop_limit = 3;
        let sample_inv = vec![crate::persistence::PetInventoryItemRecord {
            id: 777,
            self_id: 2515,
            name: "Food For Wolves".to_string(),
            amount: 3,
            enchant: 0,
            equipped: false,
        }];
        let (summoned_collar, dead_collar, unsummoned_collar) = {
            let mut st = runtime.store.lock().unwrap();
            let add_collar = |s: &mut WorldStore| {
                let items = s.add_item(
                    char_id,
                    crate::persistence::AddItemSpec {
                        self_id: 2375,
                        name: "Wolf Collar".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                ).unwrap();
                items.into_iter().rev().find(|i| i.self_id == 2375).unwrap().id
            };
            let sc = add_collar(&mut st);
            let dc = add_collar(&mut st);
            let uc = add_collar(&mut st);
            st.save_pet_data(&crate::persistence::PetDataRecord {
                object_id: sc, npc_id: 12077, level: 15, exp: 0, sp: 0,
                hp: 195.0, mp: 95.0, fed: 100, dead: false, lost_exp: 0,
                name: "LiveWolf".to_string(), inventory: Vec::new(),
            }).unwrap();
            st.save_pet_data(&crate::persistence::PetDataRecord {
                object_id: dc, npc_id: 12077, level: 15, exp: 0, sp: 0,
                hp: 0.0, mp: 95.0, fed: 100, dead: true, lost_exp: 100,
                name: "DeadWolf".to_string(), inventory: Vec::new(),
            }).unwrap();
            st.save_pet_data(&crate::persistence::PetDataRecord {
                object_id: uc, npc_id: 12077, level: 15, exp: 0, sp: 0,
                hp: 195.0, mp: 95.0, fed: 100, dead: false, lost_exp: 0,
                name: "BagWolf".to_string(), inventory: sample_inv.clone(),
            }).unwrap();
            (sc, dc, uc)
        };
        // Mark `summoned_collar` as actively summoned.
        let wolf_oid = 9_999_201u32;
        state.npc_world.owner_to_summon.insert(char_id, wolf_oid);
        state.npc_world.summons.insert(
            wolf_oid,
            super::super::summon::SummonState::new_servitor(
                char_id,
                2046,
                super::super::summon::SummonControlMode::Idle,
                false,
                0, 0, 0, 0, 0, 0, 0, -1, 0, 0,
            ),
        );
        if let Some(s) = state.npc_world.summons.get_mut(&wolf_oid) {
            s.is_pet = true;
            s.control_item_id = Some(summoned_collar);
        }
        let guards = PkDeathDropContext {
            siege_or_arena: false,
            pvp_zone_with_playable_killer: false,
            clan_war_either_direction: false,
        };
        let mut out = Vec::new();
        let mut unsummoned_dropped_with_inv = false;
        for seed in 1..64u64 {
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
            let ch = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
            apply_pk_death_drop(&runtime.world_data, &runtime.store, &mut state, conn_id, &ch, guards, &mut out);
            let after = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
            assert!(after.items.iter().any(|i| i.id == summoned_collar), "PK>=6 must never drop summoned collar (seed {seed})");
            assert!(after.items.iter().any(|i| i.id == dead_collar), "PK>=6 must never drop dead collar (seed {seed})");
            if !after.items.iter().any(|i| i.id == unsummoned_collar) {
                unsummoned_dropped_with_inv = state.ground_items.values().any(|g| {
                    g.self_id == 2375
                        && g.pet_data.as_ref().is_some_and(|p| p.name == "BagWolf" && p.inventory == sample_inv)
                });
                break;
            }
        }
        assert!(unsummoned_dropped_with_inv, "PK>=6 must drop unsummoned alive collar preserving pet_data.inventory");

        // Same deterministic check for non-karma NPC death drop!
        let unsummoned_collar2 = {
            let mut st = runtime.store.lock().unwrap();
            let items = st.add_item(
                char_id,
                crate::persistence::AddItemSpec {
                    self_id: 2375, name: "Wolf Collar".to_string(),
                    amount: 1, enchant: 0, slot: 0, stackable: false,
                },
            ).unwrap();
            let uc2 = items.into_iter().rev().find(|i| i.self_id == 2375).unwrap().id;
            st.save_pet_data(&crate::persistence::PetDataRecord {
                object_id: uc2, npc_id: 12077, level: 15, exp: 0, sp: 0,
                hp: 195.0, mp: 95.0, fed: 100, dead: false, lost_exp: 0,
                name: "NpcDropWolf".to_string(), inventory: sample_inv.clone(),
            }).unwrap();
            uc2
        };
        state.ground_items.clear();
        let ctx = l2_cold_world_core::death::DeathPenaltyContext {
            killer_playable: false,
            ..Default::default()
        };
        let mut npc_dropped_with_inv = false;
        for seed in 1..64u64 {
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
            let mut ch = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
            ch.karma = 0;
            ch.pk = 0;
            apply_npc_death_drop(&runtime.world_data, &runtime.store, &mut state, conn_id, 9_999_099, &ch, &ctx, guards, &mut out);
            let after = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
            assert!(after.items.iter().any(|i| i.id == summoned_collar), "NPC drop must never drop summoned collar (seed {seed})");
            assert!(after.items.iter().any(|i| i.id == dead_collar), "NPC drop must never drop dead collar (seed {seed})");
            if !after.items.iter().any(|i| i.id == unsummoned_collar2) {
                npc_dropped_with_inv = state.ground_items.values().any(|g| {
                    g.self_id == 2375
                        && g.pet_data.as_ref().is_some_and(|p| p.name == "NpcDropWolf" && p.inventory == sample_inv)
                });
                break;
            }
        }
        assert!(npc_dropped_with_inv, "NPC drop must preserve pet_data.inventory on unsummoned collar");
    }

    #[test]
    fn pet_death_drop_rules_max_5_chaotic_white_and_battlefield() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load data");
        let make_row = |id: i64, self_id: u32, equipped: bool| crate::persistence::PetInventoryItemRecord {
            id,
            self_id,
            name: format!("item_{self_id}"),
            amount: 1,
            enchant: 0,
            equipped,
        };
        let quest_item_id = (1u32..5000)
            .find(|&id| wd.static_world.get_item(id).is_some_and(|t| t.is_quest()))
            .expect("real quest item");
        let inv = vec![
            make_row(1, 57, false),            // adena: excluded
            make_row(2, 2375, false),          // pet collar: excluded via is_pet_deposit_restricted
            make_row(3, 1, true),              // equipped short sword (weapon)
            make_row(4, 1060, false),          // bag potion
            make_row(5, 1061, false),
            make_row(6, 1062, false),
            make_row(7, 1063, false),
            make_row(8, 1064, false),
            make_row(9, 1065, false),
            make_row(10, 6611, false),         // hero Infinity Blade: excluded
            make_row(11, 6842, false),         // hero circlet: excluded
            make_row(12, quest_item_id, false),// quest item: excluded via template.is_quest()
            make_row(13, 21, true),            // equipped non-weapon armor (Shirt)
        ];
        // White owner on battlefield: zero drops.
        let mut rng = l2_hot_combat_core::CombatRng::new(7);
        assert!(compute_pet_death_drops(&wd, &inv, 0, 0, 0, true, &mut rng).is_empty());

        // Chaotic owner (karma=5000, pk=6) off battlefield: capped at <= 5, restricted excluded.
        let mut max_seen = 0usize;
        let mut saw_weapon = false;
        for seed in 1..200u64 {
            let mut r = l2_hot_combat_core::CombatRng::new(seed);
            let drops = compute_pet_death_drops(&wd, &inv, 5000, 6, 0, false, &mut r);
            assert!(drops.len() <= 5, "pet death drops must cap at 5, got {}", drops.len());
            assert!(!drops.contains(&1), "adena must never drop from pet");
            assert!(!drops.contains(&2), "pet collar (2375) must never drop from pet");
            assert!(!drops.contains(&10), "hero weapon (6611) must never drop from pet");
            assert!(!drops.contains(&11), "hero circlet (6842) must never drop from pet");
            assert!(!drops.contains(&12), "quest item must never drop from pet");
            max_seen = max_seen.max(drops.len());
            if drops.contains(&3) {
                saw_weapon = true;
            }
        }
        assert!(max_seen > 0, "chaotic pet death must drop items");
        assert!(saw_weapon, "chaotic pet death may drop equipped weapon");

        // White owner (or pk < 6 even with karma): equipped items (incl. armor) and weapons never drop.
        for seed in 1..500u64 {
            let mut r = l2_hot_combat_core::CombatRng::new(seed);
            let drops = compute_pet_death_drops(&wd, &inv, 5000, 5, 0, false, &mut r);
            assert!(!drops.contains(&1), "adena must never drop");
            assert!(!drops.contains(&2), "pet collar (2375) must never drop");
            assert!(!drops.contains(&3), "non-chaotic (pk<6) pet death must not drop equipped weapon");
            assert!(!drops.contains(&10), "hero weapon must never drop");
            assert!(!drops.contains(&11), "hero circlet must never drop");
            assert!(!drops.contains(&12), "quest item must never drop");
            assert!(!drops.contains(&13), "non-chaotic pet death must not drop equipped armor");
        }
    }

    #[test]
    fn drop_pet_items_on_death_rolls_back_and_spawns_nothing_on_persist_failure() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("pet_drop_rollback");
        let mut state = runtime.state.lock().unwrap();
        let owner_char_id = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            1,
            "headless_pdr",
            "HeadlessPdr1",
            40,
        );
        let collar_id = {
            let mut st = runtime.store.lock().unwrap();
            let items = st
                .add_item(
                    owner_char_id,
                    crate::persistence::AddItemSpec {
                        self_id: 2375,
                        name: "Wolf Collar".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            let cid = items.into_iter().rev().find(|i| i.self_id == 2375).unwrap().id;
            st.conn_execute_for_test(&format!(
                "UPDATE characters SET karma = 5000, pk = 6 WHERE id = {owner_char_id}"
            ));
            cid
        };
        if let Some(actor) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            actor.karma = 5000;
        }
        let pet_oid = 9_999_301u32;
        let orig_inv = vec![
            crate::persistence::PetInventoryItemRecord {
                id: 1, self_id: 1060, name: "Healing Potion".to_string(), amount: 1, enchant: 0, equipped: false,
            },
            crate::persistence::PetInventoryItemRecord {
                id: 2, self_id: 1061, name: "Greater Healing Potion".to_string(), amount: 1, enchant: 0, equipped: false,
            },
            crate::persistence::PetInventoryItemRecord {
                id: 3, self_id: 1062, name: "Haste Potion".to_string(), amount: 1, enchant: 0, equipped: false,
            },
            crate::persistence::PetInventoryItemRecord {
                id: 4, self_id: 1063, name: "Alacrity Potion".to_string(), amount: 1, enchant: 0, equipped: false,
            },
            crate::persistence::PetInventoryItemRecord {
                id: 5, self_id: 1064, name: "Antidote".to_string(), amount: 1, enchant: 0, equipped: false,
            },
        ];
        let mut wolf_tmpl = runtime.world_data.npc_templates.get(&12077).unwrap().as_ref().clone();
        wolf_tmpl.name = "Wolf".to_string();
        state.npc_world.npcs.insert(
            pet_oid,
            super::super::npc_world::NpcInstance {
                id: pet_oid,
                template: Arc::new(wolf_tmpl),
                blueprint: None,
                head: 0,
                dead: true,
                state_run: true,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: pet_oid,
                flags: l2_hot_world_core::FLAG_NPC | l2_hot_world_core::FLAG_SUMMON,
                hp: 0.0,
                max_hp: 300.0,
                mp: 50.0,
                max_mp: 100.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 0.0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        let mut ps = super::super::summon::SummonState::new_servitor(
            owner_char_id,
            2046,
            super::super::summon::SummonControlMode::Idle,
            false,
            0, 0, 0, 0, 0, 0, 0, -1, 0, 0,
        );
        ps.is_pet = true;
        ps.pet_dead = true;
        ps.pet_level = 15;
        ps.control_item_id = Some(collar_id);
        ps.pet_inventory = orig_inv.clone();
        state.npc_world.summons.insert(pet_oid, ps);
        state.npc_world.owner_to_summon.insert(owner_char_id, pet_oid);

        // Pick a seed that produces at least one drop from `orig_inv`.
        let drop_seed = (1..200u64)
            .find(|&seed| {
                let mut rng = l2_hot_combat_core::CombatRng::new(seed);
                !compute_pet_death_drops(&runtime.world_data, &orig_inv, 5000, 6, 0, false, &mut rng)
                    .is_empty()
            })
            .expect("chaotic pet drop seed");

        // Negative control: inject SQLite save_pet_data failure -> Err, rollback, zero ground items.
        runtime.store.lock().unwrap().conn_execute_for_test(
            "CREATE TRIGGER fail_pet_ins BEFORE INSERT ON pet_data BEGIN SELECT RAISE(ABORT, 'injected'); END; \
             CREATE TRIGGER fail_pet_upd BEFORE UPDATE ON pet_data BEGIN SELECT RAISE(ABORT, 'injected'); END;",
        );
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(drop_seed);
        let mut out = Vec::new();
        let err = drop_pet_items_on_death(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            pet_oid,
            owner_char_id,
            false,
            0.0,
            0.0,
            0.0,
            &mut out,
        )
        .expect_err("save_pet_data failure must return Err");
        assert!(err.contains("failed to save pet_data"), "unexpected error: {err}");
        assert_eq!(state.ground_items.len(), 0, "persist failure must spawn zero ground items");
        assert_eq!(
            state.npc_world.summons[&pet_oid].pet_inventory, orig_inv,
            "persist failure must roll back pet_inventory"
        );

        // Positive control: drop triggers -> retry succeeds, persists reduced inventory, spawns ground items.
        runtime.store.lock().unwrap().conn_execute_for_test(
            "DROP TRIGGER fail_pet_ins; DROP TRIGGER fail_pet_upd;",
        );
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(drop_seed);
        out.clear();
        let dropped = drop_pet_items_on_death(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            pet_oid,
            owner_char_id,
            false,
            0.0,
            0.0,
            0.0,
            &mut out,
        )
        .expect("drop succeeds once persistence works");
        assert!(dropped > 0);
        assert_eq!(state.ground_items.len(), dropped);
        assert_eq!(
            state.npc_world.summons[&pet_oid].pet_inventory.len(),
            orig_inv.len() - dropped
        );
    }

    #[test]
    fn castle_exp_restore_reduces_death_loss_only_in_owned_territory_when_active() {
        use l2_siege_core::rules::CASTLE_FUNC_EXP_RESTORE;
        let (_temp, runtime, conn_id, char_id) = setup_runtime(10, 55_000, 0, 0, false);
        let world_data = Arc::clone(&runtime.world_data);
        let store = Arc::clone(&runtime.store);
        let mut state = runtime.state.lock().unwrap();
        let owner_clan_id = 100_i64;
        let other_clan_id = 200_i64;
        state.sim.sieges.push(super::super::siege::CastleState {
            id: 1,
            name: "Gludio".to_string(),
            starts_at: 0,
            ends_at: 0,
            active: false,
            owner_clan_id: Some(owner_clan_id),
            attacker_clan_id: None,
            tax_percent: 0,
            treasury: 0,
            registrations: Vec::new(),
            score: 0.0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            interval_ms: 86_400_000,
            lead_ms: 3_600_000,
            duration_ms: 7_200_000,
            route: None,
            route_requested: false,
        });
        state.sim.epoch_origin_ms = 1_700_000_000_000;
        let epoch_ms = state.epoch_now_ms();
        assert!(epoch_ms > 0);
        let (gludio_tx, gludio_ty, gludio_tz) = (-18_408_i32, 113_250_i32, -3_000_i32);
        assert_eq!(l2_siege_core::rules::territory_castle_id(gludio_tx, gludio_ty), Some(1));
        assert_eq!(
            super::super::siege::owned_castle_id_at(&state, owner_clan_id, gludio_tx, gludio_ty, gludio_tz),
            None,
            "test point must lie in Gludio territory outside Gludio castle grounds"
        );
        let (aden_tx, aden_ty) = (147_456_i32, 5_834_i32);
        assert_eq!(l2_siege_core::rules::territory_castle_id(aden_tx, aden_ty), Some(5));
        let (outside_x, outside_y) = (-200_000_i32, -200_000_i32);
        assert_eq!(l2_siege_core::rules::territory_castle_id(outside_x, outside_y), None);

        let thresholds = &world_data.static_world.experience().levels;
        let base_loss = c4_death_penalty(
            55_000,
            10,
            state.sim.config.general.max_level,
            thresholds,
            l2_cold_world_core::death::DeathPenaltyContext::default(),
        )
        .exp_lost;
        assert!(base_loss > 0);

        let run_death = |state: &mut WorldState, clan_id: i64, x: i32, y: i32| {
            set_actor_clan(state, conn_id, clan_id);
            {
                let mut st = store.lock().unwrap();
                st.record_experience(char_id, 10, 55_000, 0, true).unwrap();
            }
            let _ = state.hot_world.set_position(char_id as u32, x as f32, y as f32, gludio_tz as f32);
            let mut out = Vec::new();
            let now_ms = state.wall_clock.now_ms() + 10;
            let outcome = on_player_died(
                &world_data,
                &store,
                state,
                conn_id,
                char_id as u32,
                0,
                now_ms,
                &mut out,
            )
            .expect("death outcome");
            let row = store
                .lock()
                .unwrap()
                .fetch_character_death_experience(char_id)
                .unwrap()
                .expect("death row");
            (outcome.exp_lost, row.exp_lost, row.death_context)
        };

        // Active EXP_RESTORE level 3 (35%): records raw exp_lost and castleExpRestorePct=35.
        store
            .lock()
            .unwrap()
            .upsert_castle_function(&crate::persistence::CastleFunctionRow {
                castle_id: 1,
                func_type: CASTLE_FUNC_EXP_RESTORE,
                level: 3,
                lease: 21_000,
                rate: 35,
                end_time: epoch_ms + 60_000,
            })
            .unwrap();
        let (owner_loss, owner_row_loss, owner_ctx) =
            run_death(&mut state, owner_clan_id, gludio_tx, gludio_ty);
        assert_eq!(owner_loss, base_loss, "death must deduct raw unreduced EXP loss");
        assert_eq!(owner_row_loss, base_loss, "death row must store raw unreduced exp_lost");
        assert!(owner_ctx.contains("\"castleExpRestorePct\":35"), "{owner_ctx}");

        // Negative controls: outside owning territory (Aden territory or unmapped) -> 0 bonus.
        let (aden_loss, _, aden_ctx) = run_death(&mut state, owner_clan_id, aden_tx, aden_ty);
        assert_eq!(aden_loss, base_loss);
        assert!(aden_ctx.contains("\"castleExpRestorePct\":0"), "{aden_ctx}");
        let (outside_loss, _, outside_ctx) =
            run_death(&mut state, owner_clan_id, outside_x, outside_y);
        assert_eq!(outside_loss, base_loss);
        assert!(outside_ctx.contains("\"castleExpRestorePct\":0"), "{outside_ctx}");

        // Negative controls: non-owner clan and clanless inside Gludio territory -> 0 bonus.
        let (other_loss, _, other_ctx) =
            run_death(&mut state, other_clan_id, gludio_tx, gludio_ty);
        assert_eq!(other_loss, base_loss);
        assert!(other_ctx.contains("\"castleExpRestorePct\":0"), "{other_ctx}");
        let (clanless_loss, _, clanless_ctx) = run_death(&mut state, 0, gludio_tx, gludio_ty);
        assert_eq!(clanless_loss, base_loss);
        assert!(clanless_ctx.contains("\"castleExpRestorePct\":0"), "{clanless_ctx}");

        // Negative controls: expired, rate=0, and deleted/disabled function -> 0 bonus.
        store
            .lock()
            .unwrap()
            .upsert_castle_function(&crate::persistence::CastleFunctionRow {
                castle_id: 1,
                func_type: CASTLE_FUNC_EXP_RESTORE,
                level: 3,
                lease: 21_000,
                rate: 35,
                end_time: epoch_ms,
            })
            .unwrap();
        let (expired_loss, _, expired_ctx) =
            run_death(&mut state, owner_clan_id, gludio_tx, gludio_ty);
        assert_eq!(expired_loss, base_loss);
        assert!(expired_ctx.contains("\"castleExpRestorePct\":0"), "{expired_ctx}");

        store
            .lock()
            .unwrap()
            .upsert_castle_function(&crate::persistence::CastleFunctionRow {
                castle_id: 1,
                func_type: CASTLE_FUNC_EXP_RESTORE,
                level: 0,
                lease: 0,
                rate: 0,
                end_time: epoch_ms + 60_000,
            })
            .unwrap();
        let (zero_loss, _, zero_ctx) = run_death(&mut state, owner_clan_id, gludio_tx, gludio_ty);
        assert_eq!(zero_loss, base_loss);
        assert!(zero_ctx.contains("\"castleExpRestorePct\":0"), "{zero_ctx}");

        store.lock().unwrap().delete_castle_function(1, CASTLE_FUNC_EXP_RESTORE).unwrap();
        let (deleted_loss, _, deleted_ctx) =
            run_death(&mut state, owner_clan_id, gludio_tx, gludio_ty);
        assert_eq!(deleted_loss, base_loss);
        assert!(deleted_ctx.contains("\"castleExpRestorePct\":0"), "{deleted_ctx}");

        // Non-stacking check with Resurrection: active castle 50% + 70% Res = 30% net loss (NOT 15%).
        store
            .lock()
            .unwrap()
            .upsert_castle_function(&crate::persistence::CastleFunctionRow {
                castle_id: 1,
                func_type: CASTLE_FUNC_EXP_RESTORE,
                level: 4,
                lease: 30_000,
                rate: 50,
                end_time: epoch_ms + 60_000,
            })
            .unwrap();
        let (raw_loss, stored_loss, ctx50) =
            run_death(&mut state, owner_clan_id, gludio_tx, gludio_ty);
        assert_eq!(raw_loss, base_loss);
        assert_eq!(stored_loss, base_loss);
        assert!(ctx50.contains("\"castleExpRestorePct\":50"), "{ctx50}");
        let mut res_out = Vec::new();
        let restored = restore_on_resurrection(
            &world_data,
            &store,
            &mut state,
            conn_id,
            char_id,
            70.0,
            &mut res_out,
        )
        .expect("resurrection must restore against raw exp_lost");
        let expected_after_res = l2_cold_world_core::resurrect::death_restoration(
            base_loss,
            55_000,
            55_000 - base_loss,
            70.0,
        )
        .total_exp;
        assert_eq!(restored.total_exp, expected_after_res);
        assert_eq!(
            55_000 - restored.total_exp,
            base_loss - restored.restored_exp,
            "70% Res with Castle 50% must leave ~30% net loss, not ~15%"
        );
        let pct_kept_loss = ((55_000 - restored.total_exp) as f64) / (base_loss as f64);
        assert!(
            (pct_kept_loss - 0.30).abs() < 0.02,
            "expected ~30% net loss after 70% Res, got {pct_kept_loss:.4}"
        );
    }
}
