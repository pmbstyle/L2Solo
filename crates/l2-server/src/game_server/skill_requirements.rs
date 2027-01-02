//! Active-skill requirements gating for `SkillUse` (`Attack.skillUseConditionFailure`):
//! weapon mask, shield, C4 sonic/force charges, HP%/standing conditions and
//! item/`createItem` materials, plus the sonic/force charge lifecycle
//! (`ChargeLifecycle`: ten-minute expiry, consumption, `EtcStatusUpdate`).

use l2_c4_protocol::game_responses::{encode_action_failed, encode_speak};
use l2_c4_protocol::social_responses::encode_etc_status_update;
use l2_hot_world_core::FLAG_ALIVE;
use l2_skills_core::lifecycle::{
    alignment_requirement_for_skill, check_level_range_for_skill, check_sex_satisfied,
    clear_charges_state, evaluate_active_skill_requirements, firecracker_clearance_for_skill,
    firecracker_clearance_ok, home_requirement_for_skill, next_charge_add, next_charge_consume,
    required_sex_for_skill, requires_wyvern_mount, resolve_create_item_outcome,
    SkillRequirementInput, SkillRequirementState, CHARGE_EXPIRY_MS as CORE_CHARGE_EXPIRY_MS,
};
use l2_skills_core::skill_rules::{resolve_rule, SkillSemantic};
use l2_skills_core::weapon_mask::compute_weapon_mask;

use super::*;

pub(super) const CHARGE_EXPIRY_MS: u64 = CORE_CHARGE_EXPIRY_MS;

/// Gear terms of `SkillRequirements.weaponMaskFor` / `ToggleSkills.matchesRequirements`.
#[derive(Clone, Debug)]
pub(in crate::game_server) struct GearRequirementContext {
    pub weapon_mask: i32,
    #[cfg_attr(not(feature = "bots"), allow(dead_code))]
    pub weapon_kind: String,
    pub has_shield: bool,
}

impl GearRequirementContext {
    pub(in crate::game_server) fn from_actor(
        world_data: &LoadedWorldData,
        actor: &PlayerActorView,
    ) -> Self {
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
            weapon_kind: l2_skills_core::weapon_mask::weapon_type(weapon_kind, weapon_slot),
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

#[derive(Clone, Copy, Debug, Default)]
struct ExtendedRequirementContext {
    skill_level: i32,
    actor_karma: i32,
    target_level: i32,
    on_wyvern: bool,
    has_castle: bool,
    has_clan_hall: bool,
    firecracker_open_sky: bool,
}

/// Requirement failure text for using `semantic` as the current actor, delegating
/// check order and messages to `l2_skills_core::lifecycle::evaluate_active_skill_requirements`
/// (`Attack.skillUseConditionFailure` order: items/materials before weapon/shield/standing/HP%).
///
/// Residual (outside this issue's scope): `condition.elementalSeeds` needs the
/// seed effects (1285-1287) that the native server does not apply yet, and
/// `clanLeader`/`siegeAttacker` are the siege runtime's own cast gate.
#[allow(clippy::too_many_arguments)]
fn requirement_failure_text(
    store: &Arc<Mutex<WorldStore>>,
    actor_seated: bool,
    actor_hp: f64,
    actor_max_hp: f64,
    charges: i32,
    elemental_seed_count: usize,
    in_restricted_territory: bool,
    ext: ExtendedRequirementContext,
    skill_id: i32,
    semantic: &SkillSemantic,
    level_def: &crate::data_loader::SkillLevelDef,
    gear: &GearRequirementContext,
    char_id: i64,
) -> Option<String> {
    let requires = semantic.requires.as_ref();
    let is_create_item = semantic.skill_type == "createItem";
    let (item_id, required_count) = if semantic.skill_type != "summon" {
        let id = semantic
            .item_consume_id
            .filter(|id| *id > 0.0)
            .map(|id| id as u32)
            .unwrap_or_else(|| level_def.item_id.max(0) as u32);
        let count = semantic
            .item_consume_count
            .map(|count| count.max(0.0) as i64)
            .unwrap_or_else(|| i64::from(level_def.item_count.max(0)));
        (id, count)
    } else {
        (0, 0)
    };
    let available = if item_id > 0 && required_count > 0 {
        inventory_item_count(store, char_id, item_id)
    } else {
        0
    };
    let state = SkillRequirementState {
        hp: actor_hp,
        max_hp: actor_max_hp,
        item_count: if is_create_item { 0 } else { available },
        material_count: if is_create_item { available } else { 0 },
        charges,
        weapon_mask: gear.weapon_mask,
        has_shield: gear.has_shield,
        seated: actor_seated,
        elemental_seeds: elemental_seed_count >= 2,
        in_restricted_territory,
        on_wyvern: ext.on_wyvern,
        actor_karma: ext.actor_karma,
        target_level: ext.target_level,
        has_castle: ext.has_castle,
        has_clan_hall: ext.has_clan_hall,
        firecracker_open_sky: ext.firecracker_open_sky,
        ..SkillRequirementState::default()
    };
    let req = SkillRequirementInput {
        generic_reagent: !is_create_item && item_id > 0 && required_count > 0,
        item_count: if is_create_item { 0 } else { required_count },
        create_item_material: is_create_item && item_id > 0 && required_count > 0,
        material_count: if is_create_item { required_count } else { 0 },
        charges: requires.and_then(|r| r.charges).unwrap_or(0).max(0),
        weapons_allowed: requires.and_then(|r| r.weapons_allowed),
        shield: requires.is_some_and(|r| r.item_kind == Some("shield") || r.shield == Some(true)),
        standing: semantic.condition.and_then(|c| c.actor_standing) == Some(true),
        hp_percent_at_most: semantic.condition.and_then(|c| c.actor_hp_percent_at_most),
        elemental_seeds: semantic.condition.is_some_and(|c| !c.elemental_seeds.is_empty()),
        not_territory: l2_skills_core::lifecycle::has_escape_not_territory_cond(skill_id),
        require_wyvern: requires_wyvern_mount(skill_id),
        alignment_chaotic: alignment_requirement_for_skill(skill_id),
        home: home_requirement_for_skill(skill_id),
        level_range: check_level_range_for_skill(skill_id, ext.skill_level),
        firecracker_clearance: firecracker_clearance_for_skill(skill_id).is_some(),
        ..SkillRequirementInput::default()
    };
    if semantic.skill_type == "charge" {
        let max_charges = semantic
            .max_charges
            .unwrap_or(level_def.power)
            .max(0.0)
            .round() as i32;
        if max_charges > 0 && charges >= max_charges {
            return Some(SYSMSG_FORCE_MAX_MARKER.to_string());
        }
    }
    evaluate_active_skill_requirements(&state, &req).map(|f| f.message)
}

/// Evaluates the item-triggered operate conditions (`op_alignment`, `op_home`,
/// `check_level`, `op_use_firecracker`) shared by active-skill casts and
/// consumable skill items (`items.rs::on_use_consumable_skill_item`).
fn evaluate_item_and_env_conds(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: i32,
    skill_level: i32,
) -> Option<String> {
    let (char_id, actor_level, actor_karma, mount_npc_id, target_sel) = {
        let session = state.sessions.get(&conn_id)?;
        if session.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = session.actor.as_ref()?;
        (
            actor.char_id,
            actor.level,
            actor.karma,
            session.mount_npc_id,
            session.target_id.and_then(|id| u32::try_from(id).ok()),
        )
    };
    let player_id = u32::try_from(char_id).ok()?;
    let snap = state.hot_world.get_entity(player_id)?;
    let (has_castle, has_clan_hall) = if home_requirement_for_skill(skill_id).is_some() {
        super::siege::actor_home_ownership(store, state, conn_id)
    } else {
        (false, false)
    };
    let firecracker_open_sky = if let Some(clearance) = firecracker_clearance_for_skill(skill_id) {
        let px = f64_to_i32(f64::from(snap.x));
        let py = f64_to_i32(f64::from(snap.y));
        let pz = f64_to_i32(f64::from(snap.z));
        let has_ceiling = state.geodata.has_ceiling_within(px, py, pz, clearance);
        firecracker_clearance_ok(has_ceiling)
    } else {
        true
    };
    let is_self_target = skill_id == 2168
        || u32::try_from(skill_id)
            .ok()
            .and_then(|sid| world_data.skill_def(sid))
            .and_then(|def| {
                let lv = def.resolve_level_def(skill_level)?;
                Some(resolve_rule(
                    skill_id,
                    lv.level,
                    &def.name,
                    lv.power,
                    f64::from(def.buff),
                    def.spell,
                    f64::from(def.distance),
                ))
            })
            .is_some_and(|sem| sem.target == "self");
    let target_level = if !is_self_target && check_level_range_for_skill(skill_id, skill_level).is_some() {
        target_sel
            .and_then(|tid| {
                state
                    .char_to_conn
                    .get(&i64::from(tid))
                    .and_then(|tc| state.sessions.get(tc))
                    .and_then(|s| s.actor.as_ref().map(|a| a.level))
                    .or_else(|| state.npc_world.npcs.get(&tid).map(|n| n.template.level))
            })
            .unwrap_or(actor_level)
    } else {
        actor_level
    };
    if let Some(required_sex) = required_sex_for_skill(skill_id) {
        let actual_sex = store
            .lock()
            .ok()
            .and_then(|st| st.character_by_id(char_id).map(|ch| ch.sex));
        if !actual_sex.is_some_and(|sex| check_sex_satisfied(required_sex, sex)) {
            return Some("This item cannot be used by your character's gender.".to_string());
        }
    }
    let req_state = SkillRequirementState {
        hp: f64::from(snap.hp),
        max_hp: f64::from(snap.max_hp),
        on_wyvern: mount_npc_id == l2_siege_core::rules::WYVERN_NPC_ID,
        actor_karma,
        target_level,
        has_castle,
        has_clan_hall,
        firecracker_open_sky,
        ..SkillRequirementState::default()
    };
    let req = SkillRequirementInput {
        require_wyvern: requires_wyvern_mount(skill_id),
        alignment_chaotic: alignment_requirement_for_skill(skill_id),
        home: home_requirement_for_skill(skill_id),
        level_range: check_level_range_for_skill(skill_id, skill_level),
        firecracker_clearance: firecracker_clearance_for_skill(skill_id).is_some(),
        ..SkillRequirementInput::default()
    };
    evaluate_active_skill_requirements(&req_state, &req).map(|f| f.message)
}

/// Validates item-triggered skill operate conditions before consuming the item
/// (`items.rs::on_use_consumable_skill_item`). Sends `ActionFailed` + `Speak`
/// when rejected and returns `true`.
pub(super) fn reject_item_skill_cond_if_unmet(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: i32,
    skill_level: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(message) =
        evaluate_item_and_env_conds(world_data, store, state, conn_id, skill_id, skill_level)
    else {
        return false;
    };
    let Some((player_id, actor_name)) = state.sessions.get(&conn_id).and_then(|s| {
        let a = s.actor.as_ref()?;
        Some((i32::try_from(a.char_id).ok()?, a.name.clone()))
    }) else {
        return false;
    };
    let fail = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
    let speak = encode_speak(player_id, 0, &actor_name, &message);
    queue_send(&mut state.sessions, conn_id, &speak, outbound);
    true
}

/// Resolves and checks the active skill's requirements for an in-world, live actor.
/// Returns `Some(message)` when the request must be rejected before the cast.
pub(super) fn active_skill_requirement_failure(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: i32,
) -> Option<String> {
    let (level, level_def_owned, semantic, gear, char_id, actor_seated, actor_karma, actor_level, charges, seed_count, in_restricted_territory, snap_hp, snap_max_hp, snap_x, snap_y, snap_z, mount_npc_id) = {
        let session = state.sessions.get(&conn_id)?;
        if session.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = session.actor.as_ref()?;
        let player_id = u32::try_from(actor.char_id).ok()?;
        let snap = state.hot_world.get_entity(player_id)?;
        if (snap.flags & FLAG_ALIVE) == 0 {
            return None;
        }
        let (level, _def, level_def, semantic) =
            super::skills::resolve_known_skill(world_data, session, skill_id)?;
        if semantic.operate_type.as_deref() == Some("toggle") {
            // Toggle activation has its own (smaller) requirement set in toggle_skills.
            return None;
        }
        if let Some(cond) = semantic.condition.as_ref() {
            if !cond.elemental_seeds.is_empty()
                && !l2_skills_core::lifecycle::elemental_seeds_satisfied(
                    &session.elemental_seeds,
                    state.wall_clock.now_ms(),
                    cond.elemental_seeds,
                )
            {
                return Some("Not enough elemental seeds.".to_string());
            }
        }
        let gear = GearRequirementContext::from_actor(world_data, actor);
        let now_ms = state.wall_clock.now_ms();
        let seed_count = session
            .elemental_seeds
            .iter()
            .filter(|(_, exp)| *exp > now_ms)
            .count()
            .max(super::effects::active_elemental_seed_count(&session.effects, now_ms));
        let in_restricted_territory = l2_skills_core::lifecycle::is_in_escape_restricted_territory(
            f64_to_i32(f64::from(snap.x)),
            f64_to_i32(f64::from(snap.y)),
            f64_to_i32(f64::from(snap.z)),
        );
        (
            level,
            level_def.clone(),
            semantic,
            gear,
            actor.char_id,
            actor.seated,
            actor.karma,
            actor.level,
            session.charges,
            seed_count,
            in_restricted_territory,
            f64::from(snap.hp),
            f64::from(snap.max_hp),
            f64_to_i32(f64::from(snap.x)),
            f64_to_i32(f64::from(snap.y)),
            f64_to_i32(f64::from(snap.z)),
            session.mount_npc_id,
        )
    };
    let (has_castle, has_clan_hall) = if home_requirement_for_skill(skill_id).is_some() {
        super::siege::actor_home_ownership(store, state, conn_id)
    } else {
        (false, false)
    };
    let firecracker_open_sky = if let Some(clearance) = firecracker_clearance_for_skill(skill_id) {
        let has_ceiling = state
            .geodata
            .has_ceiling_within(snap_x, snap_y, snap_z, clearance);
        firecracker_clearance_ok(has_ceiling)
    } else {
        true
    };
    let target_level = if semantic.target != "self"
        && skill_id != 2168
        && check_level_range_for_skill(skill_id, level).is_some()
    {
        state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.target_id.and_then(|id| u32::try_from(id).ok()))
            .and_then(|tid| {
                state
                    .char_to_conn
                    .get(&i64::from(tid))
                    .and_then(|tc| state.sessions.get(tc))
                    .and_then(|s| s.actor.as_ref().map(|a| a.level))
                    .or_else(|| state.npc_world.npcs.get(&tid).map(|n| n.template.level))
            })
            .unwrap_or(actor_level)
    } else {
        actor_level
    };
    let ext = ExtendedRequirementContext {
        skill_level: level,
        actor_karma,
        target_level,
        on_wyvern: mount_npc_id == l2_siege_core::rules::WYVERN_NPC_ID,
        has_castle,
        has_clan_hall,
        firecracker_open_sky,
    };
    if let Some(msg) = requirement_failure_text(
        store,
        actor_seated,
        snap_hp,
        snap_max_hp,
        charges,
        seed_count,
        in_restricted_territory,
        ext,
        skill_id,
        &semantic,
        &level_def_owned,
        &gear,
        char_id,
    ) {
        return Some(msg);
    }
    let arrow_check = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .and_then(|actor| bow_skill_arrow_item(world_data, actor, &semantic));
    if let Some(arrow_id) = arrow_check
        && inventory_item_count(store, char_id, arrow_id) < 1
    {
        return Some("You do not have enough arrows.".to_string());
    }
    None
}

/// Returns `true` when `item_id` is a canonical C4 arrow item (`ARROW_BY_RANK`).
pub(super) fn is_arrow_item_id(item_id: u32) -> bool {
    l2_hot_combat_core::shots::ARROW_BY_RANK
        .iter()
        .any(|&(_, id)| id == item_id)
}

pub(super) fn requires_bow_arrow(semantic: &SkillSemantic) -> bool {
    semantic.requires.as_ref().and_then(|r| r.weapons_allowed) == Some(32)
        && semantic.target == "enemy"
}

/// Returns the grade-matched arrow item ID consumed by an offensive bow skill
/// (`weaponsAllowed == 32` and enemy target), excluding self-buffs like Rapid Shot.
pub(super) fn bow_skill_arrow_item(
    world_data: &LoadedWorldData,
    actor: &PlayerActorView,
    semantic: &SkillSemantic,
) -> Option<u32> {
    if requires_bow_arrow(semantic) {
        let rank = super::shots::actor_weapon_rank(world_data, actor);
        Some(l2_hot_combat_core::shots::expected_arrow_item_id(rank.as_str()))
    } else {
        None
    }
}

/// C4 `SystemMessageId` for `op_energy_max` rejection (`0x4ac` = 1196).
pub(super) const SYSMSG_FORCE_MAX: i32 = 1196;
const SYSMSG_FORCE_MAX_MARKER: &str = "Your force has reached maximum capacity.";

/// `handle_skill_use_request` hook: sends `ActionFailed` + C4 system message/speak on a failed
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
        let a = s.actor.as_ref()?;
        Some((i32::try_from(a.char_id).ok()?, a.name.clone()))
    }) else {
        return false;
    };
    // Attack.rejectSkillUseCondition sends ActionFailed first, then numeric SysMsg (for
    // op_energy_max) or Speak.
    let fail = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
    if message == SYSMSG_FORCE_MAX_MARKER {
        let msg = l2_c4_protocol::game_responses::encode_console_text(SYSMSG_FORCE_MAX, &[]);
        queue_send(&mut state.sessions, conn_id, &msg, outbound);
    } else {
        let speak = encode_speak(player_id, 0, &actor_name, &message);
        queue_send(&mut state.sessions, conn_id, &speak, outbound);
    }
    true
}

// ---------------------------------------------------------------------------
// C4 sonic/force charges (`ChargeLifecycle`)
// ---------------------------------------------------------------------------

/// `EtcStatusUpdate` carrying the actor's current charge count.
pub(super) fn notify_charges(state: &mut WorldState, conn_id: u64, outbound: &mut Vec<OutboundCmd>) {
    let Some((charges, weight_penalty, msg_refusal, expertise_penalty)) = state
        .sessions
        .get(&conn_id)
        .map(|s| {
            (
                s.charges.max(0),
                s.weight_penalty,
                i32::from(s.all_block),
                i32::from(s.expertise_penalty > 0),
            )
        })
    else {
        return;
    };
    let pkt = encode_etc_status_update(charges, weight_penalty, msg_refusal, 0, expertise_penalty);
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
            let (next_charges, next_expiry) = clear_charges_state();
            session.charges = next_charges;
            session.charges_expire_at_ms = next_expiry;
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
            let (next_charges, next_expiry) = clear_charges_state();
            session.charges = next_charges;
            session.charges_expire_at_ms = next_expiry;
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
    let created_count = if cast.skill_id == 323 {
        0
    } else {
        semantic
            .create_item_count
            .map(|count| count.max(0.0) as i64)
            .unwrap_or(0)
    };
    if item_id == 0 || item_count <= 0 || created_id == 0 || (cast.skill_id != 323 && created_count <= 0) {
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
    let Some((item_id, item_count, created_id, base_created_count)) =
        resolve_create_item_spec(world_data, cast)
    else {
        return false;
    };
    let created_count = if cast.skill_id == 323 {
        l2_skills_core::lifecycle::quiver_grade_a_arrow_count(state.npc_world.rng.next_f64())
    } else {
        base_created_count
    };
    let material_stackable = world_data
        .item_wire
        .get(&item_id)
        .map(|wire| wire.stackable)
        .unwrap_or(true);
    // Backpack.deleteItem: consume the source stack, then send ItemsList.
    let (after_consume, products_created) = {
        let Ok(mut st) = store.lock() else {
            return false;
        };
        let Some(ch) = st.character_by_id(i64::from(player_id)) else {
            return false;
        };
        let Some((row_id, mat_amount)) = ch
            .items
            .iter()
            .find(|item| item.self_id == item_id && item.amount >= item_count)
            .map(|item| (item.id, item.amount))
        else {
            return false;
        };
        let (allowed, mat_consumed, products_created, _) =
            resolve_create_item_outcome(true, mat_amount, item_count, created_count);
        if !allowed || mat_consumed <= 0 {
            return false;
        }
        if st
            .consume_item(i64::from(player_id), row_id, mat_consumed, material_stackable)
            .is_err()
        {
            return false;
        }
        match st.character_by_id(i64::from(player_id)) {
            Some(ch) => (ch.items, products_created),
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
                amount: products_created,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_loader::SkillLevelDef;
    use l2_skills_core::skill_rules::{ConditionDef, RequiresDef};

    struct TempDb {
        dir: std::path::PathBuf,
    }

    impl TempDb {
        fn open() -> (Self, Arc<Mutex<WorldStore>>) {
            let dir = std::env::temp_dir().join(format!(
                "l2solo-skillreq-test-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ));
            let _ = std::fs::create_dir_all(&dir);
            let (store, _) = WorldStore::open(&dir.join("world.sqlite")).expect("temp store");
            (Self { dir }, Arc::new(Mutex::new(store)))
        }
    }

    impl Drop for TempDb {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn base_level_def(item_id: i32, item_count: i32) -> SkillLevelDef {
        SkillLevelDef {
            level: 1,
            power: 0.0,
            mp: 0.0,
            mp_consume1: 0.0,
            mp_consume2: 0.0,
            hp: 0.0,
            magic_level: None,
            item_id,
            item_count,
            item_count_ot: 0,
            npc_id: 0,
            reuse: None,
        }
    }

    #[test]
    fn requirement_failure_text_checks_items_before_weapon_and_enforces_controls() {
        let (_tmp, store) = TempDb::open();
        let level_def = base_level_def(3031, 2);
        let mut semantic = resolve_rule(0, 1, "test_req", 0.0, 0.0, false, 0.0);
        semantic.skill_type = "damage".to_string();
        semantic.requires = Some(RequiresDef {
            weapons_allowed: Some(4),
            weapon_kinds: &[],
            item_kind: None,
            armor_kind: None,
            armor_set_kind: None,
            excluded_armor_set_kinds: &[],
            shield: Some(true),
            charges: Some(1),
            condition: None,
            condition_value: None,
        });
        semantic.condition = Some(ConditionDef {
            actor_hp_percent_at_most: Some(50.0),
            actor_standing: Some(true),
            clan_leader: None,
            elemental_seeds: &[],
            night: None,
            siege_attacker: None,
        });
        let bow_gear = GearRequirementContext {
            weapon_mask: 32,
            weapon_kind: "Weapon.Bow".to_string(),
            has_shield: false,
        };
        // Regression: missing reagent must be rejected BEFORE charges/weapon/shield.
        let ext_ok = ExtendedRequirementContext {
            firecracker_open_sky: true,
            ..ExtendedRequirementContext::default()
        };
        assert_eq!(
            requirement_failure_text(&store, false, 100.0, 100.0, 0, 0, false, ext_ok, 0, &semantic, &level_def, &bow_gear, 1)
                .as_deref(),
            Some("Not enough required items.")
        );
        // Positive controls: clearing reagent progresses charges -> weapon -> shield -> standing -> hp%.
        let no_item_level = base_level_def(0, 0);
        assert_eq!(
            requirement_failure_text(&store, false, 100.0, 100.0, 0, 0, false, ext_ok, 0, &semantic, &no_item_level, &bow_gear, 1)
                .as_deref(),
            Some("Not enough charges.")
        );
        assert_eq!(
            requirement_failure_text(&store, false, 100.0, 100.0, 1, 0, false, ext_ok, 0, &semantic, &no_item_level, &bow_gear, 1)
                .as_deref(),
            Some("Incorrect weapon.")
        );
        let sword_no_shield = GearRequirementContext {
            weapon_mask: 4,
            weapon_kind: "Weapon.Sword".to_string(),
            has_shield: false,
        };
        assert_eq!(
            requirement_failure_text(&store, false, 100.0, 100.0, 1, 0, false, ext_ok, 0, &semantic, &no_item_level, &sword_no_shield, 1)
                .as_deref(),
            Some("A shield must be equipped.")
        );
        let sword_shield = GearRequirementContext {
            weapon_mask: 4,
            weapon_kind: "Weapon.Sword".to_string(),
            has_shield: true,
        };
        assert_eq!(
            requirement_failure_text(&store, true, 100.0, 100.0, 1, 0, false, ext_ok, 0, &semantic, &no_item_level, &sword_shield, 1)
                .as_deref(),
            Some("Cannot use while sitting.")
        );
        assert_eq!(
            requirement_failure_text(&store, false, 60.0, 100.0, 1, 0, false, ext_ok, 0, &semantic, &no_item_level, &sword_shield, 1)
                .as_deref(),
            Some("Can only be used when one's own remaining HP is 50% or less.")
        );
        assert_eq!(
            requirement_failure_text(&store, false, 50.0, 100.0, 1, 0, false, ext_ok, 0, &semantic, &no_item_level, &sword_shield, 1),
            None
        );

        // Escape/recall skills (op_not_territory) are blocked inside restricted territories only.
        let recall_sem = resolve_rule(1050, 1, "Return", 0.0, 0.0, true, -1.0);
        assert_eq!(
            requirement_failure_text(&store, false, 100.0, 100.0, 0, 0, true, ext_ok, 1050, &recall_sem, &no_item_level, &sword_shield, 1)
                .as_deref(),
            Some("You cannot use this skill in this area.")
        );
        assert_eq!(
            requirement_failure_text(&store, false, 100.0, 100.0, 0, 0, false, ext_ok, 1050, &recall_sem, &no_item_level, &sword_shield, 1),
            None
        );

        // op_energy_max (skill 50 Focus Force): at max charges, emits the SYSMSG_FORCE_MAX
        // marker mapped by reject_if_unmet to numeric SysMsg 1196 (0x4ac).
        let focus_force_sem = resolve_rule(50, 1, "Focus Force", 0.0, 0.0, false, -1.0);
        let fist_gear = GearRequirementContext {
            weapon_mask: 1024,
            weapon_kind: "Weapon.DualFist".to_string(),
            has_shield: false,
        };
        assert_eq!(SYSMSG_FORCE_MAX, 1196);
        assert_eq!(
            requirement_failure_text(&store, false, 100.0, 100.0, 1, 0, false, ext_ok, 50, &focus_force_sem, &no_item_level, &fist_gear, 1)
                .as_deref(),
            Some(SYSMSG_FORCE_MAX_MARKER)
        );
        // Negative control: below max charges succeeds.
        assert_eq!(
            requirement_failure_text(&store, false, 100.0, 100.0, 0, 0, false, ext_ok, 50, &focus_force_sem, &no_item_level, &fist_gear, 1),
            None
        );
    }
}
