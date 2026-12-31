//! C4 Spoil/Sweeper kill-reward flow (`SpoilSweep.js`): Spoil / Spoil Festival
//! marking, Spoil Crush's `spoil_on_hit`, corpse sweepability, and Sweep
//! rewards.
//!
//! Parity notes:
//! - Spoil success uses `calc_spoil_magic_success` (C4 magic level vs target
//!   level); a failed cast still draws the target into combat.
//! - Sweep awards the rolled spoil groups directly to the sweeper's inventory
//!   (pre-cutover `SpoilSweep.castSweep` -> `World.purchaseItem`), prints the
//!   pickup ConsoleText, sends `DeleteObject` for the corpse and removes it.
//! - Spoil Festival (302) marks living attackable NPCs inside the skill radius
//!   around the primary target; its pAtkSpd debuff is not applied because the
//!   native NPC combat loop does not consume NPC effect modifiers yet.

use l2_c4_protocol::game_responses::{encode_action_failed, encode_console_text, encode_delete_ob};
use l2_cold_world_core::rates::roll_spoil_group;
use l2_cold_world_core::rewards::calc_spoil_magic_success;
use l2_cold_world_core::rng::FnRng;
use l2_items_core::paperdoll::PickupRefusal;
use l2_skills_core::skill_rules::resolve_rule;
use std::collections::{BTreeSet, HashMap};

use crate::persistence::AddItemSpec;

use super::combat::enter_npc_combat;
use super::ground_items::{
    item_wire_props, resolve_party_item_recipient, PartyLootPlan, ProjectedItemDelta,
    CONSOLE_INVENTORY_FULL, CONSOLE_LOAD_LIMIT_EXCEEDED,
};
use super::npc_world::NpcSpoilState;
use super::*;

#[cfg(test)]
use l2_world_data::spawn::SPOILED_CORPSE_TIME_MS;
/// `ConsoleText.caption.spoilActivated`.
const CONSOLE_SPOIL_ACTIVATED: i32 = 612;
const SPOIL_FESTIVAL_SKILL_ID: u32 = 302;

/// Whether `npc_id` is a live, attackable NPC that can be spoiled right now
/// (`SpoilSweep.canSpoil`: any live monster, even without a spoil list).
pub(super) fn can_spoil(state: &WorldState, npc_id: u32) -> bool {
    let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
        return false;
    };
    !npc.dead
        && npc.template.is_attackable()
        && !npc.spoil.is_some_and(|spoil| spoil.spoiled)
}

/// Whether `npc_id` is a dead, spoiled, not-yet-swept corpse with at least one
/// non-empty C4 spoil group (`SpoilSweep.isSweepable`).
pub(super) fn is_sweepable(state: &WorldState, npc_id: u32) -> bool {
    let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
        return false;
    };
    let Some(spoil) = npc.spoil else {
        return false;
    };
    spoil.spoiled
        && !spoil.swept
        && npc
            .blueprint
            .as_ref()
            .is_some_and(|blueprint| blueprint.has_spoils)
}

/// `SpoilSweep.castSweep` pre-cast gate: dead corpse, sweepable, and only its
/// spoiler (when recorded) may sweep it.
pub(super) fn validate_sweep_cast_target(
    state: &WorldState,
    player_id: u32,
    npc_id: u32,
) -> bool {
    let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
        return false;
    };
    if !npc.dead || !is_sweepable(state, npc_id) {
        return false;
    }
    let spoiler_id = npc.spoil.map_or(0, |spoil| spoil.spoiler_id);
    spoiler_id == 0 || spoiler_id == i64::from(player_id)
}

fn skill_radius(world_data: &LoadedWorldData, skill_id: u32, skill_level: i32) -> f64 {
    let Some(def) = world_data.skill_def(skill_id) else {
        return 0.0;
    };
    let Some(level_def) = def.resolve_level_def(skill_level) else {
        return 0.0;
    };
    resolve_rule(
        skill_id as i32,
        level_def.level,
        &def.name,
        level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    )
    .radius
}

/// Target list for a Spoil / Spoil Festival landing: the primary target plus,
/// for the area skill 302, living attackable unspoiled NPCs inside the skill
/// radius centred on the primary target (`SpoilSweep.castSpoilTargets`).
fn collect_spoil_targets(
    world_data: &LoadedWorldData,
    state: &WorldState,
    target_id: u32,
    skill_id: u32,
    skill_level: i32,
) -> Vec<u32> {
    let mut targets = Vec::new();
    if !can_spoil(state, target_id) {
        return targets;
    }
    targets.push(target_id);
    if skill_id != SPOIL_FESTIVAL_SKILL_ID {
        return targets;
    }
    let radius = skill_radius(world_data, skill_id, skill_level);
    if radius <= 0.0 {
        return targets;
    }
    let Some(center) = state.hot_world.get_entity(target_id) else {
        return targets;
    };
    let cx = f64::from(center.x);
    let cy = f64::from(center.y);
    for id in state.aoi_grid.query_radius(cx, cy, radius) {
        if id == target_id || targets.contains(&id) || !can_spoil(state, id) {
            continue;
        }
        let Some(snap) = state.hot_world.get_entity(id) else {
            continue;
        };
        let dx = f64::from(snap.x) - cx;
        let dy = f64::from(snap.y) - cy;
        if dx * dx + dy * dy <= radius * radius {
            targets.push(id);
        }
    }
    targets
}

/// Applies a Spoil / Spoil Festival cast at its landing time.
///
/// Every eligible target rolls `calc_spoil_magic_success`; a success records
/// the spoiler on the live NPC, a failure still pulls it into combat. Spoil
/// activated (`612`) is announced once when at least one target was marked.
#[allow(clippy::too_many_arguments)]
pub(super) fn land_spoil(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    skill_id: u32,
    skill_level: i32,
    magic_level: f64,
    target_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((actor_level, spoiler_id)) = state
        .sessions
        .get(&conn_id)
        .and_then(|session| {
            let actor = session.actor.as_ref()?;
            Some((f64::from(actor.level.max(1)), actor.char_id))
        })
    else {
        return;
    };
    let targets = collect_spoil_targets(world_data, state, target_id, skill_id, skill_level);
    if targets.is_empty() {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let mut landed = 0usize;
    let mut skill_see_targets: Vec<(u32, u32)> = Vec::new();
    for target in targets {
        if !can_spoil(state, target) {
            continue;
        }
        let Some((npc_self_id, target_level)) = state
            .npc_world
            .npcs
            .get(&target)
            .map(|npc| (npc.template.self_id, f64::from(npc.template.level)))
        else {
            continue;
        };
        let success = {
            let mut rng = FnRng(|| state.npc_world.rng.next_f64());
            calc_spoil_magic_success(actor_level, target_level, magic_level, &mut rng)
        };
        if success {
            if let Some(npc) = state.npc_world.npcs.get_mut(&target) {
                npc.spoil = Some(NpcSpoilState {
                    spoiled: true,
                    swept: false,
                    spoiler_id,
                    spoiled_at_ms: now_ms,
                });
            }
            landed += 1;
        } else {
            // A failed spoil still draws the target into combat (`Spoil.java`).
            enter_npc_combat(state, target, player_id, now_ms, outbound);
        }
        skill_see_targets.push((target, npc_self_id));
    }
    if let Ok(skill_id_i32) = i32::try_from(skill_id) {
        for (target, npc_self_id) in skill_see_targets {
            super::quests::on_skill_see(
                world_data,
                store,
                state,
                conn_id,
                npc_self_id,
                super::quest_adapters::QuestHookTarget {
                    npc_object_id: Some(target),
                    source_id: None,
                    damage: 0,
                    skill_id: skill_id_i32,
                    is_party_credit: false,
                },
                outbound,
            );
        }
    }
    if landed > 0 {
        let pkt = encode_console_text(CONSOLE_SPOIL_ACTIVATED, &[]);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
}

/// Spoil Crush (`spoil_on_hit` damage skill): after the hit, roll Spoil on a
/// surviving unspoiled target; a success marks it and announces 612. There is
/// no combat pull on failure because the damage already did that.
#[allow(clippy::too_many_arguments)]
pub(super) fn try_spoil_crush(
    state: &mut WorldState,
    conn_id: u64,
    skill_id: u32,
    magic_level: f64,
    target_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !can_spoil(state, target_id) {
        return;
    }
    let Some((actor_level, spoiler_id)) = state
        .sessions
        .get(&conn_id)
        .and_then(|session| {
            let actor = session.actor.as_ref()?;
            Some((f64::from(actor.level.max(1)), actor.char_id))
        })
    else {
        return;
    };
    let Some(target_level) = state
        .npc_world
        .npcs
        .get(&target_id)
        .map(|npc| f64::from(npc.template.level))
    else {
        return;
    };
    let success = {
        let mut rng = FnRng(|| state.npc_world.rng.next_f64());
        calc_spoil_magic_success(actor_level, target_level, magic_level, &mut rng)
    };
    if !success {
        return;
    }
    if let Some(npc) = state.npc_world.npcs.get_mut(&target_id) {
        npc.spoil = Some(NpcSpoilState {
            spoiled: true,
            swept: false,
            spoiler_id,
            spoiled_at_ms: now_ms,
        });
    }
    let pkt = encode_console_text(CONSOLE_SPOIL_ACTIVATED, &[]);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    let _ = skill_id;
}

/// Removes a swept corpse from the world, telling every viewer `DeleteObject`
/// and clearing their stale target references (`SpoilSweep.castSweep`).
fn remove_swept_corpse(state: &mut WorldState, npc_id: u32, outbound: &mut Vec<OutboundCmd>) {
    super::npc_world::despawn_linked_minions_of_leader(state, npc_id, outbound);
    state.npc_world.remove_npc_runtime_state(npc_id);
    state.hot_world.remove_entity(npc_id);
    state.aoi_grid.remove(npc_id);
    let del_pkt = encode_delete_ob(npc_id as i32);
    let npc_i32 = npc_id as i32;
    for (&conn_id, session) in state.sessions.iter_mut() {
        if session.target_id == Some(npc_i32) {
            session.target_id = None;
        }
        if session.player_approach.is_some_and(|a| a.target_id == npc_id) {
            session.player_approach = None;
        }
        if session.skill_approach.is_some_and(|a| a.target_id == npc_id) {
            session.skill_approach = None;
        }
        if session.combat.auto_target_id == Some(npc_id) {
            session.combat.auto_target_id = None;
        }
        if session.combat.repeat_target_id == Some(npc_id) {
            session.combat.repeat_target_id = None;
        }
        if session
            .combat
            .pending_hit
            .is_some_and(|hit| hit.target_id == npc_id)
        {
            session.combat.clear_pending_hits();
        } else {
            session
                .combat
                .extra_hits
                .retain(|hit| hit.target_id != npc_id);
        }
        if session.known_npcs.remove(&npc_id) {
            if let Some(framed) = session.frame_outbound(&del_pkt) {
                outbound.push(OutboundCmd::Send(conn_id, framed));
            }
        }
    }
}

/// Applies a Sweep cast at its landing time.
///
/// Rolls the NPC's C4 spoil groups with the configured spoil rate and Deep
/// Blue context, awards the rolls directly to the sweeper's inventory with
/// pickup ConsoleText + UserInfo/ItemsList refreshes, and removes the corpse.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn land_sweep(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    target_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    land_sweep_with_level(world_data, store, state, conn_id, player_id, target_id, 1, outbound);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn land_sweep_with_level(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    target_id: u32,
    skill_level: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !validate_sweep_cast_target(state, player_id, target_id) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some(char_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|session| session.actor.as_ref().map(|actor| actor.char_id))
    else {
        return;
    };
    let Some((npc_self_id, npc_level)) = state
        .npc_world
        .npcs
        .get(&target_id)
        .map(|npc| (npc.template.self_id, f64::from(npc.template.level)))
    else {
        return;
    };
    let rates = super::kill_rewards::reward_rate_profile(&state.sim.config.general);
    // Deep Blue and spoil rates use the killer/attackers' levels recorded on
    // the killing hits (`Npc.dropLastAttackerLevel` / `dropAttackerLevels`),
    // never the later sweeper's level. When no attacker level was recorded
    // (e.g. a manually constructed corpse), pre-cutover `SpoilSweep.rollSpoils`
    // passes an undefined killerLevel and an empty attackerLevels list, so
    // `deepBlueRule` stays inactive: fall back to 0 rather than the sweeper's
    // level.
    let killer_level = state
        .npc_world
        .drop_attacker_levels_for(target_id)
        .map(|levels| levels.highest.max(levels.last))
        .filter(|level| level.is_finite() && *level > 0.0)
        .unwrap_or(0.0);
    let mut rolled: Vec<(u32, u64)> = Vec::new();
    if let Some(record) = world_data.static_world.get_reward(npc_self_id) {
        for group in &record.spoils {
            let mut pairs: Vec<(usize, u64)> = Vec::new();
            {
                let mut rng = FnRng(|| state.npc_world.rng.next_f64());
                roll_spoil_group(group, npc_level, killer_level, &rates, &mut rng, &mut pairs);
            }
            for (idx, amount) in pairs {
                if amount == 0 {
                    continue;
                }
                if let Some(item) = group.items.get(idx) {
                    rolled.push((item.item_id, amount));
                }
            }
        }
    }
    if rolled.is_empty() {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        if let Some(npc) = state.npc_world.npcs.get_mut(&target_id) {
            if let Some(spoil) = npc.spoil.as_mut() {
                spoil.swept = true;
            }
        }
        remove_swept_corpse(state, target_id, outbound);
        apply_sweeper_mp_restore(state, conn_id, player_id, skill_level, npc_level as i32, outbound);
        return;
    }

    let party_alloc = state.hot_world.get_entity(target_id).and_then(|snap| {
        super::party::eligible_party_loot_members(state, char_id, snap.x, snap.y, snap.z)
    });
    let mut planned_cursor: Option<(u64, usize)> = None;
    let mut pending_by_char: HashMap<i64, Vec<ProjectedItemDelta>> = HashMap::new();
    let mut planned_awards: Vec<(u64, i64, AddItemSpec)> = Vec::with_capacity(rolled.len());
    let mut refusal: Option<(u64, PickupRefusal)> = None;

    {
        let Ok(st) = store.lock() else {
            return;
        };
        for (item_id, raw_amount) in rolled {
            let amount = raw_amount.min(i64::MAX as u64) as i64;
            let (name, _meta_stackable, _meta_mass) =
                super::kill_rewards::dropped_item_meta(world_data, item_id);
            let (stackable, mass) = item_wire_props(world_data, item_id);
            let slot = world_data
                .item_wire
                .get(&item_id)
                .map(|wire| {
                    if wire.class1 == 0 || wire.class1 == 1 {
                        wire.slot as i32
                    } else {
                        0
                    }
                })
                .unwrap_or(0);
            let start_cursor = planned_cursor.map(|(_, c)| c);
            match resolve_party_item_recipient(
                world_data,
                &st,
                state,
                conn_id,
                char_id,
                party_alloc.as_ref(),
                true,
                start_cursor,
                item_id,
                0,
                stackable,
                mass,
                amount,
                false,
                &pending_by_char,
            ) {
                PartyLootPlan::Award(target) => {
                    if let Some(next_c) = target.next_cursor {
                        planned_cursor = Some(next_c);
                    }
                    pending_by_char
                        .entry(target.char_id)
                        .or_default()
                        .push(ProjectedItemDelta {
                            self_id: item_id,
                            amount,
                            enchant: 0,
                            stackable,
                            mass,
                            has_pet_data: false,
                        });
                    planned_awards.push((
                        target.conn_id,
                        target.char_id,
                        AddItemSpec {
                            self_id: item_id,
                            name,
                            amount,
                            enchant: 0,
                            slot,
                            stackable,
                        },
                    ));
                }
                PartyLootPlan::Refused {
                    notify_conn_id,
                    reason,
                } => {
                    refusal = Some((notify_conn_id, reason));
                    break;
                }
            }
        }
    }

    if let Some((notify_conn_id, reason)) = refusal {
        let fail = encode_action_failed();
        let msg_id = match reason {
            PickupRefusal::Slots => CONSOLE_INVENTORY_FULL,
            PickupRefusal::Weight => CONSOLE_LOAD_LIMIT_EXCEEDED,
        };
        let txt = encode_console_text(msg_id, &[]);
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        queue_send(&mut state.sessions, notify_conn_id, &txt, outbound);
        return;
    }

    // Persist ALL swept spoil items inside one atomic SQLite transaction before
    // advancing the party loot cursor or removing the corpse.
    let batch: Vec<(i64, AddItemSpec)> = planned_awards
        .iter()
        .map(|(_, rchar, spec)| (*rchar, spec.clone()))
        .collect();
    let persist_res = {
        let Ok(mut st) = store.lock() else {
            return;
        };
        st.add_items_atomic(&batch)
    };
    if persist_res.is_err() {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    if let Some((pid, next_cursor)) = planned_cursor {
        state.sim.parties.commit_party_loot_cursor(pid, next_cursor);
    }
    let mut refreshed = BTreeSet::new();
    for (rconn, _rchar, spec) in &planned_awards {
        if refreshed.insert(*rconn) {
            let _ = super::items::refresh_actor_equipment_and_stats(
                world_data, store, state, *rconn, true, false, true, outbound,
            );
        }
        super::ground_items::transmit_pickup_console_text(
            state,
            *rconn,
            spec.self_id,
            spec.amount,
            outbound,
        );
    }
    if let Some(npc) = state.npc_world.npcs.get_mut(&target_id) {
        if let Some(spoil) = npc.spoil.as_mut() {
            spoil.swept = true;
        }
    }
    remove_swept_corpse(state, target_id, outbound);
    apply_sweeper_mp_restore(state, conn_id, player_id, skill_level, npc_level as i32, outbound);
}

/// Applies enchanted Sweeper (`42:141..=170`) `i_mp_by_level_self` MP restore
/// scaled by `caster_level - target_level` via `restore_by_level_self`.
fn apply_sweeper_mp_restore(
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    skill_level: i32,
    target_level: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !(141..=170).contains(&skill_level) {
        return;
    }
    let now_ms = state.wall_clock.now_ms();
    let Some((caster_level, allow_mp)) = state.sessions.get(&conn_id).and_then(|s| {
        let actor = s.actor.as_ref()?;
        let imp = super::effects::player_impairments(s, now_ms);
        Some((actor.level, l2_hot_combat_core::can_change_mp(&imp)))
    }) else {
        return;
    };
    if !allow_mp {
        return;
    }
    let mp_gain = l2_skills_core::lifecycle::restore_by_level_self(
        f64::from(skill_level - 140),
        caster_level,
        target_level,
    );
    if mp_gain <= 0.0 {
        return;
    }
    let Some(snap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    if (snap.flags & FLAG_ALIVE) == 0 {
        return;
    }
    let new_mp = (f64::from(snap.mp) + mp_gain).min(f64::from(snap.max_mp)) as f32;
    if new_mp <= snap.mp {
        return;
    }
    let _ = state.hot_world.set_vitals(
        player_id,
        snap.hp,
        snap.max_hp,
        new_mp,
        snap.max_mp,
        snap.cp,
        snap.max_cp,
    );
    let status = build_vitals_status_update(
        player_id as i32,
        f64::from(snap.hp),
        f64::from(snap.max_hp),
        f64::from(new_mp),
        f64::from(snap.max_mp),
        f64::from(snap.cp),
        f64::from(snap.max_cp),
    );
    queue_send(&mut state.sessions, conn_id, &status, outbound);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_loader::{
        ItemWireMeta, NpcSpawnArea, NpcSpawnCoord, NpcSpawnDef, NpcTemplate, SkillDef,
        SkillLevelDef, SpawnPeriod,
    };
    use crate::game_server::combat::tick_combat;
    use crate::game_server::combat::apply_damage_with_stats;
    use crate::game_server::npc_world::tick_npc_lifecycle;
    use crate::game_server::skills::handle_skill_use_request;
    use crate::persistence::{NewCharacterSpec, WorldStore};
    use l2_c4_protocol::wire::PacketReader;
    use l2_hot_world_core::{EntitySpec, DEFAULT_SPATIAL_CELL_SIZE, FLAG_REAL_PLAYER};
    use l2_world_data::{DropGroup, DropItemEntry};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static SEQ: AtomicU64 = AtomicU64::new(1);
    const MOB_SELF_ID: u32 = 5198;
    const SECOND_MOB_SELF_ID: u32 = 794;
    const SPOIL_ITEM_ID: u32 = 1864;
    const PLAYER_X: f32 = -90600.0;
    const PLAYER_Y: f32 = 248250.0;
    const PLAYER_Z: f32 = -3568.0;
    const MOB_X: i32 = -90585;
    const SECOND_MOB_X: i32 = -90450;

    struct SpoilFixture {
        world_data: LoadedWorldData,
        store: Arc<Mutex<WorldStore>>,
        state: WorldState,
        player_id: u32,
        mob_id: u32,
        second_mob_id: Option<u32>,
        db_dir: PathBuf,
    }

    impl Drop for SpoilFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.db_dir);
        }
    }

    fn item_wire(self_id: u32, name: &str, stackable: bool, class1: i16) -> ItemWireMeta {
        ItemWireMeta {
            self_id,
            name: name.to_string(),
            class1,
            class2: 5,
            slot: 0,
            stackable,
            mass: 0.0,
            price: 0.0,
        }
    }

    fn spoil_group(item_id: u32, min: u32, max: u32) -> DropGroup {
        DropGroup {
            overall: 100.0,
            stream_overall: 100.0,
            epic: false,
            has_adena: false,
            items: vec![DropItemEntry {
                item_id,
                min,
                max,
                chance: 100.0,
            }],
        }
    }

    fn test_mob(self_id: u32, level: i32, max_hp: f64) -> NpcTemplate {
        NpcTemplate {
            self_id,
            display_id: None,
            kind: "Monster".to_string(),
            name: format!("Spoil Target {self_id}"),
            title: String::new(),
            level,
            hostile: false,
            raid_boss: false,
            base_str: 40,
            base_dex: 30,
            base_con: 43,
            base_int: 21,
            base_wit: 20,
            base_men: 10,
            p_atk: 9.0,
            p_atk_rnd: 30.0,
            p_def: 39.0,
            m_atk: 3.0,
            m_def: 32.0,
            accur: 4.75,
            evasion: 0.0,
            crit: 40.0,
            atk_spd: 278,
            cast_spd: 253,
            atk_radius: 40,
            walk_spd: 22,
            run_spd: 55,
            max_hp,
            max_mp: 44.0,
            rev_hp: 3.16,
            rev_mp: 0.91,
            corpse_time_ms: 500,
            radius: 10.0,
            size: 15.0,
            weapon: 0,
            shield: 0,
            armor: 0,
            reuse_time: 0,
            exp: 0.0,
            sp: 0,
            strong_type_max_hp_mul: 1.0,
            strong_type_skill_ids: Vec::new(),
            race: String::new(),
            undead: false,
            passive_damage_modifiers: Default::default(),
            passive_abnormal_mods: Default::default(),
        }
    }

    fn test_spawn_area(area_id: &str, self_id: u32, x: i32) -> NpcSpawnArea {
        NpcSpawnArea {
            self_id: area_id.to_string(),
            bounds: Vec::new(),
            spawns: vec![NpcSpawnDef {
                self_id,
                name: format!("Spoil Target {self_id}"),
                coords: vec![NpcSpawnCoord {
                    loc_x: x,
                    loc_y: PLAYER_Y as i32,
                    loc_z: PLAYER_Z as i32,
                    head: 0,
                }],
                total: 1,
                respawn_sec: 10,
                bias_sec: 0,
                period: SpawnPeriod::Always,
            }],
        }
    }

    fn skill_def(self_id: u32, name: &str, distance: i32, hit_time: i32, spell: bool) -> SkillDef {
        SkillDef {
            self_id,
            name: name.to_string(),
            passive: false,
            spell,
            distance,
            hit_time,
            reuse: 0,
            buff: 0,
            summon_total_life_time: 0,
            summon_time_lost_idle: 0,
            summon_time_lost_active: 0,
            summon_item_id_ot: 0,
            summon_item_consume_steps: 0,
            summon_is_cubic: false,
                summon_activation_time_s: 0,
                summon_activation_chance: 0,
                summon_save_cubic_on_exit: false,
            levels: vec![1],
            level_defs: vec![SkillLevelDef {
                level: 1,
                power: 5.0,
                mp: 10.0,
                mp_consume1: 0.0,
                mp_consume2: 0.0,
                hp: 0.0,
                magic_level: None,
                item_id: 0,
                item_count: 0,
                item_count_ot: 0,
                npc_id: 0,
                reuse: None,
            }],
        }
    }

    fn spoil_fixture(mob_level: i32, mob_hp: f64, extra_mob: bool) -> SpoilFixture {
        let mut world_data = LoadedWorldData::minimal_builtin();
        world_data.add_test_npc(
            test_mob(MOB_SELF_ID, mob_level, mob_hp),
            test_spawn_area("spoil_primary", MOB_SELF_ID, MOB_X),
        );
        if extra_mob {
            world_data.add_test_npc(
                test_mob(SECOND_MOB_SELF_ID, 1, 100.0),
                test_spawn_area("spoil_secondary", SECOND_MOB_SELF_ID, SECOND_MOB_X),
            );
        }
        world_data.add_test_item_wire(item_wire(SPOIL_ITEM_ID, "Animal Skin", true, 4));
        world_data.add_test_item_wire(item_wire(57, "Adena", true, 4));
        world_data.add_test_reward(
            MOB_SELF_ID,
            Vec::new(),
            vec![spoil_group(SPOIL_ITEM_ID, 1, 1)],
        );
        world_data.add_test_skill(skill_def(254, "Spoil", 40, 1000, true));
        world_data.add_test_skill(skill_def(302, "Spoil Festival", 40, 1000, true));
        world_data.add_test_skill(skill_def(42, "Sweep", 20, 1000, false));
        world_data.add_test_skill(skill_def(348, "Spoil Crush", 40, 1000, true));

        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut npc_world = NpcWorld::new(11);
        let spawned = spawn_initial_npcs(&world_data, &mut npc_world, &mut hot_world, &mut aoi_grid);
        assert_eq!(spawned, if extra_mob { 2 } else { 1 });
        let mob_id = npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == MOB_SELF_ID)
            .expect("primary mob")
            .id;
        let second_mob_id = extra_mob.then(|| {
            npc_world
                .npcs
                .values()
                .find(|n| n.template.self_id == SECOND_MOB_SELF_ID)
                .expect("secondary mob")
                .id
        });

        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_dir = std::env::temp_dir().join(format!(
            "l2_spoil_unit_{}_{seq}_{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&db_dir).unwrap();
        let (mut store, _) = WorldStore::open(&db_dir.join("world.sqlite")).unwrap();
        store.ensure_account("headless_9", "").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_9".to_string(),
                name: "Spoiler".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 5,
                hp: 600.0,
                max_hp: 600.0,
                mp: 600.0,
                max_mp: 600.0,
                cp: 100.0,
                max_cp: 100.0,
                loc_x: PLAYER_X as i32,
                loc_y: PLAYER_Y as i32,
                loc_z: PLAYER_Z as i32,
                // Spoil Crush (348) requires a blunt weapon (C4 weaponsAllowed
                // 16392 = Blunt | BigBlunt); equip the built-in Guild Member's
                // Club so the cast passes the #276 requirement gate.
                starter_items: vec![NewItemSpec {
                    self_id: 2370,
                    name: String::new(),
                    amount: 1,
                    equipped: true,
                    slot: 7,
                    class1: 0,
                    class2: 0,
                }],
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let player_id = ch.id as u32;
        let ch_rec = store.character_by_id(ch.id).unwrap();
        let (_, view) = build_user_info_and_view(&ch_rec, &world_data, 0);

        hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 600.0,
                max_hp: 600.0,
                mp: 600.0,
                max_mp: 600.0,
                cp: 100.0,
                max_cp: 100.0,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: PLAYER_X,
                y: PLAYER_Y,
                z: PLAYER_Z,
                move_speed: view.run_speed as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        aoi_grid.upsert(player_id, f64::from(PLAYER_X), f64::from(PLAYER_Y));

        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(view);
        session.target_id = Some(mob_id as i32);
        session.known_npcs.insert(mob_id);
        if let Some(second) = second_mob_id {
            session.known_npcs.insert(second);
        }
        for skill_id in [254, 302, 42, 348] {
            session.known_skills.insert(skill_id, (1, false));
        }
        let mut sessions = HashMap::new();
        sessions.insert(1u64, session);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(ch.id, 1u64);

        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let state = WorldState {
            sim: WorldSim::default(),
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid,
            npc_world,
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
        SpoilFixture {
            world_data,
            store: Arc::new(Mutex::new(store)),
            state,
            player_id,
            mob_id,
            second_mob_id,
            db_dir,
        }
    }

    fn packets_of(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => {
                    l2_c4_protocol::unframe_body(frame).ok().map(|b| b.to_vec())
                }
                _ => None,
            })
            .collect()
    }

    /// Adds a second live player to the fixture (conn 2) for killer/sweeper
    /// level-mismatch tests.
    fn add_second_player(f: &mut SpoilFixture, level: i32, name: &str) -> u32 {
        let (char_id, view) = {
            let mut st = f.store.lock().unwrap();
            let ch = st
                .create_character(NewCharacterSpec {
                    username: "headless_9".to_string(),
                    name: name.to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level,
                    hp: 500.0,
                    max_hp: 500.0,
                    mp: 200.0,
                    max_mp: 200.0,
                    cp: 100.0,
                    max_cp: 100.0,
                    loc_x: PLAYER_X as i32,
                    loc_y: PLAYER_Y as i32,
                    loc_z: PLAYER_Z as i32,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap();
            let rec = st.character_by_id(ch.id).unwrap();
            drop(st);
            let (_, view) = build_user_info_and_view(&rec, &f.world_data, 0);
            (ch.id, view)
        };
        let entity = char_id as u32;
        f.state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: entity,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: PLAYER_X,
                y: PLAYER_Y,
                z: PLAYER_Z,
                move_speed: view.run_speed as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        f.state
            .aoi_grid
            .upsert(entity, f64::from(PLAYER_X), f64::from(PLAYER_Y));
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(view);
        session.target_id = Some(f.mob_id as i32);
        session.known_npcs.insert(f.mob_id);
        f.state.sessions.insert(2, session);
        f.state.char_to_conn.insert(char_id, 2);
        entity
    }

    fn console_ids(packets: &[Vec<u8>]) -> Vec<i32> {
        packets
            .iter()
            .filter(|p| p.first().copied() == Some(0x64))
            .filter_map(|p| {
                let mut r = PacketReader::new(p);
                r.read_d().ok()
            })
            .collect()
    }

    fn die_sweepable_flag(packets: &[Vec<u8>]) -> Option<i32> {
        packets.iter().find_map(|p| {
            if p.first().copied() != Some(0x06) {
                return None;
            }
            let mut r = PacketReader::new(p);
            // Die: objectId, canRevive(1), clanHall, castle, headquarters, sweepable, fixed.
            let _id = r.read_d().ok()?;
            let _can_revive = r.read_d().ok()?;
            let _clan_hall = r.read_d().ok()?;
            let _castle = r.read_d().ok()?;
            let _hq = r.read_d().ok()?;
            r.read_d().ok()
        })
    }

    fn equip_inventory_snapshot(store: &Arc<Mutex<WorldStore>>, char_id: i64) -> Vec<(u32, i64)> {
        store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .into_iter()
            .filter(|it| it.amount > 0)
            .map(|it| (it.self_id, it.amount))
            .collect()
    }

    /// Capture the cast's own landing deadline so ticks are not tied to a
    /// wall-clock t0 that may have advanced before the request started.
    fn active_cast_land_at(state: &WorldState) -> u64 {
        state
            .sessions
            .get(&1)
            .unwrap()
            .combat
            .active_cast
            .as_ref()
            .expect("active skill cast")
            .land_at_ms
    }

    #[test]
    fn spoil_constants_match_c4_reference() {
        assert_eq!(SPOILED_CORPSE_TIME_MS, 30_000);
        assert_eq!(CONSOLE_SPOIL_ACTIVATED, 612);
        assert_eq!(SPOIL_FESTIVAL_SKILL_ID, 302);
    }

    #[test]
    fn spoil_marks_target_then_sweep_awards_spoils_and_removes_corpse() {
        let mut f = spoil_fixture(1, 100.0, false);
        let player_id = f.player_id;
        let mob_id = f.mob_id;
        let mut out = Vec::new();

        // Negative control: Sweep on a living target is rejected before SkillStarted.
        handle_skill_use_request(&f.world_data, &f.store, &mut f.state, 1, 42, false, &mut out);
        let ops: Vec<u8> = packets_of(&out).iter().map(|p| p[0]).collect();
        assert_eq!(ops, vec![0x25], "Sweep must refuse a living target");
        assert!(f.state.sessions.get(&1).unwrap().combat.active_cast.is_none());

        // Spoil cast starts and lands: target marked, ConsoleText 612, total MP (mp1 + mp2) spent.
        out.clear();
        let mp_before = f.state.hot_world.get_entity(player_id).unwrap().mp;
        handle_skill_use_request(&f.world_data, &f.store, &mut f.state, 1, 254, false, &mut out);
        let ops: Vec<u8> = packets_of(&out).iter().map(|p| p[0]).collect();
        assert_eq!(ops, vec![0x48, 0x0e, 0x6d, 0x64], "SkillStarted, StatusUpdate (mp1), bar, used-skill text");
        let land_at = active_cast_land_at(&f.state);
        out.clear();
        tick_combat(&f.world_data, &f.store, &mut f.state, land_at, &mut out);
        let pkts = packets_of(&out);
        assert!(
            console_ids(&pkts).contains(&612),
            "Spoil activated text 612 expected: {:?}",
            pkts.iter().map(|p| p[0]).collect::<Vec<_>>()
        );
        let spoil = f.state.npc_world.npcs.get(&mob_id).unwrap().spoil.expect("spoil state");
        assert!(spoil.spoiled && !spoil.swept);
        assert_eq!(spoil.spoiler_id, i64::from(player_id));
        let mp_after = f.state.hot_world.get_entity(player_id).unwrap().mp;
        assert!((mp_before - mp_after - 10.0).abs() < 0.01, "Spoil MP cost");

        // Negative control: recasting Spoil on an already spoiled target is refused.
        out.clear();
        handle_skill_use_request(&f.world_data, &f.store, &mut f.state, 1, 254, false, &mut out);
        assert_eq!(
            packets_of(&out).iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x25]
        );
        assert!(f.state.sessions.get(&1).unwrap().combat.active_cast.is_none());

        // Kill: Die carries the sweepable flag and the corpse lasts 30 s.
        out.clear();
        let death_ms = land_at + 100;
        apply_damage_with_stats(
            &f.world_data,
            &f.store,
            &mut f.state,
            player_id,
            mob_id,
            500,
            death_ms,
            &mut out,
        );
        assert!(f.state.npc_world.npcs.get(&mob_id).unwrap().dead);
        let death_pkts = packets_of(&out);
        assert_eq!(
            die_sweepable_flag(&death_pkts),
            Some(1),
            "Die must mark the spoiled corpse sweepable"
        );
        out.clear();
        tick_npc_lifecycle(&mut f.state, death_ms + 5_000, 3200.0, true, &mut out);
        assert!(
            f.state.npc_world.npcs.contains_key(&mob_id),
            "spoiled corpse must outlive its normal 500 ms corpse time"
        );

        // Sweep: lands, awards the spoil item into inventory, removes the corpse.
        f.state.sessions.get_mut(&1).unwrap().target_id = Some(mob_id as i32);
        out.clear();
        handle_skill_use_request(&f.world_data, &f.store, &mut f.state, 1, 42, false, &mut out);
        let ops: Vec<u8> = packets_of(&out).iter().map(|p| p[0]).collect();
        assert_eq!(ops, vec![0x48, 0x6d, 0x64], "Sweep SkillStarted, bar, used-skill text");
        let sweep_land_at = active_cast_land_at(&f.state);
        out.clear();
        tick_combat(&f.world_data, &f.store, &mut f.state, sweep_land_at, &mut out);
        let sweep_pkts = packets_of(&out);
        let sweep_ops: Vec<u8> = sweep_pkts.iter().map(|p| p[0]).collect();
        assert!(sweep_ops.contains(&0x12), "corpse DeleteObject: {sweep_ops:?}");
        assert!(
            console_ids(&sweep_pkts).contains(&30),
            "pickup text 30 expected: {:?}",
            console_ids(&sweep_pkts)
        );
        assert!(!f.state.npc_world.npcs.contains_key(&mob_id), "corpse removed");
        let inv = equip_inventory_snapshot(&f.store, i64::from(player_id));
        assert!(
            inv.iter().any(|&(id, amount)| id == SPOIL_ITEM_ID && amount == 1),
            "sweep should grant item {SPOIL_ITEM_ID}: {inv:?}"
        );

        // Sweep a second time: no corpse, ActionFailed.
        out.clear();
        f.state.sessions.get_mut(&1).unwrap().target_id = Some(mob_id as i32);
        handle_skill_use_request(&f.world_data, &f.store, &mut f.state, 1, 42, false, &mut out);
        assert_eq!(
            packets_of(&out).iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x25]
        );
    }

    #[test]
    fn failed_spoil_pulls_target_into_combat_without_marking() {
        // Level 70 target vs level 5 actor with Spoil Lv1 magic level 10:
        // failure threshold is enormous, so the roll always fails.
        let mut f = spoil_fixture(70, 100.0, false);
        let player_id = f.player_id;
        let mob_id = f.mob_id;
        let mut out = Vec::new();
        handle_skill_use_request(&f.world_data, &f.store, &mut f.state, 1, 254, false, &mut out);
        let land_at = active_cast_land_at(&f.state);
        out.clear();
        tick_combat(&f.world_data, &f.store, &mut f.state, land_at, &mut out);
        let pkts = packets_of(&out);
        assert!(!console_ids(&pkts).contains(&612), "failed Spoil must not announce 612");
        let npc = f.state.npc_world.npcs.get(&mob_id).unwrap();
        assert!(npc.spoil.is_none());
        assert_eq!(
            npc.combat.map(|c| c.target_id),
            Some(player_id),
            "failed Spoil still pulls the target into combat"
        );
    }

    /// Deep Blue uses the killer/attackers' levels recorded on the killing hit
    /// (`dropLastAttackerLevel`), not the low-level spoiler's level at Sweep
    /// time. A Lv5 spoiler marks a Lv1 mob; a Lv60 killer lands the kill; the
    /// Lv5 spoiler then sweeps and gets nothing because Deep Blue is active.
    #[test]
    fn sweep_deep_blue_uses_killer_level_not_sweeper_level() {
        let mut f = spoil_fixture(1, 100.0, false);
        let spoiler_id = f.player_id;
        let mob_id = f.mob_id;
        let mut out = Vec::new();
        handle_skill_use_request(&f.world_data, &f.store, &mut f.state, 1, 254, false, &mut out);
        let land_at = active_cast_land_at(&f.state);
        out.clear();
        tick_combat(&f.world_data, &f.store, &mut f.state, land_at, &mut out);
        assert!(f
            .state
            .npc_world
            .npcs
            .get(&mob_id)
            .unwrap()
            .spoil
            .is_some_and(|spoil| spoil.spoiled));

        // High-level killer (Lv60) lands the killing blow.
        let killer_id = add_second_player(&mut f, 60, "HighKiller");
        out.clear();
        apply_damage_with_stats(
            &f.world_data,
            &f.store,
            &mut f.state,
            killer_id,
            mob_id,
            500,
            land_at + 100,
            &mut out,
        );
        assert!(f.state.npc_world.npcs.get(&mob_id).unwrap().dead);
        assert_eq!(
            f.state
                .npc_world
                .drop_attacker_levels_for(mob_id)
                .map(|levels| levels.highest),
            Some(60.0),
            "killer level 60 must be recorded for Deep Blue"
        );

        // Lv5 spoiler sweeps: Deep Blue (60 vs Lv1) drives spoil chance to
        // ~0.0001%, so nothing is awarded and the corpse is still consumed.
        f.state.sessions.get_mut(&1).unwrap().target_id = Some(mob_id as i32);
        out.clear();
        handle_skill_use_request(&f.world_data, &f.store, &mut f.state, 1, 42, false, &mut out);
        assert_eq!(
            packets_of(&out).iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x48, 0x6d, 0x64],
            "Sweep cast starts"
        );
        let sweep_land_at = active_cast_land_at(&f.state);
        out.clear();
        tick_combat(&f.world_data, &f.store, &mut f.state, sweep_land_at, &mut out);
        let sweep_pkts = packets_of(&out);
        let sweep_ops: Vec<u8> = sweep_pkts.iter().map(|p| p[0]).collect();
        assert!(
            sweep_ops.contains(&0x25),
            "no spoil rolled -> ActionFailed: {sweep_ops:?}"
        );
        assert!(
            !console_ids(&sweep_pkts).iter().any(|id| [28, 29, 30].contains(id)),
            "no pickup text expected under Deep Blue: {:?}",
            console_ids(&sweep_pkts)
        );
        assert!(!f.state.npc_world.npcs.contains_key(&mob_id), "corpse removed");
        let inv = equip_inventory_snapshot(&f.store, i64::from(spoiler_id));
        assert!(
            inv.iter().all(|&(id, _)| id != SPOIL_ITEM_ID),
            "Deep Blue must use killer level 60, not sweeper level 5: {inv:?}"
        );
    }

    /// Pre-cutover JS `SpoilSweep.rollSpoils` passes an undefined killerLevel
    /// and an empty attackerLevels list when a corpse has no recorded hit
    /// context; `deepBlueRule` then sees no positive level and stays inactive.
    /// Native must not fall back to the later sweeper's level, which would
    /// activate Deep Blue for a high-level sweeper on a low-level corpse.
    #[test]
    fn sweep_without_recorded_attackers_keeps_deep_blue_inactive_like_js() {
        let mut f = spoil_fixture(1, 100.0, false);
        let mob_id = f.mob_id;
        let sweeper_id = add_second_player(&mut f, 60, "HighSpoiler");
        {
            let session = f.state.sessions.get_mut(&2).unwrap();
            session.target_id = Some(mob_id as i32);
            for skill_id in [254, 42] {
                session.known_skills.insert(skill_id, (1, false));
            }
        }

        // Lv60 spoils and kills the Lv1 mob, then its recorded attacker levels
        // are gone (e.g. a corpse reconstructed without hit context).
        let mut out = Vec::new();
        handle_skill_use_request(
            &f.world_data,
            &f.store,
            &mut f.state,
            2,
            254,
            false,
            &mut out,
        );
        let land_at = f
            .state
            .sessions
            .get(&2)
            .unwrap()
            .combat
            .active_cast
            .as_ref()
            .expect("active Spoil cast")
            .land_at_ms;
        out.clear();
        tick_combat(&f.world_data, &f.store, &mut f.state, land_at, &mut out);
        assert!(
            f.state
                .npc_world
                .npcs
                .get(&mob_id)
                .unwrap()
                .spoil
                .is_some_and(|s| s.spoiled),
            "Lv60 Spoil must mark the Lv1 mob"
        );
        out.clear();
        apply_damage_with_stats(
            &f.world_data,
            &f.store,
            &mut f.state,
            sweeper_id,
            mob_id,
            500,
            land_at + 100,
            &mut out,
        );
        assert!(f.state.npc_world.npcs.get(&mob_id).unwrap().dead);
        assert!(
            f.state
                .npc_world
                .drop_attacker_levels
                .remove(&mob_id)
                .is_some(),
            "the killing hit must have recorded attacker levels first"
        );

        // Lv60 sweeps. With the old sweeper-level fallback, gap 59 would
        // activate Deep Blue and the first spoil roll (31.62%) would miss the
        // 0.0001% minimum chance; JS semantics keep Deep Blue inactive.
        f.state.sessions.get_mut(&2).unwrap().target_id = Some(mob_id as i32);
        out.clear();
        handle_skill_use_request(
            &f.world_data,
            &f.store,
            &mut f.state,
            2,
            42,
            false,
            &mut out,
        );
        let sweep_land_at = f
            .state
            .sessions
            .get(&2)
            .unwrap()
            .combat
            .active_cast
            .as_ref()
            .expect("active Sweep cast")
            .land_at_ms;
        out.clear();
        tick_combat(
            &f.world_data,
            &f.store,
            &mut f.state,
            sweep_land_at,
            &mut out,
        );
        let inv = equip_inventory_snapshot(&f.store, i64::from(sweeper_id));
        assert!(
            inv.iter()
                .any(|&(id, amount)| id == SPOIL_ITEM_ID && amount == 1),
            "no recorded attackers must keep Deep Blue inactive and award the spoil: {inv:?}"
        );
        assert!(
            !f.state.npc_world.npcs.contains_key(&mob_id),
            "corpse removed"
        );
    }

    #[test]
    fn spoil_crush_marks_surviving_target_on_hit() {
        let mut f = spoil_fixture(1, 1_000.0, false);
        let mob_id = f.mob_id;
        let mut out = Vec::new();
        handle_skill_use_request(&f.world_data, &f.store, &mut f.state, 1, 348, false, &mut out);
        let land_at = active_cast_land_at(&f.state);
        out.clear();
        tick_combat(&f.world_data, &f.store, &mut f.state, land_at, &mut out);
        let pkts = packets_of(&out);
        assert!(
            console_ids(&pkts).contains(&612),
            "Spoil Crush success should announce 612: {:?}",
            pkts.iter().map(|p| p[0]).collect::<Vec<_>>()
        );
        let npc = f.state.npc_world.npcs.get(&mob_id).unwrap();
        assert!(!npc.dead, "target must survive for spoil_on_hit to mark it");
        assert!(npc.spoil.is_some_and(|spoil| spoil.spoiled));
    }

    #[test]
    fn spoil_festival_marks_nearby_targets() {
        let mut f = spoil_fixture(1, 100.0, true);
        let mob_id = f.mob_id;
        let second_id = f.second_mob_id.expect("secondary mob");
        let mut out = Vec::new();
        handle_skill_use_request(&f.world_data, &f.store, &mut f.state, 1, 302, false, &mut out);
        let land_at = active_cast_land_at(&f.state);
        out.clear();
        tick_combat(&f.world_data, &f.store, &mut f.state, land_at, &mut out);
        assert!(f.state.npc_world.npcs.get(&mob_id).unwrap().spoil.is_some());
        assert!(
            f.state.npc_world.npcs.get(&second_id).unwrap().spoil.is_some(),
            "Spoil Festival radius 200 should mark nearby attackable NPCs"
        );
    }

    #[test]
    fn sweep_rejects_wrong_spoiler_and_preserves_corpse() {
        let mut f = spoil_fixture(1, 100.0, false);
        let player_id = f.player_id;
        let mob_id = f.mob_id;
        let mut out = Vec::new();
        handle_skill_use_request(&f.world_data, &f.store, &mut f.state, 1, 254, false, &mut out);
        let land_at = active_cast_land_at(&f.state);
        out.clear();
        tick_combat(&f.world_data, &f.store, &mut f.state, land_at, &mut out);
        out.clear();
        apply_damage_with_stats(
            &f.world_data,
            &f.store,
            &mut f.state,
            player_id,
            mob_id,
            500,
            land_at + 100,
            &mut out,
        );
        assert!(f.state.npc_world.npcs.get(&mob_id).unwrap().dead);
        // Another character owns the spoil mark.
        f.state.npc_world.npcs.get_mut(&mob_id).unwrap().spoil.as_mut().unwrap().spoiler_id =
            i64::from(player_id) + 1;
        f.state.sessions.get_mut(&1).unwrap().target_id = Some(mob_id as i32);
        out.clear();
        handle_skill_use_request(&f.world_data, &f.store, &mut f.state, 1, 42, false, &mut out);
        assert_eq!(
            packets_of(&out).iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x25],
            "Sweep must be refused for a non-spoiler"
        );
        assert!(f.state.npc_world.npcs.contains_key(&mob_id), "corpse preserved");
        let inv = equip_inventory_snapshot(&f.store, i64::from(player_id));
        assert!(inv.iter().all(|&(id, _)| id != SPOIL_ITEM_ID));
    }

    /// A dead, unspoiled monster corpse is not sweepable (negative control).
    #[test]
    fn sweep_rejects_unspoiled_corpse() {
        let mut f = spoil_fixture(1, 100.0, false);
        let t0 = f.state.wall_clock.now_ms();
        let player_id = f.player_id;
        let mob_id = f.mob_id;
        let mut out = Vec::new();
        apply_damage_with_stats(
            &f.world_data,
            &f.store,
            &mut f.state,
            player_id,
            mob_id,
            500,
            t0 + 100,
            &mut out,
        );
        assert!(f.state.npc_world.npcs.get(&mob_id).unwrap().dead);
        assert_eq!(
            die_sweepable_flag(&packets_of(&out)),
            Some(0),
            "unspoiled corpse must not be flagged sweepable"
        );
        out.clear();
        tick_npc_lifecycle(&mut f.state, t0 + 700, 3200.0, true, &mut out);
        assert!(
            !f.state.npc_world.npcs.contains_key(&mob_id),
            "unspoiled corpse decays at its normal 500 ms corpse time"
        );
    }

    #[test]
    fn party_spoil_loot_modes_respect_0_1_2_3_4_full_skip_and_refusal() {
        let mut f = spoil_fixture(1, 100.0, false);
        let p1 = f.player_id;
        let p2 = add_second_player(&mut f, 1, "PartySweepPeer");
        let p1_id = i64::from(p1);
        let p2_id = i64::from(p2);
        let pid = f
            .state
            .sim
            .parties
            .insert_test_party(p1_id, 0, &[(p1_id, "Sweeper"), (p2_id, "PartySweepPeer")]);
        let item_count = |st: &Arc<Mutex<WorldStore>>, char_id: i64, self_id: u32| -> i64 {
            st.lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .filter(|it| it.self_id == self_id)
                .map(|it| it.amount)
                .sum()
        };
        let reset_corpse = |state: &mut WorldState, mob_id: u32, npc_self_id: u32, x: f32| {
            let mut template = test_mob(npc_self_id, 1, 100.0);
            template.self_id = npc_self_id;
            let template = Arc::new(template);
            state.npc_world.npcs.insert(
                mob_id,
                super::super::npc_world::NpcInstance {
                    id: mob_id,
                    template: Arc::clone(&template),
                    blueprint: Some(Arc::new(super::super::npc_world::SpawnBlueprint {
                        template,
                        fixed_coord: None,
                        bounds: Arc::from([]),
                        respawn_sec: 10,
                        bias_sec: 0,
                        period: SpawnPeriod::Always,
                        aggro_radius: 0.0,
                        clan_name: Arc::from(""),
                        help_radius: 0.0,
                        has_spoils: true,
                    })),
                    head: 0,
                    dead: true,
                    state_run: false,
                    state_attack: false,
                    show_summon_animation: false,
                    combat: None,
                    spoil: Some(NpcSpoilState {
                        spoiled: true,
                        swept: false,
                        spoiler_id: p1_id,
                        spoiled_at_ms: 1,
                    }),
                    sown: None,
                    home_x: x as i32,
                    home_y: PLAYER_Y as i32,
                    home_z: PLAYER_Z as i32,
                },
            );
            let _ = state.hot_world.upsert_entity(EntitySpec {
                entity_id: mob_id,
                flags: 0,
                hp: 0.0,
                max_hp: 100.0,
                mp: 0.0,
                max_mp: 44.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x,
                y: PLAYER_Y,
                z: PLAYER_Z,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            });
        };

        let mut out = Vec::new();
        // Modes 0, 1, 3 must keep spoil on sweeper (p1) and leave loot_cursor untouched.
        for mode in [0, 1, 3] {
            let p1_before = item_count(&f.store, p1_id, SPOIL_ITEM_ID);
            let p2_before = item_count(&f.store, p2_id, SPOIL_ITEM_ID);
            f.state.sim.parties.groups_mut_for_test(pid, mode, 1);
            reset_corpse(&mut f.state, 999_001, MOB_SELF_ID, MOB_X as f32);
            out.clear();
            land_sweep(&f.world_data, &f.store, &mut f.state, 1, p1, 999_001, &mut out);
            assert_eq!(
                item_count(&f.store, p1_id, SPOIL_ITEM_ID),
                p1_before + 1,
                "mode {mode} must award spoil to sweeper"
            );
            assert_eq!(
                item_count(&f.store, p2_id, SPOIL_ITEM_ID),
                p2_before,
                "mode {mode} must not route spoil to p2"
            );
            assert_eq!(
                f.state.sim.parties.party_loot_cursor(pid),
                1,
                "mode {mode} spoil must not advance loot_cursor"
            );
        }

        // Mode 4 (By Turn incl. Spoil): cursor 0 -> p1 (cursor 1), cursor 1 -> p2 (cursor 2).
        let p1_b4 = item_count(&f.store, p1_id, SPOIL_ITEM_ID);
        let p2_b4 = item_count(&f.store, p2_id, SPOIL_ITEM_ID);
        f.state.sim.parties.groups_mut_for_test(pid, 4, 0);
        reset_corpse(&mut f.state, 999_002, MOB_SELF_ID, MOB_X as f32);
        land_sweep(&f.world_data, &f.store, &mut f.state, 1, p1, 999_002, &mut out);
        reset_corpse(&mut f.state, 999_003, MOB_SELF_ID, MOB_X as f32);
        land_sweep(&f.world_data, &f.store, &mut f.state, 1, p1, 999_003, &mut out);
        assert_eq!(item_count(&f.store, p1_id, SPOIL_ITEM_ID), p1_b4 + 1);
        assert_eq!(item_count(&f.store, p2_id, SPOIL_ITEM_ID), p2_b4 + 1);
        assert_eq!(f.state.sim.parties.party_loot_cursor(pid), 2);

        // Mode 2 (Random incl. Spoil): over repeated sweeps, both members receive spoils.
        let p1_m2 = item_count(&f.store, p1_id, SPOIL_ITEM_ID);
        let p2_m2 = item_count(&f.store, p2_id, SPOIL_ITEM_ID);
        f.state.sim.parties.groups_mut_for_test(pid, 2, 0);
        for i in 0..24u32 {
            reset_corpse(&mut f.state, 999_100 + i, MOB_SELF_ID, MOB_X as f32);
            land_sweep(&f.world_data, &f.store, &mut f.state, 1, p1, 999_100 + i, &mut out);
        }
        assert!(item_count(&f.store, p1_id, SPOIL_ITEM_ID) > p1_m2);
        assert!(item_count(&f.store, p2_id, SPOIL_ITEM_ID) > p2_m2);
        assert_eq!(f.state.sim.parties.party_loot_cursor(pid), 0);

        // Full inventory skip in mode 4: fill p2 to 80 slots; cursor 1 must skip p2 -> p1 (cursor 3).
        {
            let mut st = f.store.lock().unwrap();
            for _ in 0..80 {
                st.add_item(
                    p2_id,
                    AddItemSpec {
                        self_id: 1,
                        name: "Short Sword".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            }
        }
        let p1_skip = item_count(&f.store, p1_id, SPOIL_ITEM_ID);
        let p2_skip = item_count(&f.store, p2_id, SPOIL_ITEM_ID);
        f.state.sim.parties.groups_mut_for_test(pid, 4, 1);
        reset_corpse(&mut f.state, 999_004, MOB_SELF_ID, MOB_X as f32);
        land_sweep(&f.world_data, &f.store, &mut f.state, 1, p1, 999_004, &mut out);
        assert_eq!(item_count(&f.store, p1_id, SPOIL_ITEM_ID), p1_skip + 1);
        assert_eq!(item_count(&f.store, p2_id, SPOIL_ITEM_ID), p2_skip);
        assert_eq!(f.state.sim.parties.party_loot_cursor(pid), 3);

        // Negative control: when BOTH members are full, sweep refuses and preserves the corpse unswept.
        {
            let mut st = f.store.lock().unwrap();
            for _ in 0..80 {
                st.add_item(
                    p1_id,
                    AddItemSpec {
                        self_id: 1,
                        name: "Short Sword".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            }
        }
        f.state.sim.parties.groups_mut_for_test(pid, 4, 1);
        reset_corpse(&mut f.state, 999_005, MOB_SELF_ID, MOB_X as f32);
        out.clear();
        land_sweep(&f.world_data, &f.store, &mut f.state, 1, p1, 999_005, &mut out);
        let ops: Vec<u8> = packets_of(&out).iter().map(|p| p[0]).collect();
        assert!(ops.contains(&0x25), "ActionFailed expected when all recipients full");
        let p2_sysmsgs: Vec<i32> = out
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(2, frame) if frame.len() >= 7 && frame[2] == 0x64 => {
                    Some(i32::from_le_bytes([frame[3], frame[4], frame[5], frame[6]]))
                }
                _ => None,
            })
            .collect();
        assert!(
            p2_sysmsgs.contains(&CONSOLE_INVENTORY_FULL),
            "first blocked turn recipient (conn 2) must receive inventory-full SysMsg 129, got {p2_sysmsgs:?}"
        );
        assert!(f.state.npc_world.npcs.contains_key(&999_005), "corpse must remain unswept");
        assert!(!f.state.npc_world.npcs[&999_005].spoil.unwrap().swept);
        assert_eq!(f.state.sim.parties.party_loot_cursor(pid), 1);

        // Regression: pending delta for an already-held stackable item must NOT allocate a phantom slot
        // at 79/80 inventory slots when checking a new stackable item.
        {
            let mut st = f.store.lock().unwrap();
            let ch_items = st.character_by_id(p1_id).unwrap().items;
            let first_sword = ch_items.iter().find(|it| it.self_id == 1).unwrap().id;
            let _ = st.consume_item(p1_id, first_sword, 1, false).unwrap();
            let st_ref = &st;
            let already_held = super::super::ground_items::ProjectedItemDelta {
                self_id: SPOIL_ITEM_ID,
                amount: 1,
                enchant: 0,
                stackable: true,
                mass: 0.0,
                has_pet_data: false,
            };
            let new_item_refusal = super::super::ground_items::actor_pickup_capacity_refusal(
                &f.world_data,
                st_ref,
                p1_id,
                4,
                0,
                100_000.0,
                1831,
                0,
                true,
                0.0,
                1,
                false,
                &[already_held],
            );
            assert_eq!(
                new_item_refusal, None,
                "pending already-held stackable must not consume an extra slot at 79/80"
            );
        }
    }

    #[test]
    fn enchanted_sweeper_restores_mp_scaled_by_level_gap() {
        let mut f = spoil_fixture(1, 100.0, false);
        let p1 = f.player_id;
        let p1_id = i64::from(p1);
        let mob = f.mob_id;
        let insert_corpse = |state: &mut WorldState, mob_id: u32, level: i32| {
            let mut template = test_mob(MOB_SELF_ID, level, 100.0);
            template.self_id = MOB_SELF_ID;
            let template = Arc::new(template);
            state.npc_world.npcs.insert(
                mob_id,
                super::super::npc_world::NpcInstance {
                    id: mob_id,
                    template: Arc::clone(&template),
                    blueprint: Some(Arc::new(super::super::npc_world::SpawnBlueprint {
                        template,
                        fixed_coord: None,
                        bounds: Arc::from([]),
                        respawn_sec: 10,
                        bias_sec: 0,
                        period: SpawnPeriod::Always,
                        aggro_radius: 0.0,
                        clan_name: Arc::from(""),
                        help_radius: 0.0,
                        has_spoils: true,
                    })),
                    head: 0,
                    dead: true,
                    state_run: false,
                    state_attack: false,
                    show_summon_animation: false,
                    combat: None,
                    spoil: Some(NpcSpoilState {
                        spoiled: true,
                        swept: false,
                        spoiler_id: p1_id,
                        spoiled_at_ms: state.wall_clock.now_ms(),
                    }),
                    sown: None,
                    home_x: MOB_X,
                    home_y: PLAYER_Y as i32,
                    home_z: PLAYER_Z as i32,
                },
            );
            let _ = state.hot_world.upsert_entity(EntitySpec {
                entity_id: mob_id,
                flags: 0,
                hp: 0.0,
                max_hp: 100.0,
                mp: 0.0,
                max_mp: 44.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: MOB_X as f32,
                y: PLAYER_Y,
                z: PLAYER_Z,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            });
        };
        // Set persisted caster level to 50 so stat refresh keeps a high max_mp cap,
        // and verify enchanted Sweeper (42:155) grants +15 MP at level diff 0.
        f.store.lock().unwrap().record_experience(p1_id, 50, 0, 0, true).unwrap();
        f.state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 50;
        let _ = f.state.hot_world.set_vitals(p1, 500.0, 500.0, 100.0, 500.0, 0.0, 0.0);
        insert_corpse(&mut f.state, mob, 50);
        let mut out = Vec::new();
        land_sweep_with_level(&f.world_data, &f.store, &mut f.state, 1, p1, mob, 155, &mut out);
        let mp_after_full = f.state.hot_world.get_entity(p1).unwrap().mp;
        assert_eq!(mp_after_full, 115.0);

        // Negative control: unenchanted sweep (level 1) and out-of-range level (171) grant 0 MP.
        let mob2 = 999_200;
        insert_corpse(&mut f.state, mob2, 50);
        land_sweep_with_level(&f.world_data, &f.store, &mut f.state, 1, p1, mob2, 1, &mut out);
        assert_eq!(f.state.hot_world.get_entity(p1).unwrap().mp, 115.0);
        let mob_hi = 999_202;
        insert_corpse(&mut f.state, mob_hi, 50);
        land_sweep_with_level(&f.world_data, &f.store, &mut f.state, 1, p1, mob_hi, 171, &mut out);
        assert_eq!(f.state.hot_world.get_entity(p1).unwrap().mp, 115.0);

        // Level-gap attenuation: caster 55 vs target 50 -> 50% of 15 => floor(7.5) = 7 MP.
        let mob3 = 999_201;
        f.store.lock().unwrap().record_experience(p1_id, 55, 0, 0, true).unwrap();
        f.state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 55;
        let _ = f.state.hot_world.set_vitals(p1, 500.0, 500.0, 115.0, 500.0, 0.0, 0.0);
        insert_corpse(&mut f.state, mob3, 50);
        land_sweep_with_level(&f.world_data, &f.store, &mut f.state, 1, p1, mob3, 155, &mut out);
        assert_eq!(f.state.hot_world.get_entity(p1).unwrap().mp, 122.0);
    }
}
