//! `SkillsList` (`0x3f`) and `RequestSkillCoolTime` (`0x9d`) responses, including
//! equipped armor-set passive skills and the per-connection skill reuse table.
//!
//! Reference client behavior: `SkillsList` replies with `ExStorageMaxCount` first and
//! then a `SkillsList` (`0x58`) carrying learned skills plus active armor-set and
//! shield-set passive skill ids; `RequestSkillCoolTime` replies with `SkillCoolTime`
//! (`0xc1`) built from the live reuse deadlines.

use std::time::{SystemTime, UNIX_EPOCH};

use std::collections::BTreeMap;

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_console_text, encode_skill_cool_time, ConsoleParam,
};
use l2_c4_protocol::social_responses::{
    encode_acquire_skill_info, encode_acquire_skill_list, encode_skills_list,
};
use l2_hot_world_core::{FLAG_ALIVE, FLAG_COMBAT};
use l2_items_core::armor_sets::{active_set_indices, resolve_skill, ARMOR_SETS};

use crate::data_loader::LoadedWorldData;
use crate::persistence::{AcquireSkillError, ItemRecord, NewSkillSpec};

use super::admin::{
    broadcast_char_info_to_viewers, class_lineage, is_extra_skill_trainer, is_skill_trainer_npc,
    is_temple_priest,
};
use super::packets::build_items_list_sorted_packet;
use super::progression::{
    build_actor_user_info_with_effects, load_actor_record_for_refresh, send_full_status_update,
    send_skills_and_shortcut_refresh,
};
use super::teleport::has_nearby_talk_npc;
use super::*;

pub(super) const SYSMSG_ITEM_MISSING_TO_LEARN_SKILL: i32 = 276;
pub(super) const SYSMSG_LEARNED_SKILL_S1: i32 = 277;
pub(super) const SYSMSG_NOT_ENOUGH_SP_TO_LEARN_SKILL: i32 = 278;

const ACQUIRE_SKILL_TYPE_NORMAL: i32 = 0;
const ACQUIRE_REQ_TYPE_SPELLBOOK: i32 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LearnableSkill {
    pub(super) self_id: u32,
    pub(super) name: String,
    pub(super) passive: bool,
    pub(super) next_level: i32,
    pub(super) max_level: i32,
    pub(super) sp_cost: i64,
    pub(super) book_item_id: Option<u32>,
    pub(super) book_item_count: i64,
}

/// Computes the exact list of next-level normal skills learnable by `(class_id, char_level)`
/// across the character's C4 class lineage, respecting `known_skills` and `c4-skill-books.json`.
pub(super) fn learnable_skills_for_actor(
    world_data: &LoadedWorldData,
    class_id: i32,
    char_level: i32,
    known_skills: &HashMap<i32, (i32, bool)>,
) -> Vec<LearnableSkill> {
    // Map skill_id -> (name, BTreeMap<skill_level, (min_p_level, sp_cost)>)
    let mut merged: BTreeMap<u32, (String, BTreeMap<i32, (i32, i64)>)> = BTreeMap::new();
    for cid in class_lineage(class_id) {
        let Ok(cid_u32) = u32::try_from(cid) else {
            continue;
        };
        let Some(entries) = world_data.skill_trees.get(&cid_u32) else {
            continue;
        };
        for entry in entries {
            let slot = merged
                .entry(entry.self_id)
                .or_insert_with(|| (entry.name.clone(), BTreeMap::new()));
            if slot.0.is_empty() && !entry.name.is_empty() {
                slot.0 = entry.name.clone();
            }
            for lv in &entry.levels {
                slot.1
                    .entry(lv.level)
                    .and_modify(|cur| {
                        if lv.p_level < cur.0 {
                            *cur = (lv.p_level, lv.sp.max(0));
                        }
                    })
                    .or_insert((lv.p_level, lv.sp.max(0)));
            }
        }
    }

    let mut out = Vec::new();
    for (self_id, (tree_name, levels)) in merged {
        let Some(def) = world_data.skill_def(self_id) else {
            continue;
        };
        let max_level = levels
            .iter()
            .filter(|(_, (p_level, _))| *p_level <= char_level)
            .map(|(&lv, _)| lv)
            .max()
            .unwrap_or(0);
        if max_level == 0 {
            continue;
        }
        let known_lv = known_skills
            .get(&(self_id as i32))
            .map_or(0, |&(lv, _)| lv.max(0));
        let next = levels.iter().find_map(|(&lv, &(p_level, sp_cost))| {
            if lv > known_lv && p_level <= char_level && def.resolve_level(lv).is_some() {
                Some((lv, sp_cost))
            } else {
                None
            }
        });
        let Some((next_level, sp_cost)) = next else {
            continue;
        };
        let (book_item_id, book_item_count) = if let Some((bid, cnt)) =
            l2_skills_core::lifecycle::skill_learn_item_override(self_id, next_level)
        {
            (Some(bid), cnt)
        } else if known_lv == 0 {
            match world_data.skill_books.get(&self_id).copied() {
                Some(bid) => (Some(bid), 1),
                None => (None, 0),
            }
        } else {
            (None, 0)
        };
        out.push(LearnableSkill {
            self_id,
            name: if tree_name.is_empty() {
                def.name.clone()
            } else {
                tree_name
            },
            passive: def.passive,
            next_level,
            max_level,
            sp_cost,
            book_item_id,
            book_item_count,
        });
    }
    out
}

fn nearby_trainer_npc(state: &WorldState, conn_id: u64) -> Option<(u32, u32)> {
    let (npc_obj_id, npc_self_id) = has_nearby_talk_npc(state, conn_id)?;
    let npc = state.npc_world.npcs.get(&npc_obj_id)?;
    if is_temple_priest(npc_self_id)
        || is_extra_skill_trainer(npc_self_id)
        || is_skill_trainer_npc(&npc.template.kind, &npc.template.title)
    {
        Some((npc_obj_id, npc_self_id))
    } else {
        None
    }
}

fn is_actor_busy_for_skill_learn(state: &WorldState, conn_id: u64) -> bool {
    let Some(s) = state.sessions.get(&conn_id) else {
        return true;
    };
    let Some(actor) = s.actor.as_ref() else {
        return true;
    };
    let now_ms = state.wall_clock.now_ms();
    let Some(snap) = state.hot_world.get_entity(actor.char_id as u32) else {
        return true;
    };
    let dead = (snap.flags & FLAG_ALIVE) == 0;
    let in_combat = (snap.flags & FLAG_COMBAT) != 0;
    dead || in_combat
        || actor.private_store_type != 0
        || s.private_store.is_some()
        || s.combat.active_cast.is_some()
        || s.combat.pending_hit.is_some()
        || s.combat.swing_end_ms > now_ms
        || s.active_merchant_trade.is_some()
        || s.active_trade.is_some()
        || s.active_enchant_item.is_some()
}

fn emit_acquire_skill_list(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    class_id: i32,
    char_level: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let known = state
        .sessions
        .get(&conn_id)
        .map(|s| s.known_skills.clone())
        .unwrap_or_default();
    let learnable = learnable_skills_for_actor(world_data, class_id, char_level, &known);
    let rows: Vec<(i32, i32, i32, i32, i32)> = learnable
        .iter()
        .map(|sk| {
            let sp_i32 = i32::try_from(sk.sp_cost.clamp(0, i64::from(i32::MAX))).unwrap_or(i32::MAX);
            (
                sk.self_id as i32,
                sk.next_level,
                sk.max_level,
                sp_i32,
                i32::from(sk.book_item_id.is_some()),
            )
        })
        .collect();
    let pkt = encode_acquire_skill_list(ACQUIRE_SKILL_TYPE_NORMAL, &rows);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

/// Handles `bypass -h skill-learn`: verifies a nearby trainer NPC and sends `AquireSkillList` (`0x8a`).
pub(super) fn handle_bypass_skill_learn(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    _parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((npc_obj_id, _)) = nearby_trainer_npc(state, conn_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if is_actor_busy_for_skill_learn(state, conn_id) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some((class_id, char_level)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let a = s.actor.as_ref()?;
        Some((a.class_id, a.level))
    }) else {
        return;
    };
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.active_skill_trainer = Some(npc_obj_id);
    }
    emit_acquire_skill_list(&runtime.world_data, state, conn_id, class_id, char_level, outbound);
}

fn push_skill_id(ids: &mut Vec<i32>, skill_id: i32) {
    if skill_id != 0 && resolve_skill(skill_id).is_some() && !ids.contains(&skill_id) {
        ids.push(skill_id);
    }
}

/// Active armor-set passive skill ids for the equipped item self ids, in
/// `C4ArmorSets.effectsForEquippedIds` order: each active set's skill id, then its
/// shield bonus skill id when the matching shield is equipped.
pub(super) fn active_armor_set_skill_ids(equipped_self_ids: &[i32]) -> Vec<i32> {
    let mut ids = Vec::new();
    for set_index in active_set_indices(equipped_self_ids) {
        let Some(set) = ARMOR_SETS.get(set_index as usize) else {
            continue;
        };
        push_skill_id(&mut ids, set.skill_id);
        if set.shield != 0
            && set.shield_skill_id != 0
            && equipped_self_ids.contains(&set.shield)
        {
            push_skill_id(&mut ids, set.shield_skill_id);
        }
    }
    ids
}

/// Equipped item self ids of `items`, deduplicated in row order.
pub(super) fn equipped_self_ids(items: &[ItemRecord]) -> Vec<i32> {
    let mut equipped = Vec::new();
    for item in items {
        if item.equipped && item.amount > 0 {
            let self_id = item.self_id as i32;
            if !equipped.contains(&self_id) {
                equipped.push(self_id);
            }
        }
    }
    equipped
}

/// Active armor-set passive skill ids for a character's item rows.
pub(super) fn armor_set_skill_ids_for_items(items: &[ItemRecord]) -> Vec<i32> {
    active_armor_set_skill_ids(&equipped_self_ids(items))
}

/// Builds `SkillsList` (`0x58`): learned skills as `[passive, level, self_id]`
/// followed by armor-set passives `[1, 1, id]` not already learned in the skillbook.
pub(super) fn build_skills_list_packet(
    learned: &[(i32, i32, bool)],
    armor_set_ids: &[i32],
) -> Vec<u8> {
    let mut entries = Vec::with_capacity((learned.len() + armor_set_ids.len()) * 3);
    let mut learned_ids = Vec::with_capacity(learned.len());
    for &(self_id, level, passive) in learned {
        entries.extend_from_slice(&[i32::from(passive), level, self_id]);
        learned_ids.push(self_id);
    }
    for &skill_id in armor_set_ids {
        if !learned_ids.contains(&skill_id) {
            entries.extend_from_slice(&[1, 1, skill_id]);
        }
    }
    encode_skills_list(&entries)
}

/// Real Unix wall-clock milliseconds for the cooldown persistence boundary.
///
/// Session deadlines use `WallClock` uptime milliseconds, while persisted `until`
/// values use real Unix epoch so JS database rows and restarts agree. QA-only
/// accelerated world clocks (`L2NODE_WORLD_TIME_SCALE`) do not advance real Unix
/// time, so epochs saved in an accelerated run are skewed relative to the
/// simulated world clock; production servers run the wall clock 1:1.
fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|delta| delta.as_millis() as u64)
        .unwrap_or(0)
}

/// Cooldown row level for API/packet metadata: prefer the level captured with
/// the reuse row (JS SkillReuse preserves it), then the learned skill level.
fn cooldown_level(session: &ConnSession, skill_id: u32) -> i32 {
    session
        .skill_reuse_level
        .get(&skill_id)
        .copied()
        .filter(|&level| level > 0)
        .or_else(|| {
            session
                .known_skills
                .get(&(skill_id as i32))
                .map(|&(level, _)| level)
                .filter(|&level| level > 0)
        })
        .unwrap_or(1)
}

/// Serializes active reuse deadlines into JS-compatible `characters.skillCooldowns`
/// JSON. The session maps use the server's monotonic uptime milliseconds, while
/// the persisted `until` is Unix epoch milliseconds (like `SkillReuse` in the JS
/// server and `effects.rs` `expiresAt`); conversion happens only at this
/// persistence boundary.
pub(super) fn serialize_skill_cooldowns(session: &ConnSession, now_ms: u64) -> String {
    serialize_skill_cooldowns_at(session, now_ms, unix_now_ms())
}

fn serialize_skill_cooldowns_at(
    session: &ConnSession,
    now_ms: u64,
    unix_now_ms: u64,
) -> String {
    let mut rows: Vec<(u32, u64, i32, u64)> = session
        .skill_reuse_until
        .iter()
        .filter(|&(_, &until)| until > now_ms)
        .map(|(&skill_id, &until)| {
            let remaining_ms = until.saturating_sub(now_ms);
            let until_epoch = unix_now_ms.saturating_add(remaining_ms);
            let stored_duration = session
                .skill_reuse_duration_ms
                .get(&skill_id)
                .copied()
                .unwrap_or(0);
            let level = cooldown_level(session, skill_id);
            (skill_id, until_epoch, level, stored_duration.max(remaining_ms))
        })
        .collect();
    rows.sort_by_key(|row| row.0);
    let values: Vec<serde_json::Value> = rows
        .into_iter()
        .map(|(id, until, level, duration)| {
            serde_json::json!({
                "id": id,
                "until": until,
                "level": level,
                "duration": duration,
            })
        })
        .collect();
    serde_json::to_string(&values).unwrap_or_else(|_| "[]".to_string())
}

/// Restores active reuse deadlines from the JS-compatible `skillCooldowns` JSON
/// (`SkillReuse.restore`): positive integer ids, finite epoch `until` strictly in
/// the future relative to Unix now, level defaults to 1, and `duration` is at
/// least the remaining time. Rows expired while offline are dropped; invalid
/// JSON or rows are ignored and any previous state is cleared.
pub(super) fn restore_skill_cooldowns(session: &mut ConnSession, raw: &str, now_ms: u64) {
    restore_skill_cooldowns_at(session, raw, now_ms, unix_now_ms());
}

fn restore_skill_cooldowns_at(
    session: &mut ConnSession,
    raw: &str,
    now_ms: u64,
    unix_now_ms: u64,
) {
    session.skill_reuse_until.clear();
    session.skill_reuse_duration_ms.clear();
    session.skill_reuse_level.clear();
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(raw) else {
        return;
    };
    let Some(rows) = parsed.as_array() else {
        return;
    };
    let floor_non_negative = |value: &serde_json::Value| -> Option<u64> {
        value.as_u64().or_else(|| {
            value
                .as_f64()
                .filter(|number| number.is_finite() && *number >= 0.0)
                .map(|number| number.floor() as u64)
        })
    };
    for row in rows {
        let Some(obj) = row.as_object() else {
            continue;
        };
        let id = obj
            .get("id")
            .and_then(serde_json::Value::as_i64)
            .filter(|value| *value > 0 && *value <= i64::from(u32::MAX));
        let Some(id) = id else {
            continue;
        };
        let until_epoch = obj.get("until").and_then(floor_non_negative);
        let Some(until_epoch) = until_epoch.filter(|until| *until > unix_now_ms) else {
            continue;
        };
        let remaining_ms = until_epoch - unix_now_ms;
        let stored_duration = obj
            .get("duration")
            .and_then(floor_non_negative)
            .unwrap_or(0);
        let level = obj
            .get("level")
            .and_then(|value| {
                value.as_i64().or_else(|| {
                    value
                        .as_f64()
                        .filter(|number| number.is_finite() && *number >= 0.0)
                        .map(|number| number.floor() as i64)
                })
            })
            .filter(|level| *level > 0 && *level <= i64::from(i32::MAX))
            .map(|level| level as i32)
            .unwrap_or(1);
        session
            .skill_reuse_until
            .insert(id as u32, now_ms.saturating_add(remaining_ms));
        session
            .skill_reuse_duration_ms
            .insert(id as u32, stored_duration.max(remaining_ms));
        session.skill_reuse_level.insert(id as u32, level);
    }
}

/// Builds `SkillCoolTime` (`0xc1`) entries `[id, level, durationSec, remainingSec, ...]`
/// for active reuse deadlines, sorted by skill id for deterministic packets.
pub(super) fn build_skill_cool_time_entries(session: &ConnSession, now_ms: u64) -> Vec<i32> {
    let mut rows: Vec<(i32, i32, i32, i32)> = Vec::new();
    for (&skill_id_u32, &until) in &session.skill_reuse_until {
        if until <= now_ms {
            continue;
        }
        let Ok(skill_id) = i32::try_from(skill_id_u32) else {
            continue;
        };
        let remaining_ms = until - now_ms;
        let duration_ms = session
            .skill_reuse_duration_ms
            .get(&skill_id_u32)
            .copied()
            .unwrap_or(0)
            .max(remaining_ms);
        let level = cooldown_level(session, skill_id_u32);
        let duration_sec = (duration_ms / 1000).min(i64::from(i32::MAX) as u64) as i32;
        let remaining_sec = (remaining_ms / 1000).min(i64::from(i32::MAX) as u64) as i32;
        rows.push((skill_id, level, duration_sec, remaining_sec));
    }
    rows.sort_by_key(|row| row.0);
    let mut entries = Vec::with_capacity(rows.len() * 4);
    for (skill_id, level, duration_sec, remaining_sec) in rows {
        entries.extend_from_slice(&[skill_id, level, duration_sec, remaining_sec]);
    }
    entries
}

/// Queues a `SkillCoolTime` (`0xc1`) packet for the session's current reuse timers.
pub(super) fn send_skill_cool_time(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let now_ms = state.wall_clock.now_ms();
    let Some(pkt) = state
        .sessions
        .get(&conn_id)
        .map(|session| encode_skill_cool_time(&build_skill_cool_time_entries(session, now_ms)))
    else {
        return;
    };
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

impl GameRuntime {
    /// Handles `RequestSkillList` (`0x3f`): sends `ExStorageMaxCount` then `SkillsList`.
    pub(super) fn on_skills_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(char_id) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|actor| actor.char_id))
        else {
            return;
        };
        let (learned, armor_set_ids) = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            let Some(character) = store.character_by_id(char_id) else {
                return;
            };
            let learned = store.skills_for_character(char_id);
            let armor_set_ids = armor_set_skill_ids_for_items(&character.items);
            (learned, armor_set_ids)
        };

        super::private_store::send_ex_storage_max_count(state, conn_id, outbound);
        let pkt = build_skills_list_packet(&learned, &armor_set_ids);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    /// Handles `RequestSkillCoolTime` (`0x9d`).
    pub(super) fn on_request_skill_cool_time(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let in_world_actor = state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.phase == ConnPhase::InWorld && s.actor.is_some());
        if !in_world_actor {
            return;
        }
        send_skill_cool_time(state, conn_id, outbound);
    }

    /// Handles `RequestAcquireSkillInfo` (`0x6b`): sends `AquireSkillInfo` (`0x8b`).
    pub(super) fn on_request_acquire_skill_info(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        skill_id: i32,
        level: i32,
        skill_type: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((class_id, char_level, active_trainer, known)) =
            state.sessions.get(&conn_id).and_then(|s| {
                if s.phase != ConnPhase::InWorld {
                    return None;
                }
                let a = s.actor.as_ref()?;
                Some((a.class_id, a.level, s.active_skill_trainer, s.known_skills.clone()))
            })
        else {
            return;
        };
        if skill_type != ACQUIRE_SKILL_TYPE_NORMAL
            || skill_id <= 0
            || level <= 0
            || is_actor_busy_for_skill_learn(state, conn_id)
            || active_trainer.is_none()
            || nearby_trainer_npc(state, conn_id).map(|(oid, _)| oid) != active_trainer
        {
            let msg = encode_console_text(SYSMSG_ITEM_MISSING_TO_LEARN_SKILL, &[]);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let learnable = learnable_skills_for_actor(&self.world_data, class_id, char_level, &known);
        let Some(entry) = learnable
            .iter()
            .find(|sk| sk.self_id as i32 == skill_id && sk.next_level == level)
        else {
            let msg = encode_console_text(SYSMSG_ITEM_MISSING_TO_LEARN_SKILL, &[]);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let sp_i32 = i32::try_from(entry.sp_cost.clamp(0, i64::from(i32::MAX))).unwrap_or(i32::MAX);
        let reqs: Vec<(i32, i32, i32, i32)> = entry
            .book_item_id
            .map(|bid| {
                let count_i32 =
                    i32::try_from(entry.book_item_count.clamp(1, i64::from(i32::MAX))).unwrap_or(1);
                vec![(ACQUIRE_REQ_TYPE_SPELLBOOK, bid as i32, count_i32, 0)]
            })
            .unwrap_or_default();
        let pkt = encode_acquire_skill_info(skill_id, level, sp_i32, ACQUIRE_SKILL_TYPE_NORMAL, &reqs);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    /// Handles `RequestAcquireSkill` (`0x6c`): atomically validates eligibility, deducts SP,
    /// consumes any required spellbook, persists the skill, refreshes stats/packets/trainer list.
    pub(super) fn on_request_acquire_skill(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        skill_id: i32,
        level: i32,
        skill_type: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, class_id, char_level, active_trainer, known)) =
            state.sessions.get(&conn_id).and_then(|s| {
                if s.phase != ConnPhase::InWorld {
                    return None;
                }
                let a = s.actor.as_ref()?;
                Some((
                    a.char_id,
                    a.class_id,
                    a.level,
                    s.active_skill_trainer,
                    s.known_skills.clone(),
                ))
            })
        else {
            return;
        };
        if skill_type != ACQUIRE_SKILL_TYPE_NORMAL
            || skill_id <= 0
            || level <= 0
            || is_actor_busy_for_skill_learn(state, conn_id)
            || active_trainer.is_none()
            || nearby_trainer_npc(state, conn_id).map(|(oid, _)| oid) != active_trainer
        {
            let msg = encode_console_text(SYSMSG_ITEM_MISSING_TO_LEARN_SKILL, &[]);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let learnable = learnable_skills_for_actor(&self.world_data, class_id, char_level, &known);
        let Some(entry) = learnable
            .iter()
            .find(|sk| sk.self_id as i32 == skill_id && sk.next_level == level)
            .cloned()
        else {
            let msg = encode_console_text(SYSMSG_ITEM_MISSING_TO_LEARN_SKILL, &[]);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let spec = NewSkillSpec {
            self_id: entry.self_id,
            name: entry.name.clone(),
            passive: entry.passive,
            level: entry.next_level,
        };
        let (outcome, all_skills, after_items) = {
            let Ok(mut st) = self.store.lock() else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            match st.acquire_skill_atomic_with_count(
                char_id,
                entry.sp_cost,
                entry.book_item_id.map(|bid| (bid, entry.book_item_count)),
                &spec,
            ) {
                Ok(out) => {
                    let skills = st.skills_for_character(char_id);
                    let items = if out.consumed_book {
                        st.character_by_id(char_id).map(|c| c.items)
                    } else {
                        None
                    };
                    (out, skills, items)
                }
                Err(AcquireSkillError::InsufficientSp) => {
                    let msg = encode_console_text(SYSMSG_NOT_ENOUGH_SP_TO_LEARN_SKILL, &[]);
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &msg, outbound);
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                Err(AcquireSkillError::MissingItem | AcquireSkillError::UnexpectedLevel { .. }) => {
                    let msg = encode_console_text(SYSMSG_ITEM_MISSING_TO_LEARN_SKILL, &[]);
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &msg, outbound);
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                Err(_) => {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
            }
        };

        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.known_skills.clear();
            for &(sid, lv, passive) in &all_skills {
                session.known_skills.insert(sid, (lv, passive));
            }
        }
        let learned_msg = encode_console_text(
            SYSMSG_LEARNED_SKILL_S1,
            &[ConsoleParam::Skill {
                id: entry.self_id as i32,
                level: entry.next_level,
            }],
        );
        queue_send(&mut state.sessions, conn_id, &learned_msg, outbound);
        if outcome.consumed_book
            && let Some(ref items) = after_items
        {
            let items_pkt = build_items_list_sorted_packet(false, items);
            queue_send(&mut state.sessions, conn_id, &items_pkt, outbound);
        }
        if let Ok(st) = self.store.lock() {
            send_skills_and_shortcut_refresh(&st, state, conn_id, char_id, &all_skills, outbound);
        }

        // Recompute effective stats without full-healing HP/MP/CP (learning skills must not heal).
        if let Some(mut ch) = load_actor_record_for_refresh(&self.store, state, conn_id, char_id) {
            ch.sp = outcome.new_sp;
            let now_ms = state.wall_clock.now_ms();
            if let Some(snap) = state.hot_world.get_entity(char_id as u32) {
                ch.hp = f64::from(snap.hp);
                ch.mp = f64::from(snap.mp);
                ch.cp = f64::from(snap.cp);
            }
            if let Some((user_info_pkt, view, max_hp, max_mp, max_cp)) =
                build_actor_user_info_with_effects(state, conn_id, &self.world_data, &ch, now_ms)
            {
                let cur_hp = ch.hp.clamp(0.0, max_hp);
                let cur_mp = ch.mp.clamp(0.0, max_mp);
                let cur_cp = ch.cp.clamp(0.0, max_cp);
                let _ = state.hot_world.set_vitals(
                    char_id as u32,
                    cur_hp as f32,
                    max_hp as f32,
                    cur_mp as f32,
                    max_mp as f32,
                    cur_cp as f32,
                    max_cp as f32,
                );
                super::effects::set_player_regen_gated_at(
                    state,
                    char_id as u32,
                    now_ms,
                    view.hp_regen_per_s,
                    view.mp_regen_per_s,
                    view.cp_regen_per_s,
                );
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.actor = Some(view.clone());
                }
                ch.hp = cur_hp;
                ch.mp = cur_mp;
                ch.cp = cur_cp;
                super::sync_etc_status_flags(
                    &self.world_data,
                    state,
                    conn_id,
                    &ch,
                    view.weight_penalty,
                    outbound,
                );
                super::private_store::send_ex_storage_max_count(state, conn_id, outbound);
                queue_send(&mut state.sessions, conn_id, &user_info_pkt, outbound);
                send_full_status_update(
                    state, conn_id, &ch, &view, cur_hp, max_hp, cur_mp, max_mp, cur_cp, max_cp,
                    false, outbound,
                );
                if entry.passive {
                    broadcast_char_info_to_viewers(state, conn_id, outbound);
                }
            }
        }
        emit_acquire_skill_list(&self.world_data, state, conn_id, class_id, char_level, outbound);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use l2_c4_protocol::wire::PacketReader;

    fn item(id: i64, self_id: u32, equipped: bool, amount: i64) -> ItemRecord {
        ItemRecord {
            id,
            self_id,
            name: format!("Item {self_id}"),
            amount,
            enchant: 0,
            equipped,
            slot: 0,
            class1: 0,
            class2: 0,
        }
    }

    #[test]
    fn armor_set_and_shield_skill_ids_match_equipped_sets() {
        // Full Mithril set plus its shield: set skill 3502 then shield bonus 3543.
        assert_eq!(
            active_armor_set_skill_ids(&[58, 59, 47, 628]),
            vec![3502, 3543]
        );
        // No shield: only the set skill.
        assert_eq!(active_armor_set_skill_ids(&[58, 59, 47]), vec![3502]);
        // Missing head breaks the set; the shield bonus requires the active set.
        assert_eq!(active_armor_set_skill_ids(&[58, 59, 628]), Vec::<i32>::new());
        // A set with no shield component.
        assert_eq!(active_armor_set_skill_ids(&[23, 2386, 43]), vec![3500]);
        // Duplicate ids must not duplicate skill entries.
        assert_eq!(
            active_armor_set_skill_ids(&[58, 58, 59, 47, 628, 628]),
            vec![3502, 3543]
        );
        // Negative control: non-set equipment activates nothing.
        assert_eq!(
            active_armor_set_skill_ids(&[1146, 1147, 2369]),
            Vec::<i32>::new()
        );
    }

    #[test]
    fn equipped_self_ids_dedupes_and_skips_empty_or_unequipped_rows() {
        let items = vec![
            item(1, 58, true, 1),
            item(2, 58, true, 1),
            item(3, 59, true, 0),
            item(4, 47, false, 1),
            item(5, 628, true, 1),
        ];
        assert_eq!(equipped_self_ids(&items), vec![58, 628]);
        assert_eq!(
            armor_set_skill_ids_for_items(&items),
            Vec::<i32>::new(),
            "partial/empty rows cannot complete a set"
        );
    }

    #[test]
    fn skills_list_merges_learned_and_set_skills_without_duplicates() {
        let learned = vec![(194, 1, true), (1177, 3, false)];
        // 1177 is learned already, so it must not be appended again as a set id.
        let pkt = build_skills_list_packet(&learned, &[3502, 1177, 3543]);
        let mut r = PacketReader::new(&pkt);
        assert_eq!(r.opcode(), Some(0x58));
        assert_eq!(r.read_d().unwrap(), 4);
        let mut entries = Vec::new();
        for _ in 0..4 {
            entries.push((
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
            ));
        }
        assert_eq!(
            entries,
            vec![(1, 1, 194), (0, 3, 1177), (1, 1, 3502), (1, 1, 3543)]
        );
        // Negative control: empty learned/set lists produce a zero-count packet.
        let empty = build_skills_list_packet(&[], &[]);
        assert_eq!(PacketReader::new(&empty).read_d().unwrap(), 0);
    }

    #[test]
    fn skill_cool_time_entries_filter_expired_sort_and_use_duration_metadata() {
        let mut session = ConnSession::new([0u8; 8]);
        let now_ms = 100_000u64;
        session.skill_reuse_until.insert(1204, now_ms + 6_500);
        session.skill_reuse_until.insert(1177, now_ms + 3_000);
        session.skill_reuse_until.insert(1216, now_ms - 1);
        session.skill_reuse_duration_ms.insert(1204, 12_000);
        session.skill_reuse_duration_ms.insert(1177, 5_000);
        session.known_skills.insert(1204, (2, false));
        session.known_skills.insert(1177, (3, false));

        assert_eq!(
            build_skill_cool_time_entries(&session, now_ms),
            vec![
                1177, 3, 5, 3, // sorted by id: level 3, duration 5s, remaining 3s
                1204, 2, 12, 6, // stored duration (12s) wins over remaining (6.5s -> 6)
            ]
        );
        // Unknown skill level falls back to 1; zero-second remainder still reported.
        session.skill_reuse_until.clear();
        session.skill_reuse_until.insert(777, now_ms + 999);
        assert_eq!(
            build_skill_cool_time_entries(&session, now_ms),
            vec![777, 1, 0, 0]
        );
        // Negative control: expired-only map yields an empty entry list.
        session.skill_reuse_until.clear();
        session.skill_reuse_until.insert(1177, now_ms);
        assert!(build_skill_cool_time_entries(&session, now_ms).is_empty());
    }

    #[test]
    fn skill_cooldowns_serialize_and_restore_epoch_metadata_and_restart() {
        let wall_now = 1_000_000u64;
        let unix_now = 1_700_000_000_000u64;
        let mut session = ConnSession::new([0u8; 8]);
        session.known_skills.insert(1216, (2, false));
        session.skill_reuse_until.insert(1216, wall_now + 6_500);
        session.skill_reuse_duration_ms.insert(1216, 10_000);
        session.skill_reuse_level.insert(1216, 3);
        session.skill_reuse_until.insert(1177, wall_now + 3_000);
        session.skill_reuse_until.insert(9999, wall_now); // expired -> omitted

        let json = serialize_skill_cooldowns_at(&session, wall_now, unix_now);
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
        let rows = parsed.as_array().expect("JSON array");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["id"].as_i64(), Some(1177));
        assert_eq!(
            rows[0]["until"].as_u64(),
            Some(unix_now + 3_000),
            "until is Unix epoch ms, not server uptime"
        );
        assert_eq!(rows[0]["level"].as_i64(), Some(1), "unknown skill level falls back to 1");
        assert_eq!(rows[0]["duration"].as_u64(), Some(3_000), "remaining pays when no stored duration");
        assert_eq!(rows[1]["id"].as_i64(), Some(1216));
        assert_eq!(rows[1]["until"].as_u64(), Some(unix_now + 6_500));
        assert_eq!(rows[1]["level"].as_i64(), Some(3), "cooldown row level metadata is preserved");
        assert_eq!(rows[1]["duration"].as_u64(), Some(10_000), "stored duration preserved");

        // Fresh WallClock restart: uptime restarts at 500 ms while Unix advanced 1 s.
        // The restored deadline must be relative to the fresh uptime, not the old one.
        let mut fresh = ConnSession::new([0u8; 8]);
        fresh.known_skills.insert(1216, (2, false));
        restore_skill_cooldowns_at(&mut fresh, &json, 500, unix_now + 1_000);
        assert_eq!(fresh.skill_reuse_until.get(&1216), Some(&(500 + 5_500)));
        assert_eq!(fresh.skill_reuse_until.get(&1177), Some(&(500 + 2_000)));
        assert_eq!(fresh.skill_reuse_level.get(&1216), Some(&3));
        assert_eq!(fresh.skill_reuse_level.get(&1177), Some(&1));
        assert_eq!(
            build_skill_cool_time_entries(&fresh, 500),
            vec![1177, 1, 3, 2, 1216, 3, 10, 5]
        );

        // JS DB rows use epoch ms: future rows restore, expired/boundary/missing
        // rows drop, stored duration wins, and level 0 defaults to 1.
        let legacy = format!(
            r#"[{{"id":1177,"until":{},"level":3,"duration":5000}},{{"id":1216,"until":{},"level":1,"duration":1}},{{"id":-1,"until":{}}},{{"id":3000,"until":{},"level":0}},{{"id":4000,"duration":1000}},{{"id":4500,"until":{}}}]"#,
            unix_now + 4_000,
            unix_now - 1,
            unix_now + 9_000,
            unix_now + 2_000,
            unix_now
        );
        restore_skill_cooldowns_at(&mut fresh, &legacy, 100_000, unix_now);
        assert_eq!(fresh.skill_reuse_until.len(), 2);
        assert_eq!(fresh.skill_reuse_until.get(&1177), Some(&(100_000 + 4_000)));
        assert_eq!(fresh.skill_reuse_until.get(&3000), Some(&(100_000 + 2_000)));
        assert_eq!(fresh.skill_reuse_duration_ms.get(&1177), Some(&5_000));
        assert_eq!(fresh.skill_reuse_duration_ms.get(&3000), Some(&2_000));
        assert_eq!(fresh.skill_reuse_level.get(&1177), Some(&3));
        assert_eq!(fresh.skill_reuse_level.get(&3000), Some(&1));

        // Expired JS epoch rows are rejected on restore and serialize to [] so the
        // logout flush clears the DB column instead of re-saving stale entries.
        let expired_epoch = format!(
            r#"[{{"id":1216,"until":{},"level":1,"duration":9999}}]"#,
            unix_now - 1
        );
        restore_skill_cooldowns_at(&mut fresh, &expired_epoch, 100_000, unix_now);
        assert!(fresh.skill_reuse_until.is_empty());
        assert!(fresh.skill_reuse_duration_ms.is_empty());
        assert!(fresh.skill_reuse_level.is_empty());
        assert_eq!(
            serialize_skill_cooldowns_at(&fresh, 100_000, unix_now),
            "[]",
            "expired-only state serializes empty so the logout flush clears the DB row"
        );

        // Invalid JSON clears the maps instead of panicking (JS restore try/catch).
        restore_skill_cooldowns_at(&mut fresh, "not-json", 100_000, unix_now);
        assert!(fresh.skill_reuse_until.is_empty());
        assert!(fresh.skill_reuse_duration_ms.is_empty());
        assert!(fresh.skill_reuse_level.is_empty());
    }

    #[test]
    fn on_acquire_skill_rejects_dead_or_busy_states_without_mutating_sp_or_book() {
        use std::sync::{Arc, Condvar, Mutex};
        use crate::persistence::{AddItemSpec, NewCharacterSpec, WorldStore};
        use super::super::packets::build_user_info_and_view_with_stats;
        use l2_hot_world_core::{EntitySpec, HotWorldEngine, DEFAULT_SPATIAL_CELL_SIZE};

        let dir = std::env::temp_dir().join(format!("l2_acq_guard_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("test.sqlite");
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(crate::data_loader::LoadedWorldData::load_from_dir(&data_dir).unwrap());
        let (mut store, _) = WorldStore::open(&db_path).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_acqg", "pw").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_acqg".to_string(),
                name: "HeadlessAcqG".to_string(),
                race: 0,
                sex: 0,
                class_id: 15, // Cleric: verifies parent-class Heal 1011 lv 1 inheritance too
                hair: 0,
                hair_color: 0,
                face: 0,
                level: 20,
                hp: 300.0,
                max_hp: 300.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        store.record_experience(ch.id, 20, 426_284, 500, true).unwrap();
        store
            .add_item(
                ch.id,
                AddItemSpec {
                    self_id: 1152,
                    name: "Spellbook: Heal".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        let (_, view) = build_user_info_and_view_with_stats(
            &store.character_by_id(ch.id).unwrap(),
            &world_data,
            0,
            true,
        );
        let store = Arc::new(Mutex::new(store));

        let make_state = |wd: &Arc<crate::data_loader::LoadedWorldData>| {
            let wall_clock = WallClock::new();
            let start_ms = wall_clock.now_ms();
            WorldState {
                sim: WorldSim::default(),
                sessions: HashMap::new(),
                char_to_conn: HashMap::new(),
                hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
                aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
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
            }
            .tap_with_unused(wd)
        };
        trait TapUnused: Sized {
            fn tap_with_unused(self, _wd: &Arc<crate::data_loader::LoadedWorldData>) -> Self { self }
        }
        impl TapUnused for WorldState {}

        let mut state = make_state(&world_data);
        let conn_id = 77;
        let trainer_id = 900_070u32;
        let trainer_tmpl = Arc::clone(world_data.npc_templates.get(&7070).expect("npc 7070"));
        state.npc_world.npcs.insert(
            trainer_id,
            super::super::npc_world::NpcInstance {
                id: trainer_id,
                template: Arc::clone(&trainer_tmpl),
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: trainer_id,
            flags: FLAG_ALIVE,
            hp: 1000.0,
            max_hp: 1000.0,
            mp: 500.0,
            max_mp: 500.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            move_speed: 0.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });

        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(view);
        session.active_npc_talk = Some(super::super::npc_dialog::ActiveNpcTalk {
            self_id: trainer_tmpl.self_id,
            object_id: trainer_id,
            name: trainer_tmpl.name.clone(),
            title: trainer_tmpl.title.clone(),
        });
        session.active_skill_trainer = Some(trainer_id);
        state.sessions.insert(conn_id, session);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: ch.id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 300.0,
            max_hp: 300.0,
            mp: 200.0,
            max_mp: 200.0,
            cp: 100.0,
            max_cp: 100.0,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data: Arc::clone(&world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(make_state(&world_data)),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };

        let assert_blocked = |rt: &GameRuntime, st: &mut WorldState, label: &str| {
            let mut out = Vec::new();
            rt.on_request_acquire_skill(st, conn_id, 1011, 1, 0, &mut out);
            let guard = rt.store.lock().unwrap();
            let rec = guard.character_by_id(ch.id).unwrap();
            assert_eq!(rec.sp, 500, "{label}: SP mutated");
            assert_eq!(
                rec.items.iter().filter(|i| i.self_id == 1152).map(|i| i.amount).sum::<i64>(),
                1,
                "{label}: book mutated"
            );
            assert!(guard.skills_for_character(ch.id).is_empty(), "{label}: skill granted");
        };

        // 1. Dead
        assert!(state.hot_world.set_flags(ch.id as u32, FLAG_REAL_PLAYER));
        assert_blocked(&runtime, &mut state, "dead");
        assert!(state.hot_world.set_flags(ch.id as u32, FLAG_ALIVE | FLAG_REAL_PLAYER));

        // 2. private_store_type != 0
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().private_store_type = 1;
        assert_blocked(&runtime, &mut state, "private_store_type");
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().private_store_type = 0;

        // 3. private_store.is_some()
        state.sessions.get_mut(&conn_id).unwrap().private_store =
            Some(super::private_store::PlayerPrivateStore::default());
        assert_blocked(&runtime, &mut state, "private_store");
        state.sessions.get_mut(&conn_id).unwrap().private_store = None;

        // 4. active_trade.is_some()
        state.sessions.get_mut(&conn_id).unwrap().active_trade = Some(super::trade::ActiveTrade {
            partner_char_id: 99,
            items: Vec::new(),
            confirmed: false,
        });
        assert_blocked(&runtime, &mut state, "active_trade");
        state.sessions.get_mut(&conn_id).unwrap().active_trade = None;

        // 5. active_merchant_trade.is_some()
        state.sessions.get_mut(&conn_id).unwrap().active_merchant_trade =
            Some(super::private_store::ActiveMerchantTrade {
                merchant_char_id: 99,
                revision: 1,
                package_sale: false,
            });
        assert_blocked(&runtime, &mut state, "active_merchant_trade");
        state.sessions.get_mut(&conn_id).unwrap().active_merchant_trade = None;

        // 6. active_enchant_item.is_some()
        state.sessions.get_mut(&conn_id).unwrap().active_enchant_item =
            Some(super::enchant::ActiveEnchantItem {
                item_id: 1,
                self_id: 956,
            });
        assert_blocked(&runtime, &mut state, "active_enchant_item");
        state.sessions.get_mut(&conn_id).unwrap().active_enchant_item = None;

        // Positive control: alive & idle Cleric (15) learns Heal (1011) lv 1 from ancestor Mystic (10).
        let mut out = Vec::new();
        runtime.on_request_acquire_skill(&mut state, conn_id, 1011, 1, 0, &mut out);
        let guard = store.lock().unwrap();
        let rec = guard.character_by_id(ch.id).unwrap();
        assert_eq!(rec.sp, 340);
        assert_eq!(rec.items.iter().filter(|i| i.self_id == 1152).map(|i| i.amount).sum::<i64>(), 0);
        assert_eq!(guard.skills_for_character(ch.id), vec![(1011, 1, false)]);
        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn learnable_skills_walk_lineage_and_gate_spellbooks_on_first_rank() {
        let mut world_data = LoadedWorldData::minimal_builtin();
        world_data.skill_trees.insert(
            0,
            vec![crate::data_loader::SkillTreeEntry {
                self_id: 3,
                name: "Power Strike".to_string(),
                levels: vec![crate::data_loader::SkillTreeLevel {
                    level: 1,
                    p_level: 5,
                    sp: 50,
                }],
            }],
        );
        world_data.skill_trees.insert(
            4,
            vec![crate::data_loader::SkillTreeEntry {
                self_id: 70,
                name: "Drain Health".to_string(),
                levels: vec![
                    crate::data_loader::SkillTreeLevel {
                        level: 1,
                        p_level: 20,
                        sp: 2300,
                    },
                    crate::data_loader::SkillTreeLevel {
                        level: 2,
                        p_level: 24,
                        sp: 4000,
                    },
                ],
            }],
        );
        world_data.skill_books.insert(70, 1097);
        let mk_def = |self_id: u32, name: &str, levels: Vec<i32>| crate::data_loader::SkillDef {
            self_id,
            name: name.to_string(),
            passive: false,
            spell: false,
            distance: 0,
            hit_time: 0,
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
            levels,
            level_defs: Vec::new(),
        };
        world_data.skill_defs.insert(3, mk_def(3, "Power Strike", vec![1]));
        world_data.skill_defs.insert(70, mk_def(70, "Drain Health", vec![1, 2]));

        let mut known = HashMap::new();
        let list = learnable_skills_for_actor(&world_data, 4, 24, &known);
        assert_eq!(list.len(), 2);
        let ps = list.iter().find(|s| s.self_id == 3).expect("lineage Power Strike");
        assert_eq!((ps.next_level, ps.sp_cost, ps.book_item_id), (1, 50, None));
        let dh = list.iter().find(|s| s.self_id == 70).expect("Drain Health lv1");
        assert_eq!(
            (dh.next_level, dh.max_level, dh.sp_cost, dh.book_item_id),
            (1, 2, 2300, Some(1097))
        );

        known.insert(70, (1, false));
        let list2 = learnable_skills_for_actor(&world_data, 4, 24, &known);
        let dh2 = list2.iter().find(|s| s.self_id == 70).expect("Drain Health lv2");
        assert_eq!(
            (dh2.next_level, dh2.sp_cost, dh2.book_item_id, dh2.book_item_count),
            (2, 4000, None, 0),
            "rank 2 must not require a spellbook"
        );

        // Expand Dwarven Craft (1368) requires Proof of Catching a Fish (7609) on every level
        // and must NEVER be granted for free by `award_skills_for_class_and_level`.
        world_data.skill_trees.insert(
            53,
            vec![crate::data_loader::SkillTreeEntry {
                self_id: 1368,
                name: "Expand Dwarven Craft".to_string(),
                levels: vec![
                    crate::data_loader::SkillTreeLevel { level: 1, p_level: 5, sp: 0 },
                    crate::data_loader::SkillTreeLevel { level: 2, p_level: 20, sp: 0 },
                ],
            }],
        );
        world_data.skill_defs.insert(1368, mk_def(1368, "Expand Dwarven Craft", vec![1, 2]));
        let mut dwarf_known = HashMap::new();
        let d_list1 = learnable_skills_for_actor(&world_data, 53, 25, &dwarf_known);
        let d1 = d_list1.iter().find(|s| s.self_id == 1368).expect("1368 lv1");
        assert_eq!((d1.next_level, d1.book_item_id, d1.book_item_count), (1, Some(7609), 2_000));
        dwarf_known.insert(1368, (1, true));
        let d_list2 = learnable_skills_for_actor(&world_data, 53, 25, &dwarf_known);
        let d2 = d_list2.iter().find(|s| s.self_id == 1368).expect("1368 lv2");
        assert_eq!((d2.next_level, d2.book_item_id, d2.book_item_count), (2, Some(7609), 4_000));

        let tmp_db = std::env::temp_dir().join(format!("l2solo_autolearn_1368_{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&tmp_db);
        let (mut st, _) = WorldStore::open(&tmp_db).expect("open temp store");
        st.ensure_account("headless_1368a", "pass").expect("acct");
        let ch = st
            .create_character(crate::persistence::NewCharacterSpec {
                username: "headless_1368a".to_string(),
                name: "HeadlessAl1368".to_string(),
                race: 4,
                sex: 0,
                class_id: 53,
                hair: 0,
                hair_color: 0,
                face: 0,
                level: 25,
                hp: 100.0,
                max_hp: 100.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 0.0,
                max_cp: 0.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .expect("dwarf");
        let awarded = super::super::progression::award_skills_for_class_and_level(
            &mut st,
            &world_data,
            ch.id,
            53,
            25,
        );
        assert!(
            awarded.iter().all(|&(id, _, _)| id != 1368),
            "auto_learn_skills must never grant 1368 for free"
        );
        let _ = std::fs::remove_file(&tmp_db);
    }
}
