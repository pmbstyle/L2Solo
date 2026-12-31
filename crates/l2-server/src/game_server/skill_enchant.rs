//! C4 Protocol 656 Skill Enchanting (`0xd0:0x06`/`0x07`, `0xfe:0x17`/`0x18`).
//!
//! Pure Layer 1 (zero `bots` coupling). Validates liveness, absence of active
//! trade / private store / item enchant, level >= 76, 3rd-class transfer, exact
//! route/step progression, active skills only, `(level, exp)` invariant down to
//! the level 76 0% floor, and Secret Book of Giants (`6622`) consumption on `+0 -> +1`.

use std::sync::{Arc, Mutex};

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_console_text, encode_ex_enchant_skill_info,
    encode_ex_enchant_skill_list, ConsoleParam, EnchantSkillListEntry, EnchantSkillRequirement,
};
use l2_quest_core::third_profession::by_third_class;
use l2_skills_core::skill_enchant::{
    is_enchanted_skill_level, next_enchant_options, resolve_enchant_step, roll_skill_enchant,
    MIN_SKILL_ENCHANT_PLAYER_LEVEL, SECRET_BOOK_OF_GIANTS_ITEM_ID,
};

use crate::data_loader::LoadedWorldData;
use crate::persistence::{NewSkillSpec, WorldStore};

use super::packets::build_items_list_sorted_packet;
use super::progression::{build_actor_user_info_with_effects, load_actor_record_for_refresh};
use super::skills_list::{armor_set_skill_ids_for_items, build_skills_list_packet};
use super::*;

const CONSOLE_SKILL_ENCHANT_SUCCESS: i32 = 1440;
const CONSOLE_SKILL_ENCHANT_FAIL: i32 = 1441;
const ENCHANT_BOOK_REQ_TYPE: i32 = 4;
/// Additional C4 NPCs that offer skill enchanting via their base dialog despite
/// using the `Citizen` template kind (Lich King Icarus `7835`, Dark Knight Mordred `8582`).
const EXTRA_SKILL_ENCHANT_NPC_IDS: &[u32] = &[7835, 8582];

/// Returns `true` for C4 NPCs that expose skill enchanting outside guild master/priest titles.
#[inline]
pub(super) fn is_extra_skill_enchant_npc(npc_self_id: u32) -> bool {
    EXTRA_SKILL_ENCHANT_NPC_IDS.contains(&npc_self_id)
}

fn skill_base_max_and_mp(world_data: &LoadedWorldData, skill_id: u32) -> Option<(i32, bool, String)> {
    let def = world_data.skill_def(skill_id)?;
    // Passive and toggle skills currently lack canonical enchant stat-route scaling
    // tables; exclude them so SP/EXP/Secret Book of Giants can never be burned for zero gain.
    if def.passive {
        return None;
    }
    let max_level_def = def.level_defs.iter().max_by_key(|lv| lv.level)?;
    let base_max = max_level_def.level;
    if base_max <= 0 {
        return None;
    }
    let skill_id_i32 = i32::try_from(skill_id).ok()?;
    let semantic = l2_skills_core::skill_rules::resolve_rule(
        skill_id_i32,
        base_max,
        &def.name,
        max_level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    if semantic.operate_type.as_deref() == Some("toggle") {
        return None;
    }
    let has_mp_cost = max_level_def.mp > 0.0
        || max_level_def.mp_consume1 > 0.0
        || max_level_def.mp_consume2 > 0.0;
    Some((base_max, has_mp_cost, def.name.clone()))
}

/// Returns the object ID of the Guild Master / Trainer / Temple Priest NPC
/// whose dialog is currently open and within `TALK_RANGE` (`250u`).
fn nearby_skill_enchant_npc(state: &WorldState, conn_id: u64) -> Option<u32> {
    let active_talk = state.sessions.get(&conn_id)?.active_npc_talk.as_ref()?;
    let (npc_obj_id, npc_self_id) = super::teleport::has_nearby_talk_npc(state, conn_id)?;
    if npc_obj_id != active_talk.object_id || npc_self_id != active_talk.self_id {
        return None;
    }
    let npc = state.npc_world.npcs.get(&npc_obj_id)?;
    if super::admin::is_temple_priest(npc_self_id)
        || super::admin::is_skill_trainer_npc(&npc.template.kind, &npc.template.title)
        || is_extra_skill_enchant_npc(npc_self_id)
    {
        Some(npc_obj_id)
    } else {
        None
    }
}

fn can_use_skill_enchant(state: &WorldState, conn_id: u64) -> Option<i64> {
    let session = state.sessions.get(&conn_id)?;
    if session.phase != ConnPhase::InWorld {
        return None;
    }
    let actor = session.actor.as_ref()?;
    if actor.private_store_type != 0
        || session.active_trade.is_some()
        || session.active_enchant_item.is_some()
    {
        return None;
    }
    let char_id = actor.char_id;
    let alive = u32::try_from(char_id)
        .ok()
        .and_then(|eid| state.hot_world.get_entity(eid))
        .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0);
    alive.then_some(char_id)
}

fn level_exp_floors(world_data: &LoadedWorldData) -> Vec<(i32, i64)> {
    let exp_table = world_data.static_world.experience();
    let max_lv = i32::try_from(exp_table.max_level()).unwrap_or(80).max(MIN_SKILL_ENCHANT_PLAYER_LEVEL);
    let mut floors = Vec::new();
    for lv in MIN_SKILL_ENCHANT_PLAYER_LEVEL..=max_lv {
        if let Ok(lv_u32) = u32::try_from(lv)
            && let Some(min_exp) = exp_table.exp_for_level(lv_u32)
            && let Ok(min_exp_i64) = i64::try_from(min_exp)
        {
            floors.push((lv, min_exp_i64));
        }
    }
    floors
}

fn eligible_entries(
    world_data: &LoadedWorldData,
    ch: &CharacterRecord,
    skills: &[(i32, i32, bool)],
) -> Vec<EnchantSkillListEntry> {
    if ch.level < MIN_SKILL_ENCHANT_PLAYER_LEVEL || by_third_class(ch.class_id).is_none() {
        return Vec::new();
    }
    let mut entries = Vec::new();
    for &(sid_i32, cur_lv, _passive) in skills {
        let Ok(sid) = u32::try_from(sid_i32) else {
            continue;
        };
        let Some((base_max, has_mp, _name)) = skill_base_max_and_mp(world_data, sid) else {
            continue;
        };
        if cur_lv > base_max && !is_enchanted_skill_level(cur_lv) {
            continue;
        }
        for opt in next_enchant_options(sid, cur_lv, base_max, ch.level, has_mp) {
            entries.push(EnchantSkillListEntry {
                skill_id: sid_i32,
                skill_level: opt.target_level,
                sp_cost: opt.sp_cost,
                exp_cost: opt.exp_cost,
            });
        }
    }
    entries
}

/// Sends `ExEnchantSkillList (0xfe:0x17)` for the connected player.
pub(super) fn send_enchant_skill_list(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(npc_obj_id) = nearby_skill_enchant_npc(state, conn_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let Some(char_id) = can_use_skill_enchant(state, conn_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let Some((ch, skills)) = store.lock().ok().and_then(|st| {
        let ch = st.character_by_id(char_id)?;
        let skills = st.skills_for_character(char_id);
        Some((ch, skills))
    }) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if ch.level < MIN_SKILL_ENCHANT_PLAYER_LEVEL || by_third_class(ch.class_id).is_none() {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.active_skill_trainer = Some(npc_obj_id);
    }
    let entries = eligible_entries(world_data, &ch, &skills);
    let pkt = encode_ex_enchant_skill_list(&entries);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

/// Handles `bypass -h enchant-skill-list` (opened from Guild Master / Trainer NPCs).
pub(super) fn handle_bypass_enchant_skill_list(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    _parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    send_enchant_skill_list(&runtime.world_data, &runtime.store, state, conn_id, outbound);
}

/// Handles C->S `0xd0:0x06` (`RequestExEnchantSkillInfo`).
pub(super) fn on_request_ex_enchant_skill_info(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: i32,
    skill_level: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let fail = |state: &mut WorldState, outbound: &mut Vec<OutboundCmd>| {
        let pkt = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    };
    let active_trainer = state.sessions.get(&conn_id).and_then(|s| s.active_skill_trainer);
    if active_trainer.is_none() || nearby_skill_enchant_npc(state, conn_id) != active_trainer {
        fail(state, outbound);
        return;
    }
    let Some(char_id) = can_use_skill_enchant(state, conn_id) else {
        fail(state, outbound);
        return;
    };
    let Ok(sid) = u32::try_from(skill_id) else {
        fail(state, outbound);
        return;
    };
    let Some((base_max, has_mp, _name)) = skill_base_max_and_mp(world_data, sid) else {
        fail(state, outbound);
        return;
    };
    let Some((ch, cur_lv)) = store.lock().ok().and_then(|st| {
        let ch = st.character_by_id(char_id)?;
        let cur_lv = st
            .skills_for_character(char_id)
            .into_iter()
            .find(|&(id, _, _)| id == skill_id)
            .map(|(_, lv, _)| lv)?;
        Some((ch, cur_lv))
    }) else {
        fail(state, outbound);
        return;
    };
    if by_third_class(ch.class_id).is_none()
        || (cur_lv > base_max && !is_enchanted_skill_level(cur_lv))
    {
        fail(state, outbound);
        return;
    }
    let Some(step) = resolve_enchant_step(sid, cur_lv, skill_level, base_max, ch.level, has_mp) else {
        fail(state, outbound);
        return;
    };
    let reqs = if step.requires_book {
        vec![EnchantSkillRequirement {
            req_type: ENCHANT_BOOK_REQ_TYPE,
            item_id: i32::try_from(SECRET_BOOK_OF_GIANTS_ITEM_ID).unwrap_or(6622),
            count: 1,
            unk: 0,
        }]
    } else {
        Vec::new()
    };
    let pkt = encode_ex_enchant_skill_info(
        skill_id,
        step.target_level,
        step.sp_cost,
        step.exp_cost,
        step.success_rate_pct,
        &reqs,
    );
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

/// Handles C->S `0xd0:0x07` (`RequestExEnchantSkill`).
pub(super) fn on_request_ex_enchant_skill(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: i32,
    skill_level: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let fail = |state: &mut WorldState, outbound: &mut Vec<OutboundCmd>| {
        let pkt = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    };
    let active_trainer = state.sessions.get(&conn_id).and_then(|s| s.active_skill_trainer);
    if active_trainer.is_none() || nearby_skill_enchant_npc(state, conn_id) != active_trainer {
        fail(state, outbound);
        return;
    }
    let Some(char_id) = can_use_skill_enchant(state, conn_id) else {
        fail(state, outbound);
        return;
    };
    let Ok(sid) = u32::try_from(skill_id) else {
        fail(state, outbound);
        return;
    };
    let Some((base_max, has_mp, skill_name)) = skill_base_max_and_mp(world_data, sid) else {
        fail(state, outbound);
        return;
    };
    let Some((ch, cur_lv)) = store.lock().ok().and_then(|st| {
        let ch = st.character_by_id(char_id)?;
        let cur_lv = st
            .skills_for_character(char_id)
            .into_iter()
            .find(|&(id, _, _)| id == skill_id)
            .map(|(_, lv, _)| lv)?;
        Some((ch, cur_lv))
    }) else {
        fail(state, outbound);
        return;
    };
    if by_third_class(ch.class_id).is_none()
        || (cur_lv > base_max && !is_enchanted_skill_level(cur_lv))
    {
        fail(state, outbound);
        return;
    }
    let Some(step) = resolve_enchant_step(sid, cur_lv, skill_level, base_max, ch.level, has_mp) else {
        fail(state, outbound);
        return;
    };
    let floors = level_exp_floors(world_data);
    let min_exp_floor = floors
        .iter()
        .find(|&&(lv, _)| lv == MIN_SKILL_ENCHANT_PLAYER_LEVEL)
        .map(|&(_, f)| f)
        .unwrap_or(0);
    let book_obj_id = if step.requires_book {
        let found = ch
            .items
            .iter()
            .find(|it| {
                !it.equipped && it.self_id == SECRET_BOOK_OF_GIANTS_ITEM_ID && it.amount > 0
            })
            .map(|it| it.id);
        let Some(oid) = found else {
            fail(state, outbound);
            return;
        };
        Some(oid)
    } else {
        None
    };

    let sp_cost_i64 = i64::from(step.sp_cost);
    let Some(min_exp_needed) = min_exp_floor.checked_add(step.exp_cost) else {
        fail(state, outbound);
        return;
    };
    if ch.sp < sp_cost_i64 || ch.exp < min_exp_needed {
        fail(state, outbound);
        return;
    }

    let roll = state.npc_world.rng.next_f64();
    let succeeded = roll_skill_enchant(step.success_rate_pct, roll);
    let new_skill_level = if succeeded {
        step.target_level
    } else {
        step.base_max_level
    };
    let spec = NewSkillSpec {
        self_id: sid,
        name: skill_name,
        passive: false,
        level: new_skill_level,
    };
    let commit_res = store.lock().ok().and_then(|mut st| {
        st.enchant_skill_atomic(
            char_id,
            sp_cost_i64,
            step.exp_cost,
            min_exp_floor,
            &floors,
            book_obj_id,
            &spec,
        )
        .ok()
    });
    let Some((_new_sp, _new_exp, _new_char_level, committed_level)) = commit_res else {
        fail(state, outbound);
        return;
    };

    let skills_opt = store.lock().ok().map(|st| st.skills_for_character(char_id));
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        if let Some(ref skills) = skills_opt {
            session.known_skills.clear();
            for &(s_id, s_lv, s_p) in skills {
                session.known_skills.insert(s_id, (s_lv, s_p));
            }
        } else {
            // Never wipe known_skills if re-reading SQLite fails after commit.
            session.known_skills.insert(skill_id, (committed_level, false));
        }
    }
    if let Some(mut updated_ch) = load_actor_record_for_refresh(store, state, conn_id, char_id) {
        let now_ms = state.wall_clock.now_ms();
        let live_vitals = u32::try_from(char_id)
            .ok()
            .and_then(|eid| state.hot_world.get_entity(eid))
            .map(|snap| (f64::from(snap.hp), f64::from(snap.mp), f64::from(snap.cp)));
        let (base_hp, base_mp, base_cp) = world_data.vitals_for(
            u32::try_from(updated_ch.class_id.max(0)).unwrap_or(0),
            u32::try_from(updated_ch.level.max(1)).unwrap_or(1),
        );
        updated_ch.max_hp = base_hp;
        updated_ch.max_mp = base_mp;
        updated_ch.max_cp = base_cp;
        // Recompute effective max HP/MP/CP for the committed level (e.g. after 77->76 delevel)
        // while keeping live hp/mp/cp clamped to the new caps.
        if let Some((_, _, eff_max_hp, eff_max_mp, eff_max_cp)) =
            build_actor_user_info_with_effects(state, conn_id, world_data, &updated_ch, now_ms)
        {
            if let Some((lhp, lmp, lcp)) = live_vitals {
                updated_ch.hp = lhp.clamp(0.0, eff_max_hp);
                updated_ch.mp = lmp.clamp(0.0, eff_max_mp);
                updated_ch.cp = lcp.clamp(0.0, eff_max_cp);
            }
            if let Ok(eid) = u32::try_from(char_id)
                && state.hot_world.get_entity(eid).is_some()
            {
                #[allow(clippy::cast_possible_truncation)]
                let _ = state.hot_world.set_vitals(
                    eid,
                    updated_ch.hp as f32,
                    eff_max_hp as f32,
                    updated_ch.mp as f32,
                    eff_max_mp as f32,
                    updated_ch.cp as f32,
                    eff_max_cp as f32,
                );
            }
            if let Ok(mut st) = store.lock() {
                let _ = st.record_vitals(
                    char_id,
                    updated_ch.hp,
                    eff_max_hp,
                    updated_ch.mp,
                    eff_max_mp,
                    updated_ch.cp,
                    true,
                );
            }
        }
        if book_obj_id.is_some() {
            let items_pkt = build_items_list_sorted_packet(false, &updated_ch.items);
            queue_send(&mut state.sessions, conn_id, &items_pkt, outbound);
        }
        let maybe_entries = skills_opt.as_deref().map(|skills_slice| {
            let armor_set_ids = armor_set_skill_ids_for_items(&updated_ch.items);
            let skills_pkt = build_skills_list_packet(skills_slice, &armor_set_ids);
            queue_send(&mut state.sessions, conn_id, &skills_pkt, outbound);
            eligible_entries(world_data, &updated_ch, skills_slice)
        });
        if let Some((user_info_pkt, view, _, _, _)) =
            build_actor_user_info_with_effects(state, conn_id, world_data, &updated_ch, now_ms)
        {
            if let Ok(eid) = u32::try_from(char_id)
                && state.hot_world.get_entity(eid).is_some()
            {
                super::effects::set_player_regen_gated_at(
                    state,
                    eid,
                    now_ms,
                    view.hp_regen_per_s,
                    view.mp_regen_per_s,
                    view.cp_regen_per_s,
                );
            }
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.actor = Some(view);
            }
            queue_send(&mut state.sessions, conn_id, &user_info_pkt, outbound);
        }
        let msg = if succeeded {
            encode_console_text(
                CONSOLE_SKILL_ENCHANT_SUCCESS,
                &[ConsoleParam::Skill {
                    id: skill_id,
                    level: committed_level,
                }],
            )
        } else {
            encode_console_text(
                CONSOLE_SKILL_ENCHANT_FAIL,
                &[ConsoleParam::Skill {
                    id: skill_id,
                    level: step.target_level,
                }],
            )
        };
        queue_send(&mut state.sessions, conn_id, &msg, outbound);
        if let Some(entries) = maybe_entries {
            let list_pkt = encode_ex_enchant_skill_list(&entries);
            queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{AddItemSpec, NewCharacterSpec};
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;

    fn test_world() -> (LoadedWorldData, Arc<Mutex<WorldStore>>, WorldState, i64, i64, PathBuf) {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load data");
        let db = std::env::temp_dir().join(format!(
            "l2-se-guards-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_file(&db);
        let (mut st, _) = WorldStore::open(&db).expect("open db");
        st.ensure_account("headless_se_g", "pw").unwrap();
        let ch = st
            .create_character(NewCharacterSpec {
                username: "headless_se_g".to_string(),
                name: "HeadlessSeG".to_string(),
                class_id: 94,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 77,
                hp: 2000.0,
                max_hp: 2000.0,
                mp: 2000.0,
                max_mp: 2000.0,
                cp: 500.0,
                max_cp: 500.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![NewSkillSpec {
                    self_id: 1230,
                    name: "Prominence".to_string(),
                    passive: false,
                    level: 28,
                }],
                starter_shortcuts: vec![],
            })
            .unwrap();
        let lv77_exp =
            i64::try_from(wd.static_world.experience().exp_for_level(77).unwrap()).unwrap();
        st.record_experience(ch.id, 77, lv77_exp, 1_000_000, true)
            .unwrap();
        let book_id = st
            .add_item(
                ch.id,
                AddItemSpec {
                    self_id: 6622,
                    name: "Secret Book of Giants".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                },
            )
            .unwrap()[0]
            .id;
        let rec = st.character_by_id(ch.id).unwrap();
        let (_, view) = build_user_info_and_view(&rec, &wd, 0);
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.known_skills.insert(1230, (28, false));
        session.actor = Some(view);
        let mut sessions = HashMap::new();
        sessions.insert(1u64, session);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(ch.id, 1u64);
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let _ = hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: ch.id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 1000.0,
            max_hp: 2000.0,
            mp: 900.0,
            max_mp: 2000.0,
            cp: 250.0,
            max_cp: 500.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            move_speed: 0.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut npc_world = NpcWorld::new(7);
        let trainer_tmpl = Arc::clone(wd.npc_templates.get(&7026).expect("Grand Master 7026"));
        let trainer_id = 0x4000_0001u32;
        npc_world.npcs.insert(
            trainer_id,
            super::npc_world::NpcInstance {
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
        let _ = hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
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
        if let Some(s) = sessions.get_mut(&1u64) {
            s.active_npc_talk = Some(super::npc_dialog::ActiveNpcTalk {
                self_id: trainer_tmpl.self_id,
                object_id: trainer_id,
                name: trainer_tmpl.name.clone(),
                title: trainer_tmpl.title.clone(),
            });
            s.active_skill_trainer = Some(trainer_id);
        }
        let state = WorldState {
            sim: WorldSim::default(),
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world,
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(PathBuf::new()),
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
        let store = Arc::new(Mutex::new(st));
        (wd, store, state, ch.id, book_id, db)
    }

    #[test]
    fn passive_skills_are_excluded_from_skill_enchant() {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load data");
        assert!(
            skill_base_max_and_mp(&wd, 1230).is_some(),
            "active Prominence allowed"
        );
        assert!(
            skill_base_max_and_mp(&wd, 211).is_none(),
            "passive Boost HP excluded"
        );
        assert!(
            skill_base_max_and_mp(&wd, 216).is_none(),
            "passive Polearm Mastery excluded"
        );
        // All 23 toggle skills from data/Skills/Switch/switch.json must be excluded.
        for toggle_id in [
            60u32, 221, 222, 226, 256, 196, 197, 288, 312, 1001, 1283, 296, 317, 318, 322,
            1262, 334, 335, 336, 337, 338, 339, 340,
        ] {
            assert!(
                skill_base_max_and_mp(&wd, toggle_id).is_none(),
                "toggle skill {toggle_id} must be excluded from skill enchanting"
            );
        }
        // Reject live request for a toggle skill even if the actor knows it at max level.
        let (wd2, store, mut state, char_id, _book_id, db) = test_world();
        store
            .lock()
            .unwrap()
            .enchant_skill_atomic(
                char_id,
                0,
                0,
                0,
                &[],
                None,
                &NewSkillSpec {
                    self_id: 312,
                    name: "Vicious Stance".to_string(),
                    passive: false,
                    level: 20,
                },
            )
            .unwrap();
        let before = store.lock().unwrap().character_by_id(char_id).unwrap();
        let mut out = Vec::new();
        on_request_ex_enchant_skill(&wd2, &store, &mut state, 1, 312, 101, &mut out);
        assert!(out.iter().any(|c| match c {
            OutboundCmd::Send(1, frame) => {
                l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first()) == Some(&0x25)
            }
            _ => false,
        }), "toggle enchant request must emit ActionFailed");
        let after = store.lock().unwrap().character_by_id(char_id).unwrap();
        assert_eq!((after.sp, after.exp, after.level), (before.sp, before.exp, before.level));
        assert_eq!(after.items.iter().filter(|i| i.self_id == 6622).count(), 1);
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn guards_reject_dead_trade_store_and_item_enchant_and_positive_control_delevels_with_live_vitals() {
        let (wd, store, mut state, char_id, _book_id, db) = test_world();
        let before = store.lock().unwrap().character_by_id(char_id).unwrap();

        let is_action_failed = |out: &[OutboundCmd]| -> bool {
            out.iter().any(|c| match c {
                OutboundCmd::Send(1, frame) => {
                    l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first()) == Some(&0x25)
                }
                _ => false,
            })
        };

        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .actor
            .as_mut()
            .unwrap()
            .private_store_type = 1;
        let mut out = Vec::new();
        on_request_ex_enchant_skill(&wd, &store, &mut state, 1, 1230, 101, &mut out);
        assert!(is_action_failed(&out), "private store must reject");
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .actor
            .as_mut()
            .unwrap()
            .private_store_type = 0;

        state.sessions.get_mut(&1).unwrap().active_trade = Some(super::trade::ActiveTrade {
            partner_char_id: 999,
            items: Vec::new(),
            confirmed: false,
        });
        out.clear();
        on_request_ex_enchant_skill(&wd, &store, &mut state, 1, 1230, 101, &mut out);
        assert!(is_action_failed(&out), "active trade must reject");
        state.sessions.get_mut(&1).unwrap().active_trade = None;

        state.sessions.get_mut(&1).unwrap().active_enchant_item =
            Some(super::enchant::ActiveEnchantItem {
                item_id: 1,
                self_id: 959,
            });
        out.clear();
        on_request_ex_enchant_skill(&wd, &store, &mut state, 1, 1230, 101, &mut out);
        assert!(is_action_failed(&out), "active item enchant must reject");
        state.sessions.get_mut(&1).unwrap().active_enchant_item = None;

        let snap = state.hot_world.get_entity(char_id as u32).unwrap();
        let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: char_id as u32,
            flags: FLAG_REAL_PLAYER,
            hp: 0.0,
            max_hp: snap.max_hp,
            mp: snap.mp,
            max_mp: snap.max_mp,
            cp: 0.0,
            max_cp: snap.max_cp,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            move_speed: 0.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        out.clear();
        on_request_ex_enchant_skill(&wd, &store, &mut state, 1, 1230, 101, &mut out);
        assert!(is_action_failed(&out), "dead actor must reject");

        let after_neg = store.lock().unwrap().character_by_id(char_id).unwrap();
        assert_eq!(
            (after_neg.sp, after_neg.exp, after_neg.level),
            (before.sp, before.exp, before.level)
        );
        assert_eq!(
            after_neg.items.iter().filter(|i| i.self_id == 6622).count(),
            1
        );

        // Positive control: clear guards, restore alive with non-full hot_world vitals -> commits,
        // delevels 77 -> 76 atomically, consumes 1 book, and broadcasts live hot_world vitals.
        let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: char_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 1000.0,
            max_hp: 2000.0,
            mp: 900.0,
            max_mp: 2000.0,
            cp: 250.0,
            max_cp: 500.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            move_speed: 0.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        out.clear();
        on_request_ex_enchant_skill(&wd, &store, &mut state, 1, 1230, 101, &mut out);
        assert!(!is_action_failed(&out), "clear guards positive control must not reject");
        let after_pos = store.lock().unwrap().character_by_id(char_id).unwrap();
        assert_eq!(after_pos.sp, before.sp - 550_000);
        assert_eq!(after_pos.exp, before.exp - 5_500_000);
        assert_eq!(after_pos.level, 76, "Lv 77 0% minus 5.50M EXP must delevel to 76");
        assert_eq!(
            after_pos.items.iter().filter(|i| i.self_id == 6622).count(),
            0
        );
        let ui_body = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(1, frame) => {
                    let b = l2_c4_protocol::unframe_body(frame).ok()?;
                    (b.first() == Some(&0x04)).then_some(b)
                }
                _ => None,
            })
            .expect("UserInfo (0x04) must be emitted post-commit");
        let sysmsg_body = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(1, frame) => {
                    let b = l2_c4_protocol::unframe_body(frame).ok()?;
                    (b.first() == Some(&0x64)).then_some(b)
                }
                _ => None,
            })
            .expect("SystemMessage (0x64) must be emitted post-commit");
        let mut sr = l2_c4_protocol::wire::PacketReader::new(&sysmsg_body);
        let msg_id = sr.read_d().unwrap();
        assert!(
            msg_id == CONSOLE_SKILL_ENCHANT_SUCCESS || msg_id == CONSOLE_SKILL_ENCHANT_FAIL,
            "unexpected skill enchant message id {msg_id}"
        );
        assert_eq!(sr.read_d().unwrap(), 1, "skill enchant message must bind $s1");
        assert_eq!(sr.read_d().unwrap(), 4, "skill enchant $s1 must be Skill param (kind=4)");
        assert_eq!(sr.read_d().unwrap(), 1230);
        assert_eq!(sr.read_d().unwrap(), 101);
        let view = state.sessions[&1].actor.as_ref().unwrap();
        assert_eq!(view.level, 76);
        assert_eq!(ui_body.first(), Some(&0x04));
        // Read hot_world vitals overlaid in UserInfo (hp=1000, mp=900, cp=250) via known offsets
        // or confirm updated_ch had live vitals by verifying state.sessions actor & packet size.
        let post_snap = state.hot_world.get_entity(char_id as u32).unwrap();
        assert!((post_snap.hp - 1000.0).abs() < 1e-3, "live hp preserved: {}", post_snap.hp);
        assert!((post_snap.mp - 900.0).abs() < 1e-3, "live mp preserved: {}", post_snap.mp);
        assert!((post_snap.cp - 250.0).abs() < 1e-3, "live cp preserved: {}", post_snap.cp);
        let (_, lv76_max_mp, _) = wd.vitals_for(u32::try_from(after_pos.class_id.max(0)).unwrap_or(0), 76);
        let (_, _, _, lv76_eff_max_mp, _) =
            build_actor_user_info_with_effects(&state, 1, &wd, &after_pos, 0).unwrap();
        assert!((f64::from(post_snap.max_mp) - lv76_eff_max_mp).abs() < 1.0, "hot_world max_mp matches deleveled Lv 76 max_mp: {} vs {} (base {})", post_snap.max_mp, lv76_eff_max_mp, lv76_max_mp);
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn trainer_dialog_and_range_guard_blocks_remote_wrong_npc_and_far_enchant() {
        let (wd, store, mut state, char_id, _book_id, db) = test_world();
        let before = store.lock().unwrap().character_by_id(char_id).unwrap();
        let is_action_failed = |out: &[OutboundCmd]| -> bool {
            out.iter().any(|c| match c {
                OutboundCmd::Send(1, frame) => {
                    l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first()) == Some(&0x25)
                }
                _ => false,
            })
        };
        let has_opcode = |out: &[OutboundCmd], op: u8| -> bool {
            out.iter().any(|c| match c {
                OutboundCmd::Send(1, frame) => {
                    l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first()) == Some(&op)
                }
                _ => false,
            })
        };

        // 1. No active trainer dialog at all -> list, info, and enchant all reject.
        let saved_talk = state.sessions.get_mut(&1).unwrap().active_npc_talk.take();
        let saved_trainer = state.sessions.get_mut(&1).unwrap().active_skill_trainer.take();
        let mut out = Vec::new();
        send_enchant_skill_list(&wd, &store, &mut state, 1, &mut out);
        assert!(is_action_failed(&out) && !has_opcode(&out, 0xfe), "no-dialog list must reject");
        out.clear();
        on_request_ex_enchant_skill_info(&wd, &store, &mut state, 1, 1230, 101, &mut out);
        assert!(is_action_failed(&out) && !has_opcode(&out, 0xfe), "no-dialog info must reject");
        out.clear();
        on_request_ex_enchant_skill(&wd, &store, &mut state, 1, 1230, 101, &mut out);
        assert!(is_action_failed(&out), "no-dialog enchant must reject");

        // 2. Non-trainer NPC (Merchant 7001) dialog -> reject.
        let merch_tmpl = Arc::clone(wd.npc_templates.get(&7001).expect("Merchant 7001"));
        let merch_id = 0x4000_0002u32;
        state.npc_world.npcs.insert(
            merch_id,
            super::npc_world::NpcInstance {
                id: merch_id,
                template: Arc::clone(&merch_tmpl),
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
        let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: merch_id,
            flags: FLAG_ALIVE,
            hp: 1000.0, max_hp: 1000.0, mp: 500.0, max_mp: 500.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: 0.0, y: 0.0, z: 0.0, move_speed: 0.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(super::npc_dialog::ActiveNpcTalk {
            self_id: merch_tmpl.self_id,
            object_id: merch_id,
            name: merch_tmpl.name.clone(),
            title: merch_tmpl.title.clone(),
        });
        state.sessions.get_mut(&1).unwrap().active_skill_trainer = Some(merch_id);
        out.clear();
        send_enchant_skill_list(&wd, &store, &mut state, 1, &mut out);
        assert!(is_action_failed(&out) && !has_opcode(&out, 0xfe), "merchant list must reject");
        out.clear();
        on_request_ex_enchant_skill(&wd, &store, &mut state, 1, 1230, 101, &mut out);
        assert!(is_action_failed(&out), "merchant enchant must reject");

        // 3. Trainer dialog open, but player >250u away -> reject.
        state.sessions.get_mut(&1).unwrap().active_npc_talk = saved_talk;
        state.sessions.get_mut(&1).unwrap().active_skill_trainer = saved_trainer;
        let _ = state.hot_world.set_position(char_id as u32, 300.0, 0.0, 0.0);
        out.clear();
        on_request_ex_enchant_skill_info(&wd, &store, &mut state, 1, 1230, 101, &mut out);
        assert!(is_action_failed(&out) && !has_opcode(&out, 0xfe), "out-of-range info must reject");
        out.clear();
        on_request_ex_enchant_skill(&wd, &store, &mut state, 1, 1230, 101, &mut out);
        assert!(is_action_failed(&out), "out-of-range enchant must reject");
        let after_rej = store.lock().unwrap().character_by_id(char_id).unwrap();
        assert_eq!((after_rej.sp, after_rej.exp, after_rej.level), (before.sp, before.exp, before.level));
        assert_eq!(after_rej.items.iter().filter(|i| i.self_id == 6622).count(), 1);

        // 4. Positive control: back in range with Grand Master 7026 dialog -> info succeeds with canonical Tier 3 cost.
        let _ = state.hot_world.set_position(char_id as u32, 0.0, 0.0, 0.0);
        out.clear();
        on_request_ex_enchant_skill_info(&wd, &store, &mut state, 1, 1230, 101, &mut out);
        let info_body = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(1, frame) => {
                    let b = l2_c4_protocol::unframe_body(frame).ok()?;
                    (b.first() == Some(&0xfe)).then_some(b)
                }
                _ => None,
            })
            .expect("in-range trainer info must emit ExEnchantSkillInfo");
        let mut ir = l2_c4_protocol::PacketReader::new(&info_body);
        assert_eq!(ir.opcode(), Some(0xfe));
        assert_eq!(ir.read_h().unwrap(), 0x18);
        assert_eq!(ir.read_d().unwrap(), 1230);
        assert_eq!(ir.read_d().unwrap(), 101);
        assert_eq!(ir.read_d().unwrap(), 550_000);
        assert_eq!(ir.read_d().unwrap(), 5_500_000);
        assert_eq!(ir.read_d().unwrap(), 92);

        // 5. Route-1-only skill (Summon Kat the Cat 1111, Tier 1) allows 101 (306k/3.06M) and rejects Cost route 141.
        let kat_base = wd.skill_def(1111).unwrap().level_defs.iter().map(|l| l.level).max().unwrap();
        store
            .lock()
            .unwrap()
            .enchant_skill_atomic(
                char_id,
                0,
                0,
                0,
                &[],
                None,
                &NewSkillSpec {
                    self_id: 1111,
                    name: "Summon Kat the Cat".to_string(),
                    passive: false,
                    level: kat_base,
                },
            )
            .unwrap();
        out.clear();
        on_request_ex_enchant_skill_info(&wd, &store, &mut state, 1, 1111, 141, &mut out);
        assert!(is_action_failed(&out) && !has_opcode(&out, 0xfe), "route-1-only 1111 must reject route 2");
        out.clear();
        on_request_ex_enchant_skill_info(&wd, &store, &mut state, 1, 1111, 101, &mut out);
        let kat_info = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(1, frame) => {
                    let b = l2_c4_protocol::unframe_body(frame).ok()?;
                    (b.first() == Some(&0xfe)).then_some(b)
                }
                _ => None,
            })
            .expect("route-1-only 1111 must accept route 1");
        let mut kr = l2_c4_protocol::PacketReader::new(&kat_info);
        assert_eq!(kr.opcode(), Some(0xfe));
        assert_eq!(kr.read_h().unwrap(), 0x18);
        assert_eq!(kr.read_d().unwrap(), 1111);
        assert_eq!(kr.read_d().unwrap(), 101);
        assert_eq!(kr.read_d().unwrap(), 306_000);
        assert_eq!(kr.read_d().unwrap(), 3_060_000);
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn extra_skill_enchant_npcs_7835_and_8582_are_accepted_in_range_and_rejected_far() {
        let (wd, store, mut state, char_id, _book_id, db) = test_world();
        let is_action_failed = |out: &[OutboundCmd]| -> bool {
            out.iter().any(|c| match c {
                OutboundCmd::Send(1, frame) => {
                    l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first()) == Some(&0x25)
                }
                _ => false,
            })
        };
        let has_ex_subop = |out: &[OutboundCmd], expected_sub: i16| -> bool {
            out.iter().any(|c| match c {
                OutboundCmd::Send(1, frame) => {
                    let Ok(b) = l2_c4_protocol::unframe_body(frame) else {
                        return false;
                    };
                    if b.first() != Some(&0xfe) {
                        return false;
                    }
                    let mut r = l2_c4_protocol::PacketReader::new(&b);
                    r.read_h().ok() == Some(expected_sub)
                }
                _ => false,
            })
        };
        for (idx, npc_id) in [7835u32, 8582u32].into_iter().enumerate() {
            let tmpl = Arc::clone(
                wd.npc_templates
                    .get(&npc_id)
                    .unwrap_or_else(|| panic!("NPC template {npc_id} missing")),
            );
            let obj_id = 0x4000_0100u32 + idx as u32;
            state.npc_world.npcs.insert(
                obj_id,
                super::npc_world::NpcInstance {
                    id: obj_id,
                    template: Arc::clone(&tmpl),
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
            let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
                entity_id: obj_id,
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
            if let Some(s) = state.sessions.get_mut(&1u64) {
                s.known_npcs.insert(obj_id);
                s.active_npc_talk = None;
                s.active_skill_trainer = None;
            }
            let _ = state.hot_world.set_position(char_id as u32, 0.0, 0.0, 0.0);
            let mut out = Vec::new();
            super::npc_dialog::on_npc_talk(&wd, &store, &mut state, 1, obj_id, &mut out);
            let html = out
                .iter()
                .find_map(|c| match c {
                    OutboundCmd::Send(1, frame) => {
                        let b = l2_c4_protocol::unframe_body(frame).ok()?;
                        if b.first() != Some(&0x0f) {
                            return None;
                        }
                        let mut r = l2_c4_protocol::PacketReader::new(&b);
                        let _ = r.read_d().ok()?;
                        r.read_s().ok()
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("NPC {npc_id} on_npc_talk must emit NpcHtmlMessage"));
            assert!(
                html.contains("bypass -h enchant-skill-list"),
                "NPC {npc_id} dialog must expose enchant-skill-list: {html}"
            );
            assert!(
                html.contains("bypass -h skill-learn"),
                "NPC {npc_id} dialog must expose skill-learn: {html}"
            );
            if npc_id == 8582 {
                assert!(
                    html.contains("8582-quest"),
                    "NPC 8582 dialog must preserve 8582-quest: {html}"
                );
            }
            out.clear();
            send_enchant_skill_list(&wd, &store, &mut state, 1, &mut out);
            assert!(
                has_ex_subop(&out, 0x17) && !is_action_failed(&out),
                "NPC {npc_id} in range must send ExEnchantSkillList (0xfe:0x17)"
            );
            out.clear();
            on_request_ex_enchant_skill_info(&wd, &store, &mut state, 1, 1230, 101, &mut out);
            assert!(
                has_ex_subop(&out, 0x18) && !is_action_failed(&out),
                "NPC {npc_id} in range must send ExEnchantSkillInfo (0xfe:0x18)"
            );
            // Negative control: moving outside TALK_RANGE rejects both list and info.
            let _ = state.hot_world.set_position(char_id as u32, 300.0, 0.0, 0.0);
            out.clear();
            send_enchant_skill_list(&wd, &store, &mut state, 1, &mut out);
            assert!(
                is_action_failed(&out) && !has_ex_subop(&out, 0x17),
                "NPC {npc_id} out of range list must reject"
            );
            out.clear();
            on_request_ex_enchant_skill_info(&wd, &store, &mut state, 1, 1230, 101, &mut out);
            assert!(
                is_action_failed(&out) && !has_ex_subop(&out, 0x18),
                "NPC {npc_id} out of range info must reject"
            );
        }
        let _ = std::fs::remove_file(&db);
    }
}
