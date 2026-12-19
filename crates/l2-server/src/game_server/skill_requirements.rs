//! Active-skill requirements gating for `SkillUse` (`Attack.skillUseConditionFailure`):
//! weapon mask, shield, C4 sonic/force charges, HP%/standing conditions and
//! item/`createItem` materials, plus the sonic/force charge lifecycle
//! (`ChargeLifecycle`: ten-minute expiry, consumption, `EtcStatusUpdate`).

use l2_c4_protocol::game_responses::{encode_action_failed, encode_speak};
use l2_c4_protocol::social_responses::encode_etc_status_update;
use l2_hot_world_core::FLAG_ALIVE;
use l2_skills_core::lifecycle::{
    next_charge_add, next_charge_consume, CHARGE_EXPIRY_MS as CORE_CHARGE_EXPIRY_MS,
};
use l2_skills_core::skill_rules::{resolve_rule, SkillSemantic};
use l2_skills_core::weapon_mask::compute_weapon_mask;

use super::*;

pub(super) const CHARGE_EXPIRY_MS: u64 = CORE_CHARGE_EXPIRY_MS;

/// Gear terms of `SkillRequirements.weaponMaskFor` / `ToggleSkills.matchesRequirements`.
#[derive(Clone, Debug)]
pub(super) struct GearRequirementContext {
    pub weapon_mask: i32,
    pub has_shield: bool,
}

impl GearRequirementContext {
    pub(super) fn from_actor(world_data: &LoadedWorldData, actor: &PlayerActorView) -> Self {
        let item_kind = |slot: usize| -> &str {
            let self_id = actor.paperdoll[slot].self_id;
            if self_id <= 0 {
                return "";
            }
            world_data
                .static_world
                .get_item_meta(self_id as u32)
                .map(|meta| meta.kind.as_str())
                .unwrap_or("")
        };
        // Paperdoll slots are C4 equipment slots: 7 one-handed weapon, 8 shield,
        // 14 two-handed weapon. The view picks slot 7 before 14, so mirror it.
        let (weapon_kind, weapon_slot) = if actor.paperdoll[7].id != 0 {
            (item_kind(7), Some(7))
        } else if actor.paperdoll[14].id != 0 {
            (item_kind(14), Some(14))
        } else {
            ("", None)
        };
        let mut has_shield = false;
        for (slot, slot_item) in actor.paperdoll.iter().enumerate() {
            if slot_item.id != 0 && item_kind(slot) == "Armor.Shield" {
                has_shield = true;
            }
        }
        Self {
            weapon_mask: compute_weapon_mask(weapon_kind, weapon_slot, has_shield),
            has_shield,
        }
    }
}

/// Inventory count of `item_id` for `char_id` (sum of matching stacks).
fn inventory_item_count(store: &Arc<Mutex<WorldStore>>, char_id: i64, item_id: u32) -> i64 {
    let Ok(st) = store.lock() else {
        return 0;
    };
    let Some(ch) = st.character_by_id(char_id) else {
        return 0;
    };
    ch.items
        .iter()
        .filter(|item| item.self_id == item_id)
        .map(|item| item.amount.max(0))
        .sum()
}

/// Requirement failure text for using `semantic` as the current actor, mirroring
/// `Attack.skillUseConditionFailure` order and messages.
///
/// Residual (outside this issue's scope): `condition.elementalSeeds` needs the
/// seed effects (1285-1287) that the native server does not apply yet, and
/// `clanLeader`/`siegeAttacker` are the siege runtime's own cast gate.
#[allow(clippy::too_many_arguments)]
fn requirement_failure_text(
    store: &Arc<Mutex<WorldStore>>,
    actor: &PlayerActorView,
    actor_hp: f64,
    actor_max_hp: f64,
    charges: i32,
    semantic: &SkillSemantic,
    level_def: &crate::data_loader::SkillLevelDef,
    gear: &GearRequirementContext,
    char_id: i64,
) -> Option<String> {
    let requires = semantic.requires.as_ref();
    let required_charges = requires.and_then(|r| r.charges).unwrap_or(0).max(0);
    if required_charges > charges.max(0) {
        return Some("Not enough charges.".to_string());
    }
    if let Some(mask) = requires.and_then(|r| r.weapons_allowed) {
        if mask != 0 && (mask & gear.weapon_mask) == 0 {
            return Some("Incorrect weapon.".to_string());
        }
    }
    if requires.is_some_and(|r| r.item_kind == Some("shield") || r.shield == Some(true))
        && !gear.has_shield
    {
        return Some("A shield must be equipped.".to_string());
    }
    if let Some(condition) = semantic.condition {
        if condition.actor_standing == Some(true) && actor.seated {
            return Some("Cannot use while sitting.".to_string());
        }
        if let Some(at_most) = condition.actor_hp_percent_at_most {
            if actor_max_hp > 0.0 && actor_hp / actor_max_hp * 100.0 > at_most {
                return Some(format!(
                    "Can only be used when one's own remaining HP is {at_most}% or less."
                ));
            }
        }
    }
    if semantic.skill_type != "summon" {
        let item_id = semantic
            .item_consume_id
            .filter(|id| *id > 0.0)
            .map(|id| id as u32)
            .unwrap_or_else(|| level_def.item_id.max(0) as u32);
        let count = semantic
            .item_consume_count
            .map(|count| count.max(0.0) as i64)
            .unwrap_or_else(|| i64::from(level_def.item_count.max(0)));
        if item_id > 0 && count > 0 && inventory_item_count(store, char_id, item_id) < count {
            return Some("Not enough required items.".to_string());
        }
    }
    None
}

/// Resolves and checks the active skill's requirements for an in-world, live actor.
/// Returns `Some(message)` when the request must be rejected before the cast.
pub(super) fn active_skill_requirement_failure(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    conn_id: u64,
    skill_id: i32,
) -> Option<String> {
    let session = state.sessions.get(&conn_id)?;
    if session.phase != ConnPhase::InWorld {
        return None;
    }
    let actor = session.actor.as_ref()?;
    let player_id = actor.char_id as u32;
    let snap = state.hot_world.get_entity(player_id)?;
    if (snap.flags & FLAG_ALIVE) == 0 {
        return None;
    }
    let (level, _def, level_def, semantic) = super::skills::resolve_known_skill(world_data, session, skill_id)?;
    if semantic.operate_type.as_deref() == Some("toggle") {
        // Toggle activation has its own (smaller) requirement set in toggle_skills.
        return None;
    }
    let gear = GearRequirementContext::from_actor(world_data, actor);
    let _ = level;
    requirement_failure_text(
        store,
        actor,
        f64::from(snap.hp),
        f64::from(snap.max_hp),
        session.charges,
        &semantic,
        level_def,
        &gear,
        actor.char_id,
    )
}

/// `handle_skill_use_request` hook: sends `ActionFailed` + `Speak` on a failed
/// requirement check and reports whether the request was consumed.
pub(super) fn reject_if_unmet(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(message) = active_skill_requirement_failure(world_data, store, state, conn_id, skill_id) else {
        return false;
    };
    let Some((player_id, actor_name)) = state.sessions.get(&conn_id).and_then(|s| {
        s.actor
            .as_ref()
            .map(|a| (a.char_id as i32, a.name.clone()))
    }) else {
        return false;
    };
    // Attack.rejectSkillUseCondition sends ActionFailed first, then Speak.
    let fail = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
    let speak = encode_speak(player_id, 0, &actor_name, &message);
    queue_send(&mut state.sessions, conn_id, &speak, outbound);
    true
}

// ---------------------------------------------------------------------------
// C4 sonic/force charges (`ChargeLifecycle`)
// ---------------------------------------------------------------------------

/// `EtcStatusUpdate` carrying the actor's current charge count.
pub(super) fn notify_charges(state: &mut WorldState, conn_id: u64, outbound: &mut Vec<OutboundCmd>) {
    let Some((charges, expertise_penalty)) = state
        .sessions
        .get(&conn_id)
        .map(|s| (s.charges.max(0), i32::from(s.expertise_penalty > 0)))
    else {
        return;
    };
    let pkt = encode_etc_status_update(charges, 0, 0, 0, expertise_penalty);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

/// `ChargeLifecycle.increase`: +`amount` capped at `max_charges` (0 = uncapped);
/// the first charge starts the 10-minute stack deadline.
pub(super) fn grant_charges(
    state: &mut WorldState,
    conn_id: u64,
    amount: i32,
    max_charges: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> i32 {
    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return 0;
    };
    let previous = session.charges.max(0);
    let next = next_charge_add(session.charges, amount, max_charges);
    if next == previous {
        return previous;
    }
    session.charges = next;
    if previous == 0 && next > 0 {
        session.charges_expire_at_ms = now_ms.saturating_add(CHARGE_EXPIRY_MS);
    }
    notify_charges(state, conn_id, outbound);
    next
}

/// `ChargeLifecycle.consume`: returns `(ok, previous_count)`; when the last
/// charge is spent the stack deadline is cancelled.
pub(super) fn consume_charges(
    state: &mut WorldState,
    conn_id: u64,
    amount: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> (bool, i32) {
    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return (false, 0);
    };
    let previous = session.charges.max(0);
    let (ok, next) = next_charge_consume(session.charges, amount);
    if !ok {
        return (false, previous);
    }
    let required = amount.max(0);
    session.charges = next;
    if next == 0 {
        session.charges_expire_at_ms = 0;
    }
    if required > 0 {
        notify_charges(state, conn_id, outbound);
    }
    (true, previous)
}

/// `ChargeLifecycle.clear` on death.
pub(super) fn clear_charges(state: &mut WorldState, conn_id: u64, outbound: &mut Vec<OutboundCmd>) {
    let previous = match state.sessions.get_mut(&conn_id) {
        Some(session) => {
            let previous = session.charges.max(0);
            session.charges = 0;
            session.charges_expire_at_ms = 0;
            previous
        }
        None => return,
    };
    if previous > 0 {
        notify_charges(state, conn_id, outbound);
    }
}

/// Expires charge stacks ten minutes after the first charge (`ChargeLifecycle`)
/// and clears them on death (`Die.js` `ChargeLifecycle.clear`).
pub(super) fn tick_charges(state: &mut WorldState, now_ms: u64, outbound: &mut Vec<OutboundCmd>) {
    let dead: Vec<u64> = state
        .sessions
        .iter()
        .filter(|(_, session)| {
            session.phase == ConnPhase::InWorld
                && session.charges > 0
                && state
                    .hot_world
                    .get_entity(session.actor.as_ref().map(|a| a.char_id as u32).unwrap_or(0))
                    .is_some_and(|snap| (snap.flags & FLAG_ALIVE) == 0)
        })
        .map(|(&conn_id, _)| conn_id)
        .collect();
    for conn_id in dead {
        clear_charges(state, conn_id, outbound);
    }
    let mut expired = Vec::new();
    for (&conn_id, session) in &state.sessions {
        if session.phase != ConnPhase::InWorld {
            continue;
        }
        if session.charges > 0
            && session.charges_expire_at_ms > 0
            && now_ms >= session.charges_expire_at_ms
        {
            expired.push(conn_id);
        }
    }
    for conn_id in expired {
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.charges = 0;
            session.charges_expire_at_ms = 0;
        }
        notify_charges(state, conn_id, outbound);
    }
}

/// `C4SkillEffects` charge-spender damage multiplier: `0.8 + 0.201 * charges`.
#[inline]
pub(super) fn charge_damage_multiplier(charge_count: i32) -> f64 {
    0.8 + 0.201 * f64::from(charge_count.max(0))
}

/// `ToggleSkills.matchesRequirements`: weapon mask and shield terms shared by
/// toggle activation and equipment-change sync (`ToggleSkills.syncEquipment`).
pub(super) fn toggle_requirements_met(
    world_data: &LoadedWorldData,
    actor: &PlayerActorView,
    semantic: &SkillSemantic,
) -> bool {
    let gear = GearRequirementContext::from_actor(world_data, actor);
    let requires = semantic.requires.as_ref();
    let weapon_ok = match requires.and_then(|r| r.weapons_allowed) {
        Some(mask) if mask != 0 => (mask & gear.weapon_mask) != 0,
        _ => true,
    };
    let shield_ok = !requires
        .is_some_and(|r| r.item_kind == Some("shield") || r.shield == Some(true))
        || gear.has_shield;
    weapon_ok && shield_ok
}

/// `C4SkillEffects` CREATE_ITEM branch (`applyCreateItem`): consume the material
/// stack (`itemConsumeId`/`itemConsumeCount`), award the created product
/// (`createItemId`/`createItemCount`) and refresh `ItemsList` / `UserInfo`.
#[allow(clippy::too_many_arguments)]
/// Resolves a createItem skill's `(material_id, material_count, product_id,
/// product_count)` from the C4 rule (falling back to the level definition).
fn resolve_create_item_spec(
    world_data: &LoadedWorldData,
    cast: &PlayerActiveCast,
) -> Option<(u32, i64, u32, i64)> {
    let def = world_data.skill_def(cast.skill_id)?;
    let level_def = def.resolve_level_def(cast.skill_level)?;
    let semantic = resolve_rule(
        cast.skill_id as i32,
        level_def.level,
        &def.name,
        level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    let item_id = semantic
        .item_consume_id
        .filter(|id| *id > 0.0)
        .map(|id| id as u32)
        .unwrap_or_else(|| level_def.item_id.max(0) as u32);
    let item_count = semantic
        .item_consume_count
        .map(|count| count.max(1.0) as i64)
        .unwrap_or_else(|| i64::from(level_def.item_count.max(1)));
    let created_id = semantic
        .create_item_id
        .filter(|id| *id > 0.0)
        .map(|id| id as u32)
        .unwrap_or(0);
    let created_count = semantic
        .create_item_count
        .map(|count| count.max(0.0) as i64)
        .unwrap_or(0);
    if item_id == 0 || item_count <= 0 || created_id == 0 || created_count <= 0 {
        return None;
    }
    Some((item_id, item_count, created_id, created_count))
}

/// Re-checks createItem material availability before the landing payment. The
/// cast start already validated requirements; this guards a material stack that
/// vanished mid-cast so MP is not spent on an item that cannot be created.
pub(super) fn create_item_material_available(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    player_id: u32,
    cast: &PlayerActiveCast,
) -> bool {
    let Some((item_id, item_count, _, _)) = resolve_create_item_spec(world_data, cast) else {
        return false;
    };
    let Ok(st) = store.lock() else {
        return false;
    };
    let Some(ch) = st.character_by_id(i64::from(player_id)) else {
        return false;
    };
    ch.items
        .iter()
        .any(|item| item.self_id == item_id && item.amount >= item_count)
}

pub(super) fn apply_create_item(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    cast: &PlayerActiveCast,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((item_id, item_count, created_id, created_count)) =
        resolve_create_item_spec(world_data, cast)
    else {
        return false;
    };
    let material_stackable = world_data
        .item_wire
        .get(&item_id)
        .map(|wire| wire.stackable)
        .unwrap_or(true);
    // Backpack.deleteItem: consume the source stack, then send ItemsList.
    let after_consume = {
        let Ok(mut st) = store.lock() else {
            return false;
        };
        let Some(ch) = st.character_by_id(i64::from(player_id)) else {
            return false;
        };
        let Some(row_id) = ch
            .items
            .iter()
            .find(|item| item.self_id == item_id && item.amount >= item_count)
            .map(|item| item.id)
        else {
            return false;
        };
        if st
            .consume_item(i64::from(player_id), row_id, item_count, material_stackable)
            .is_err()
        {
            return false;
        }
        match st.character_by_id(i64::from(player_id)) {
            Some(ch) => ch.items,
            None => return false,
        }
    };
    let consume_pkt = build_items_list_sorted_packet(false, &after_consume);
    queue_send(&mut state.sessions, conn_id, &consume_pkt, outbound);
    // Backpack.deleteItem -> syncActorLoad: refresh the self load, then send the
    // load StatusUpdate before the award (UserInfo -> ItemsList) packets.
    super::items::refresh_actor_equipment_and_stats(
        world_data, store, state, conn_id, false, false, false, outbound,
    );
    super::client_requests::send_self_load_status_update(state, conn_id, outbound);
    let created_stackable = world_data
        .item_wire
        .get(&created_id)
        .map(|wire| wire.stackable)
        .unwrap_or(true);
    let created_slot = world_data
        .item_wire
        .get(&created_id)
        .map(|wire| wire.slot as i32)
        .unwrap_or(0);
    let created_name = world_data
        .item_wire
        .get(&created_id)
        .map(|wire| wire.name.clone())
        .unwrap_or_default();
    // World.purchaseItem: award the product, then UserInfo -> ItemsList.
    let added = {
        let Ok(mut st) = store.lock() else {
            return false;
        };
        st.add_item(
            i64::from(player_id),
            crate::persistence::AddItemSpec {
                self_id: created_id,
                name: created_name,
                amount: created_count,
                enchant: 0,
                slot: created_slot,
                stackable: created_stackable,
            },
        )
    };
    if added.is_err() {
        return false;
    }
    super::items::refresh_actor_equipment_and_stats(
        world_data, store, state, conn_id, true, false, true, outbound,
    );
    true
}
