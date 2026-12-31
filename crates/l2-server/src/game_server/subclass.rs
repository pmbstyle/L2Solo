//! Lineage 2 Chronicle 4 Subclass System (`subclass` bypass on Grand Masters / Temple Priests).
//!
//! C4 rules enforced:
//! - Base class must already be a 2nd- or 3rd-profession class.
//! - Active class AND every existing subclass must be at least level `75` to add a new subclass.
//! - New (or cancelled/replaced) subclass starts at level `40` with `sp = 0` and level-40 base EXP/vitals.
//! - Maximum `3` subclasses per character (base class is slot `0`, subclasses occupy slots `1..=3`).
//! - Overlord (`51`) and Warsmith (`57`) can never be chosen as subclasses (but may hold subclasses as base).
//! - Elves (`race 1`) cannot pick Dark Elf (`race 2`) subclasses and vice versa.
//! - Equivalent C4 class groups (Tanks, Daggers, Archers, Nukers, Summoners, Healers, Enchanters)
//!   and already-owned class branches are mutually exclusive.
//! - Olympiad queued/prep/active players and players with active pets/servitors cannot manage subclasses.
//! - Live `hot_world` vitals are flushed before snapshot/switch, `cur_cp` is persisted accurately,
//!   `UserInfo` is rebuilt after clamping, `EtcStatusUpdate` is synced, and `StatusUpdate` carries
//!   EXP/SP/load/CP.
//! - Active buffs (preserving henna), toggles, and skill reuse timers are cleared on switch.
//! - Skills are isolated per class slot inside atomic SQLite transactions (`character_subclasses`,
//!   `character_subclass_skills`).

use l2_c4_protocol::game_responses::{encode_action_failed, encode_social_action};
use l2_hot_world_core::{FLAG_ALIVE, FLAG_COMBAT};

use crate::data_loader::LoadedWorldData;
use crate::persistence::{NewSkillSpec, SubclassError, SubclassRecord, WorldStore};

use super::admin::{
    broadcast_char_info_to_viewers, class_lineage, is_subclass_master_npc, SECOND_PROF_MAP,
};
use super::aoi::broadcast_to_player_and_viewers;
use super::effects::{
    build_abnormal_status_update_packet, clear_effects_preserving_henna, serialize_effects_json,
};
use super::npc_dialog::{html_esc, send_npc_html};
use super::progression::{
    build_actor_user_info_with_effects, load_actor_record_for_refresh, send_full_status_update,
    send_skills_and_shortcut_refresh,
};
use super::teleport::has_nearby_talk_npc;
use super::*;

pub(super) const SUBCLASS_MIN_LEVEL: i32 = 75;
pub(super) const SUBCLASS_START_LEVEL: i32 = 40;
pub(super) const MAX_SUBCLASSES: usize = 3;
pub(super) const MIMIRS_ELIXIR_QUEST_ID: i32 = 235;

fn has_completed_mimirs_elixir(store: &std::sync::Mutex<WorldStore>, char_id: i64) -> bool {
    let Ok(st) = store.lock() else {
        eprintln!("[subclass] warning: store mutex poisoned checking Q235 for char_id={char_id}");
        return false;
    };
    match st.quests_for_character(char_id) {
        Ok(qs) => qs
            .iter()
            .any(|q| q.quest_id == MIMIRS_ELIXIR_QUEST_ID && q.state == "completed"),
        Err(err) => {
            eprintln!("[subclass] failed to read quests for char_id={char_id}: {err}");
            false
        }
    }
}

#[derive(Clone, Copy)]
struct SubclassCandidate {
    class_id: i32,
    name: &'static str,
    race: i32,
    /// Mutual-exclusion archetype group (`None` = only exact class match excluded).
    group: Option<u8>,
}

const GRP_TANK: u8 = 1;
const GRP_DAGGER: u8 = 2;
const GRP_ARCHER: u8 = 3;
const GRP_NUKER: u8 = 4;
const GRP_SUMMONER: u8 = 5;
const GRP_HEALER: u8 = 6;
const GRP_ENCHANTER: u8 = 7;

/// All C4 2nd-profession classes selectable as subclasses (Overlord 51 and Warsmith 57 excluded).
const SUBCLASS_CANDIDATES: &[SubclassCandidate] = &[
    // Human (race 0)
    SubclassCandidate { class_id: 2, name: "Gladiator", race: 0, group: None },
    SubclassCandidate { class_id: 3, name: "Warlord", race: 0, group: None },
    SubclassCandidate { class_id: 5, name: "Paladin", race: 0, group: Some(GRP_TANK) },
    SubclassCandidate { class_id: 6, name: "Dark Avenger", race: 0, group: Some(GRP_TANK) },
    SubclassCandidate { class_id: 8, name: "Treasure Hunter", race: 0, group: Some(GRP_DAGGER) },
    SubclassCandidate { class_id: 9, name: "Hawkeye", race: 0, group: Some(GRP_ARCHER) },
    SubclassCandidate { class_id: 12, name: "Sorcerer", race: 0, group: Some(GRP_NUKER) },
    SubclassCandidate { class_id: 13, name: "Necromancer", race: 0, group: None },
    SubclassCandidate { class_id: 14, name: "Warlock", race: 0, group: Some(GRP_SUMMONER) },
    SubclassCandidate { class_id: 16, name: "Bishop", race: 0, group: Some(GRP_HEALER) },
    SubclassCandidate { class_id: 17, name: "Prophet", race: 0, group: None },
    // Elf (race 1)
    SubclassCandidate { class_id: 20, name: "Temple Knight", race: 1, group: Some(GRP_TANK) },
    SubclassCandidate { class_id: 21, name: "Swordsinger", race: 1, group: Some(GRP_ENCHANTER) },
    SubclassCandidate { class_id: 23, name: "Plains Walker", race: 1, group: Some(GRP_DAGGER) },
    SubclassCandidate { class_id: 24, name: "Silver Ranger", race: 1, group: Some(GRP_ARCHER) },
    SubclassCandidate { class_id: 27, name: "Spellsinger", race: 1, group: Some(GRP_NUKER) },
    SubclassCandidate { class_id: 28, name: "Elemental Summoner", race: 1, group: Some(GRP_SUMMONER) },
    SubclassCandidate { class_id: 30, name: "Elven Elder", race: 1, group: Some(GRP_HEALER) },
    // Dark Elf (race 2)
    SubclassCandidate { class_id: 33, name: "Shillien Knight", race: 2, group: Some(GRP_TANK) },
    SubclassCandidate { class_id: 34, name: "Bladedancer", race: 2, group: Some(GRP_ENCHANTER) },
    SubclassCandidate { class_id: 36, name: "Abyss Walker", race: 2, group: Some(GRP_DAGGER) },
    SubclassCandidate { class_id: 37, name: "Phantom Ranger", race: 2, group: Some(GRP_ARCHER) },
    SubclassCandidate { class_id: 40, name: "Spellhowler", race: 2, group: Some(GRP_NUKER) },
    SubclassCandidate { class_id: 41, name: "Phantom Summoner", race: 2, group: Some(GRP_SUMMONER) },
    SubclassCandidate { class_id: 43, name: "Shillien Elder", race: 2, group: Some(GRP_HEALER) },
    // Orc (race 3) — Overlord (51) forbidden as subclass in C4
    SubclassCandidate { class_id: 46, name: "Destroyer", race: 3, group: None },
    SubclassCandidate { class_id: 48, name: "Tyrant", race: 3, group: None },
    SubclassCandidate { class_id: 52, name: "Warcryer", race: 3, group: None },
    // Dwarf (race 4) — Warsmith (57) forbidden as subclass in C4
    SubclassCandidate { class_id: 55, name: "Bounty Hunter", race: 4, group: None },
];

/// Maps any 2nd- or 3rd-profession class ID to its canonical 2nd-profession class ID.
fn canonical_second_class_id(class_id: i32) -> i32 {
    if let Some(route) = l2_quest_core::third_profession::by_third_class(class_id) {
        route.parent_class_id
    } else {
        class_id
    }
}

fn candidate_for(class_id: i32) -> Option<SubclassCandidate> {
    let second = canonical_second_class_id(class_id);
    SUBCLASS_CANDIDATES.iter().copied().find(|c| c.class_id == second)
}

fn subclass_group_for(class_id: i32) -> Option<u8> {
    candidate_for(class_id).and_then(|c| c.group)
}

fn is_second_class_id(class_id: i32) -> bool {
    SECOND_PROF_MAP
        .iter()
        .any(|&(_, children)| children.contains(&class_id))
}

fn is_second_or_third_class_id(class_id: i32) -> bool {
    is_second_class_id(canonical_second_class_id(class_id))
}

/// Checks whether `target_class_id` is legal to take as a C4 subclass given `base_race` and
/// the list of existing class IDs (base class + other subclass slots).
pub(super) fn is_subclass_allowed(
    base_race: i32,
    existing_class_ids: &[i32],
    target_class_id: i32,
) -> bool {
    // Base/existing classes must include a valid 2nd/3rd-profession base class (rejects 0th/1st class).
    let Some(&base_class_id) = existing_class_ids.first() else {
        return false;
    };
    if !is_second_or_third_class_id(base_class_id) {
        return false;
    }
    // Hard-banned in C4 (Overlord 51, Warsmith 57) and target must be a 2nd-class profession.
    if target_class_id == 51 || target_class_id == 57 || !is_second_class_id(target_class_id) {
        return false;
    }
    let Some(cand) = SUBCLASS_CANDIDATES.iter().copied().find(|c| c.class_id == target_class_id) else {
        return false;
    };
    // Elf (1) and Dark Elf (2) are mutually exclusive across base and all subclasses.
    let mut forbids_elf = base_race == 2;
    let mut forbids_de = base_race == 1;
    for &existing in existing_class_ids {
        let ex_second = canonical_second_class_id(existing);
        if ex_second == target_class_id {
            return false;
        }
        if let Some(ex_cand) = candidate_for(ex_second) {
            if ex_cand.race == 1 {
                forbids_de = true;
            } else if ex_cand.race == 2 {
                forbids_elf = true;
            }
            if cand.group.is_some() && ex_cand.group == cand.group {
                return false;
            }
        } else if let Some(g) = subclass_group_for(ex_second) {
            if cand.group == Some(g) {
                return false;
            }
        }
    }
    if (cand.race == 1 && forbids_elf) || (cand.race == 2 && forbids_de) {
        return false;
    }
    true
}

pub(super) fn eligible_subclass_targets(
    base_race: i32,
    existing_class_ids: &[i32],
) -> Vec<(i32, &'static str)> {
    SUBCLASS_CANDIDATES
        .iter()
        .filter(|c| is_subclass_allowed(base_race, existing_class_ids, c.class_id))
        .map(|c| (c.class_id, c.name))
        .collect()
}

fn all_subclasses_eligible_for_new(rows: &[SubclassRecord], current_level: i32) -> bool {
    if current_level < SUBCLASS_MIN_LEVEL {
        return false;
    }
    rows.iter()
        .filter(|r| r.class_index > 0)
        .all(|r| r.level >= SUBCLASS_MIN_LEVEL)
}

fn initial_skills_for_subclass(
    world_data: &LoadedWorldData,
    class_id: i32,
    level: i32,
    auto_learn_skills: bool,
) -> Vec<NewSkillSpec> {
    if !auto_learn_skills {
        return Vec::new();
    }
    let mut best: std::collections::BTreeMap<u32, NewSkillSpec> = std::collections::BTreeMap::new();
    for cid in class_lineage(class_id) {
        let Ok(cid_u32) = u32::try_from(cid) else {
            continue;
        };
        let Some(entries) = world_data.skill_trees.get(&cid_u32) else {
            continue;
        };
        for entry in entries {
            let Some(requested) = l2_skills_core::lifecycle::select_tree_skill_by(
                &entry.levels,
                level,
                |lv| lv.p_level,
            ) else {
                continue;
            };
            let Some(def) = world_data.skill_def(entry.self_id) else {
                continue;
            };
            let Some(resolved_level) = def.resolve_level(requested.level) else {
                continue;
            };
            let keep = best
                .get(&entry.self_id)
                .is_none_or(|prev| resolved_level > prev.level);
            if keep {
                best.insert(
                    entry.self_id,
                    NewSkillSpec {
                        self_id: entry.self_id,
                        name: if entry.name.is_empty() {
                            def.name.clone()
                        } else {
                            entry.name.clone()
                        },
                        passive: def.passive,
                        level: resolved_level,
                    },
                );
            }
        }
    }
    best.into_values().collect()
}

fn nearby_subclass_master(state: &WorldState, conn_id: u64) -> Option<(u32, u32)> {
    let (npc_obj_id, npc_self_id) = has_nearby_talk_npc(state, conn_id)?;
    let npc = state.npc_world.npcs.get(&npc_obj_id)?;
    if is_subclass_master_npc(npc_self_id, &npc.template.kind, &npc.template.title) {
        Some((npc_obj_id, npc_self_id))
    } else {
        None
    }
}

fn is_busy_for_subclass(state: &WorldState, conn_id: u64, char_id: i64) -> Option<&'static str> {
    let s = state.sessions.get(&conn_id)?;
    let actor = s.actor.as_ref()?;
    let now_ms = state.wall_clock.now_ms();
    let snap = state.hot_world.get_entity(char_id as u32)?;
    if (snap.flags & FLAG_ALIVE) == 0 {
        return Some("You cannot manage subclasses while dead.");
    }
    if (snap.flags & FLAG_COMBAT) != 0
        || s.combat.active_cast.is_some()
        || s.combat.pending_hit.is_some()
        || s.combat.swing_end_ms > now_ms
    {
        return Some("You cannot manage subclasses while in combat.");
    }
    if actor.private_store_type != 0
        || s.active_merchant_trade.is_some()
        || s.active_trade.is_some()
        || s.active_enchant_item.is_some()
    {
        return Some("You cannot manage subclasses while trading or using a private store.");
    }
    if super::olympiad::is_queued(state, char_id)
        || super::olympiad::is_in_olympiad_prep(state, char_id)
        || super::olympiad::is_in_active_olympiad_match(state, char_id)
    {
        return Some("You cannot manage subclasses while registered for or participating in the Grand Olympiad.");
    }
    if state.npc_world.active_summon_for_owner(char_id).is_some() {
        return Some("You must unsummon your pet or servitor before managing subclasses.");
    }
    None
}

fn cleared_effects_json_for_session(state: &WorldState, conn_id: u64, now_ms: u64) -> String {
    let mut cloned = state
        .sessions
        .get(&conn_id)
        .map(|s| s.effects.clone())
        .unwrap_or_default();
    let _ = clear_effects_preserving_henna(&mut cloned);
    serialize_effects_json(&cloned, now_ms)
}

/// Flushes live `hot_world` HP/MP/CP into `WorldStore` before atomic subclass snapshots
/// so injured/OOM players cannot swap classes to restore stale full DB vitals.
fn flush_live_vitals_to_store(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    char_id: i64,
) {
    let Some(snap) = state.hot_world.get_entity(char_id as u32) else {
        return;
    };
    if let Ok(mut st) = store.lock()
        && let Some(ch) = st.character_by_id(char_id)
    {
        let _ = st.record_vitals(
            char_id,
            f64::from(snap.hp).max(0.0),
            ch.max_hp,
            f64::from(snap.mp).max(0.0),
            ch.max_mp,
            f64::from(snap.cp).max(0.0),
            true,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_active_class_refresh(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    fill_vitals: bool,
    emit_social: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let now_ms = state.wall_clock.now_ms();
    let skills = store
        .lock()
        .ok()
        .map(|st| st.skills_for_character(char_id))
        .unwrap_or_default();
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        let _ = clear_effects_preserving_henna(&mut session.effects);
        session.next_effect_expiry_ms = None;
        session.toggle_states.clear();
        session.skill_reuse_until.clear();
        session.skill_reuse_duration_ms.clear();
        session.skill_reuse_level.clear();
        session.active_skill_trainer = None;
        session.known_skills.clear();
        for &(sid, lv, passive) in &skills {
            session.known_skills.insert(sid, (lv, passive));
        }
    }
    let _ = super::summon::clear_cubics_for_char(Some(store), state, char_id, false, now_ms);
    let Some(mut ch) = load_actor_record_for_refresh(store, state, conn_id, char_id) else {
        return false;
    };
    // First compute effective max vitals for the newly active class after clearing buffs.
    let Some((_, _, max_hp, max_mp, max_cp)) =
        build_actor_user_info_with_effects(state, conn_id, world_data, &ch, now_ms)
    else {
        return false;
    };
    let (cur_hp, cur_mp, cur_cp) = if fill_vitals {
        (max_hp, max_mp, max_cp)
    } else {
        (
            ch.hp.clamp(1.0, max_hp),
            ch.mp.clamp(0.0, max_mp),
            ch.cp.clamp(0.0, max_cp),
        )
    };
    ch.hp = cur_hp;
    ch.max_hp = max_hp;
    ch.mp = cur_mp;
    ch.max_mp = max_mp;
    ch.cp = cur_cp;
    if let Ok(mut st) = store.lock() {
        let _ = st.record_vitals(char_id, cur_hp, max_hp, cur_mp, max_mp, cur_cp, true);
    }
    // Rebuild UserInfo unconditionally after clamping/filling so wire vitals match DB and StatusUpdate.
    let Some((user_info_pkt, view, _, _, _)) =
        build_actor_user_info_with_effects(state, conn_id, world_data, &ch, now_ms)
    else {
        return false;
    };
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
    super::sync_etc_status_flags(world_data, state, conn_id, &ch, view.weight_penalty, outbound);
    if emit_social {
        let social = encode_social_action(char_id as i32, 15);
        broadcast_to_player_and_viewers(state, conn_id, &social, outbound);
    }
    let effects_pkt = state
        .sessions
        .get(&conn_id)
        .map(|s| build_abnormal_status_update_packet(&s.effects, now_ms));
    if let Some(pkt) = effects_pkt {
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
    super::party::broadcast_party_spelled_for_char(state, char_id, now_ms, outbound);
    if let Ok(st) = store.lock() {
        send_skills_and_shortcut_refresh(&st, state, conn_id, char_id, &skills, outbound);
    }
    super::private_store::send_ex_storage_max_count(state, conn_id, outbound);
    queue_send(&mut state.sessions, conn_id, &user_info_pkt, outbound);
    send_full_status_update(
        state, conn_id, &ch, &view, cur_hp, max_hp, cur_mp, max_mp, cur_cp, max_cp, true, outbound,
    );
    broadcast_char_info_to_viewers(state, conn_id, outbound);
    true
}

/// Loads subclass rows and overlays live `(current_class_id, current_level)` onto the active row
/// so menus and restriction checks never read stale snapshot data after promotions or level-ups.
fn current_slots_and_base(
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    current_class_id: i32,
    current_level: i32,
) -> (Vec<SubclassRecord>, i32) {
    let Ok(st) = store.lock() else {
        return (Vec::new(), current_class_id);
    };
    let mut rows = st.fetch_subclasses(char_id);
    for row in &mut rows {
        if row.active {
            row.class_id = current_class_id;
            row.level = current_level;
        }
    }
    if rows.is_empty() {
        return (rows, current_class_id);
    }
    let base_class = rows
        .iter()
        .find(|r| r.class_index == 0)
        .map_or(current_class_id, |r| r.class_id);
    (rows, base_class)
}

/// Builds existing class IDs with base class (`slot 0`) strictly first.
fn ordered_existing_classes(rows: &[SubclassRecord], base_class_id: i32) -> Vec<i32> {
    if rows.is_empty() {
        return vec![base_class_id];
    }
    let mut out = Vec::with_capacity(rows.len());
    out.push(base_class_id);
    for r in rows {
        if r.class_index != 0 {
            out.push(r.class_id);
        }
    }
    out
}

/// Handles `bypass -h subclass ...` on Grand Masters and Temple Priests.
pub(super) fn handle_bypass_subclass(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((host_obj_id, _)) = nearby_subclass_master(state, conn_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let Some((char_id, current_class_id, current_level, race)) =
        state.sessions.get(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let a = s.actor.as_ref()?;
            Some((a.char_id, a.class_id, a.level, a.race))
        })
    else {
        return;
    };
    if let Some(reason) = is_busy_for_subclass(state, conn_id, char_id) {
        let html = format!("<html><body>Sub Class:<br>{reason}</body></html>");
        send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
        return;
    }

    let sub = parts.get(1).copied().unwrap_or("menu");
    match sub {
        "menu" => {
            let html = "<html><body>Sub Class:<br><br>\
                <a action=\"bypass -h subclass add-menu\">Add a sub class.</a><br>\
                <a action=\"bypass -h subclass change-menu\">Change sub class.</a><br>\
                <a action=\"bypass -h subclass cancel-menu\">Cancel the current sub class and change to another sub class.</a><br>\
                </body></html>";
            send_npc_html(&mut state.sessions, conn_id, host_obj_id, html, outbound);
        }
        "add-menu" => {
            if !has_completed_mimirs_elixir(&runtime.store, char_id) {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    host_obj_id,
                    "<html><body>Add Sub Class:<br>You must complete the <font color=\"LEVEL\">Mimir's Elixir</font> quest before adding a sub class.</body></html>",
                    outbound,
                );
                return;
            }
            let (rows, base_class_id) =
                current_slots_and_base(&runtime.store, char_id, current_class_id, current_level);
            if !is_second_or_third_class_id(base_class_id) {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    host_obj_id,
                    "<html><body>Add Sub Class:<br>You must complete your 2nd class transfer before adding a sub class.</body></html>",
                    outbound,
                );
                return;
            }
            let sub_count = rows.iter().filter(|r| r.class_index > 0).count();
            if !all_subclasses_eligible_for_new(&rows, current_level) {
                let html = format!(
                    "<html><body>Add Sub Class:<br>Your active class and all existing sub classes must be at least level <font color=\"LEVEL\">{SUBCLASS_MIN_LEVEL}</font> to add a sub class.</body></html>"
                );
                send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
                return;
            }
            if sub_count >= MAX_SUBCLASSES {
                let html = format!(
                    "<html><body>Add Sub Class:<br>You cannot have more than {MAX_SUBCLASSES} sub classes.</body></html>"
                );
                send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
                return;
            }
            let existing = ordered_existing_classes(&rows, base_class_id);
            let mut html = String::from("<html><body>Add Sub Class:<br>Choose a sub class:<br><br>");
            for (cid, name) in eligible_subclass_targets(race, &existing) {
                html.push_str(&format!(
                    r#"<a action="bypass -h subclass add {cid}">{}</a><br>"#,
                    html_esc(name)
                ));
            }
            html.push_str("<br><a action=\"bypass -h subclass menu\">Back</a></body></html>");
            send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
        }
        "add" => {
            if !has_completed_mimirs_elixir(&runtime.store, char_id) {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    host_obj_id,
                    "<html><body>Add Sub Class:<br>You must complete the <font color=\"LEVEL\">Mimir's Elixir</font> quest before adding a sub class.</body></html>",
                    outbound,
                );
                return;
            }
            let Ok(target_class_id) = parts.get(2).copied().unwrap_or("").parse::<i32>() else {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    host_obj_id,
                    "<html><body>Add Sub Class:<br>Invalid class selection.</body></html>",
                    outbound,
                );
                return;
            };
            let (rows, base_class_id) =
                current_slots_and_base(&runtime.store, char_id, current_class_id, current_level);
            if !is_second_or_third_class_id(base_class_id) {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    host_obj_id,
                    "<html><body>Add Sub Class:<br>You must complete your 2nd class transfer before adding a sub class.</body></html>",
                    outbound,
                );
                return;
            }
            if !all_subclasses_eligible_for_new(&rows, current_level) {
                let html = format!(
                    "<html><body>Add Sub Class:<br>Your active class and all existing sub classes must be at least level <font color=\"LEVEL\">{SUBCLASS_MIN_LEVEL}</font> to add a sub class.</body></html>"
                );
                send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
                return;
            }
            let existing = ordered_existing_classes(&rows, base_class_id);
            if !is_subclass_allowed(race, &existing, target_class_id) {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    host_obj_id,
                    "<html><body>Add Sub Class:<br>That class cannot be added as a sub class for your character.</body></html>",
                    outbound,
                );
                return;
            }
            flush_live_vitals_to_store(&runtime.store, state, char_id);
            let exp_40 = runtime
                .world_data
                .static_world
                .experience()
                .exp_for_level(SUBCLASS_START_LEVEL as u32)
                .unwrap_or(0) as i64;
            let (hp_40, mp_40, cp_40) = runtime
                .world_data
                .vitals_for(target_class_id as u32, SUBCLASS_START_LEVEL as u32);
            let auto_learn = state.sim.config.general.auto_learn_skills;
            let initial_skills = initial_skills_for_subclass(
                &runtime.world_data,
                target_class_id,
                SUBCLASS_START_LEVEL,
                auto_learn,
            );
            let now_ms = state.wall_clock.now_ms();
            let effects_json = cleared_effects_json_for_session(state, conn_id, now_ms);
            let res = {
                let Ok(mut st) = runtime.store.lock() else {
                    return;
                };
                st.add_subclass_atomic(
                    char_id,
                    SUBCLASS_MIN_LEVEL,
                    MAX_SUBCLASSES,
                    target_class_id,
                    SUBCLASS_START_LEVEL,
                    exp_40,
                    hp_40,
                    mp_40,
                    cp_40,
                    &effects_json,
                    &initial_skills,
                )
            };
            match res {
                Ok(slot) => {
                    apply_active_class_refresh(
                        &runtime.world_data,
                        &runtime.store,
                        state,
                        conn_id,
                        char_id,
                        true,
                        true,
                        outbound,
                    );
                    let cname = super::observer_bridge::class_name(&runtime.world_data, target_class_id);
                    let html = format!(
                        "<html><body>Add Sub Class:<br>Your new sub class <font color=\"LEVEL\">{}</font> (slot {slot}) has been added at level {SUBCLASS_START_LEVEL}.</body></html>",
                        html_esc(&cname)
                    );
                    send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
                }
                Err(SubclassError::LevelTooLow) => {
                    let html = format!(
                        "<html><body>Add Sub Class:<br>Your active class and all existing sub classes must be at least level <font color=\"LEVEL\">{SUBCLASS_MIN_LEVEL}</font> to add a sub class.</body></html>"
                    );
                    send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
                }
                Err(SubclassError::MaxSubclasses) => {
                    let html = format!(
                        "<html><body>Add Sub Class:<br>You cannot have more than {MAX_SUBCLASSES} sub classes.</body></html>"
                    );
                    send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
                }
                Err(_) => {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                }
            }
        }
        "change-menu" => {
            let (rows, _) =
                current_slots_and_base(&runtime.store, char_id, current_class_id, current_level);
            if rows.is_empty() {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    host_obj_id,
                    "<html><body>Change Sub Class:<br>You do not have any sub classes to change to.</body></html>",
                    outbound,
                );
                return;
            }
            let mut html = String::from("<html><body>Change Sub Class:<br>Select a class:<br><br>");
            for row in rows {
                let cname = super::observer_bridge::class_name(&runtime.world_data, row.class_id);
                let label = if row.class_index == 0 {
                    format!("Base: {cname} (Lv {})", row.level)
                } else {
                    format!("Sub {}: {cname} (Lv {})", row.class_index, row.level)
                };
                if row.active {
                    html.push_str(&format!("{} [Active]<br>", html_esc(&label)));
                } else {
                    html.push_str(&format!(
                        r#"<a action="bypass -h subclass change {}">{}</a><br>"#,
                        row.class_index,
                        html_esc(&label)
                    ));
                }
            }
            html.push_str("<br><a action=\"bypass -h subclass menu\">Back</a></body></html>");
            send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
        }
        "change" => {
            let Ok(target_slot) = parts.get(2).copied().unwrap_or("").parse::<i32>() else {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    host_obj_id,
                    "<html><body>Change Sub Class:<br>Invalid slot selection.</body></html>",
                    outbound,
                );
                return;
            };
            flush_live_vitals_to_store(&runtime.store, state, char_id);
            let now_ms = state.wall_clock.now_ms();
            let effects_json = cleared_effects_json_for_session(state, conn_id, now_ms);
            let res = {
                let Ok(mut st) = runtime.store.lock() else {
                    return;
                };
                st.switch_subclass_atomic(char_id, target_slot, &effects_json)
            };
            match res {
                Ok(target) => {
                    apply_active_class_refresh(
                        &runtime.world_data,
                        &runtime.store,
                        state,
                        conn_id,
                        char_id,
                        false,
                        true,
                        outbound,
                    );
                    let cname =
                        super::observer_bridge::class_name(&runtime.world_data, target.class_id);
                    let html = format!(
                        "<html><body>Change Sub Class:<br>Your class has been changed to <font color=\"LEVEL\">{}</font> (Lv {}).</body></html>",
                        html_esc(&cname),
                        target.level
                    );
                    send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
                }
                Err(SubclassError::AlreadyActive) => {
                    send_npc_html(
                        &mut state.sessions,
                        conn_id,
                        host_obj_id,
                        "<html><body>Change Sub Class:<br>That class is already active.</body></html>",
                        outbound,
                    );
                }
                Err(_) => {
                    send_npc_html(
                        &mut state.sessions,
                        conn_id,
                        host_obj_id,
                        "<html><body>Change Sub Class:<br>Unable to switch to the selected sub class.</body></html>",
                        outbound,
                    );
                }
            }
        }
        "cancel-menu" => {
            let (rows, _) =
                current_slots_and_base(&runtime.store, char_id, current_class_id, current_level);
            let subs: Vec<SubclassRecord> =
                rows.into_iter().filter(|r| r.class_index > 0).collect();
            if subs.is_empty() {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    host_obj_id,
                    "<html><body>Cancel Sub Class:<br>You have no sub classes to cancel.</body></html>",
                    outbound,
                );
                return;
            }
            let mut html = String::from(
                "<html><body>Cancel Sub Class:<br>Select the sub class slot to cancel:<br><br>",
            );
            for row in subs {
                let cname = super::observer_bridge::class_name(&runtime.world_data, row.class_id);
                let label = format!("Slot {}: {} (Lv {})", row.class_index, cname, row.level);
                html.push_str(&format!(
                    r#"<a action="bypass -h subclass cancel-pick {}">{}</a><br>"#,
                    row.class_index,
                    html_esc(&label)
                ));
            }
            html.push_str("<br><a action=\"bypass -h subclass menu\">Back</a></body></html>");
            send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
        }
        "cancel-pick" => {
            let Ok(target_slot) = parts.get(2).copied().unwrap_or("").parse::<i32>() else {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    host_obj_id,
                    "<html><body>Cancel Sub Class:<br>Invalid slot selection.</body></html>",
                    outbound,
                );
                return;
            };
            if target_slot <= 0 {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    host_obj_id,
                    "<html><body>Cancel Sub Class:<br>You cannot cancel your base class.</body></html>",
                    outbound,
                );
                return;
            }
            let (rows, base_class_id) =
                current_slots_and_base(&runtime.store, char_id, current_class_id, current_level);
            if !rows.iter().any(|r| r.class_index == target_slot) {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    host_obj_id,
                    "<html><body>Cancel Sub Class:<br>Selected sub class slot does not exist.</body></html>",
                    outbound,
                );
                return;
            }
            let other_rows: Vec<SubclassRecord> =
                rows.into_iter().filter(|r| r.class_index != target_slot).collect();
            let other_classes = ordered_existing_classes(&other_rows, base_class_id);
            let mut html = format!(
                "<html><body>Cancel Sub Class:<br>Choose a new class for slot {target_slot}:<br><br>"
            );
            for (cid, name) in eligible_subclass_targets(race, &other_classes) {
                html.push_str(&format!(
                    r#"<a action="bypass -h subclass cancel {target_slot} {cid}">{}</a><br>"#,
                    html_esc(name)
                ));
            }
            html.push_str("<br><a action=\"bypass -h subclass cancel-menu\">Back</a></body></html>");
            send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
        }
        "cancel" => {
            let (Ok(target_slot), Ok(new_class_id)) = (
                parts.get(2).copied().unwrap_or("").parse::<i32>(),
                parts.get(3).copied().unwrap_or("").parse::<i32>(),
            ) else {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    host_obj_id,
                    "<html><body>Cancel Sub Class:<br>Invalid slot or class selection.</body></html>",
                    outbound,
                );
                return;
            };
            if target_slot <= 0 {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    host_obj_id,
                    "<html><body>Cancel Sub Class:<br>You cannot cancel your base class.</body></html>",
                    outbound,
                );
                return;
            }
            let (rows, base_class_id) =
                current_slots_and_base(&runtime.store, char_id, current_class_id, current_level);
            if !rows.iter().any(|r| r.class_index == target_slot) {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    host_obj_id,
                    "<html><body>Cancel Sub Class:<br>Selected sub class slot does not exist.</body></html>",
                    outbound,
                );
                return;
            }
            let other_rows: Vec<SubclassRecord> =
                rows.into_iter().filter(|r| r.class_index != target_slot).collect();
            let other_classes = ordered_existing_classes(&other_rows, base_class_id);
            if !is_subclass_allowed(race, &other_classes, new_class_id) {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    host_obj_id,
                    "<html><body>Cancel Sub Class:<br>That replacement class is not allowed.</body></html>",
                    outbound,
                );
                return;
            }
            flush_live_vitals_to_store(&runtime.store, state, char_id);
            let exp_40 = runtime
                .world_data
                .static_world
                .experience()
                .exp_for_level(SUBCLASS_START_LEVEL as u32)
                .unwrap_or(0) as i64;
            let (hp_40, mp_40, cp_40) = runtime
                .world_data
                .vitals_for(new_class_id as u32, SUBCLASS_START_LEVEL as u32);
            let auto_learn = state.sim.config.general.auto_learn_skills;
            let initial_skills = initial_skills_for_subclass(
                &runtime.world_data,
                new_class_id,
                SUBCLASS_START_LEVEL,
                auto_learn,
            );
            let now_ms = state.wall_clock.now_ms();
            let effects_json = cleared_effects_json_for_session(state, conn_id, now_ms);
            let res = {
                let Ok(mut st) = runtime.store.lock() else {
                    return;
                };
                st.cancel_and_replace_subclass_atomic(
                    char_id,
                    target_slot,
                    new_class_id,
                    SUBCLASS_START_LEVEL,
                    exp_40,
                    hp_40,
                    mp_40,
                    cp_40,
                    &effects_json,
                    &initial_skills,
                )
            };
            match res {
                Ok(was_active) => {
                    if was_active {
                        apply_active_class_refresh(
                            &runtime.world_data,
                            &runtime.store,
                            state,
                            conn_id,
                            char_id,
                            true,
                            true,
                            outbound,
                        );
                    }
                    let cname =
                        super::observer_bridge::class_name(&runtime.world_data, new_class_id);
                    let html = format!(
                        "<html><body>Cancel Sub Class:<br>Sub class slot {target_slot} has been replaced with <font color=\"LEVEL\">{}</font> (Lv {SUBCLASS_START_LEVEL}).</body></html>",
                        html_esc(&cname)
                    );
                    send_npc_html(&mut state.sessions, conn_id, host_obj_id, &html, outbound);
                }
                Err(_) => {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                }
            }
        }
        _ => {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c4_subclass_restrictions_enforce_bans_races_and_groups() {
        // 0th and 1st-class bases are rejected.
        assert!(!is_subclass_allowed(0, &[0], 12));
        assert!(!is_subclass_allowed(0, &[4], 5));
        assert!(!is_subclass_allowed(0, &[], 12));
        // Overlord (115) and Warsmith (118) can HOLD normal subclasses as base, but 51/57 cannot be picked.
        assert!(is_subclass_allowed(3, &[115], 12));
        assert!(is_subclass_allowed(4, &[118], 12));
        // Hard bans: Overlord (51) and Warsmith (57).
        assert!(!is_subclass_allowed(0, &[90], 51));
        assert!(!is_subclass_allowed(0, &[90], 57));
        // 1st-class professions are forbidden as subclass targets.
        assert!(!is_subclass_allowed(0, &[90], 1));
        // Tank mutual exclusion: Phoenix Knight (90 -> Paladin 5) cannot take Paladin, DA, TK, SK.
        assert!(!is_subclass_allowed(0, &[90], 5));
        assert!(!is_subclass_allowed(0, &[90], 6));
        assert!(!is_subclass_allowed(0, &[90], 20));
        assert!(!is_subclass_allowed(0, &[90], 33));
        // Legal Human Phoenix Knight subs: Sorcerer (12), Silver Ranger (24), Bounty Hunter (55).
        assert!(is_subclass_allowed(0, &[90], 12));
        assert!(is_subclass_allowed(0, &[90], 24));
        assert!(is_subclass_allowed(0, &[90], 55));
        // Elf (race 1) cannot take Dark Elf (race 2) and vice versa.
        assert!(!is_subclass_allowed(1, &[99], 40));
        assert!(!is_subclass_allowed(2, &[106], 27));
        // Human with an Elf subclass (24) cannot subsequently add a Dark Elf subclass (40).
        assert!(!is_subclass_allowed(0, &[90, 24], 40));
        // Adding same archer archetype again forbidden (Silver Ranger 24 -> Hawkeye 9).
        assert!(!is_subclass_allowed(0, &[90, 24], 9));
        // Duplicate exact class forbidden.
        assert!(!is_subclass_allowed(0, &[90, 12], 12));
    }

    #[test]
    fn atomic_acquire_and_subclass_persistence_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "l2-subclass-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("test.sqlite");
        let (mut store, _) = WorldStore::open(&db).unwrap();
        store.ensure_account("headless_t", "pw").unwrap();
        let ch = store
            .create_character(crate::persistence::NewCharacterSpec {
                username: "headless_t".to_string(),
                name: "SubTestHero".to_string(),
                class_id: 90,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 1000.0,
                max_hp: 1000.0,
                mp: 500.0,
                max_mp: 500.0,
                cp: 300.0,
                max_cp: 300.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: Vec::new(),
                starter_skills: vec![NewSkillSpec {
                    self_id: 28,
                    name: "Aggression".to_string(),
                    passive: false,
                    level: 10,
                }],
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        store.record_experience(ch.id, 76, 100_000, 1000, true).unwrap();
        store.record_vitals(ch.id, 400.0, 1000.0, 200.0, 500.0, 77.0, true).unwrap();

        // Missing spellbook must roll back SP debit cleanly.
        let book_skill = NewSkillSpec {
            self_id: 70,
            name: "Drain Health".to_string(),
            passive: false,
            level: 1,
        };
        assert_eq!(
            store.acquire_skill_atomic(ch.id, 500, Some(1097), &book_skill),
            Err(crate::persistence::AcquireSkillError::MissingItem)
        );
        assert_eq!(store.character_by_id(ch.id).unwrap().sp, 1000);
        assert!(!store.skills_for_character(ch.id).iter().any(|s| s.0 == 70));

        // Add subclass at Lv76 -> starts Lv40 with empty skills; base skill & injured vitals/CP stay isolated.
        let slot = store
            .add_subclass_atomic(ch.id, 75, 3, 12, 40, 5000, 600.0, 400.0, 200.0, "[]", &[])
            .unwrap();
        assert_eq!(slot, 1);
        assert_eq!(store.active_subclass_index(ch.id), 1);
        let cur = store.character_by_id(ch.id).unwrap();
        assert_eq!((cur.class_id, cur.level, cur.sp), (12, 40, 0));
        assert!(store.skills_for_character(ch.id).is_empty());

        // Switching back to slot 0 restores base class Lv76, SP 1000, Aggression skill, and injured CP 77.0.
        let base = store.switch_subclass_atomic(ch.id, 0, "[]").unwrap();
        assert_eq!((base.class_id, base.level, base.sp), (90, 76, 1000));
        assert_eq!(base.cp, 77.0);
        assert_eq!(base.hp, 400.0);
        assert_eq!(base.mp, 200.0);
        assert!(store.skills_for_character(ch.id).iter().any(|s| s.0 == 28 && s.1 == 10));

        // Lv75 base-switch bypass: while slot 1 is still Lv40, adding slot 2 from Lv76 base MUST fail.
        assert_eq!(
            store.add_subclass_atomic(ch.id, 75, 3, 24, 40, 5000, 600.0, 400.0, 200.0, "[]", &[]),
            Err(SubclassError::LevelTooLow)
        );

        // update_class_and_vitals keeps active character_subclasses row synced atomically.
        store.update_class_and_vitals(ch.id, 5, 900.0, 900.0, 450.0, 450.0).unwrap();
        let synced = store.fetch_subclasses(ch.id);
        assert_eq!(synced.iter().find(|r| r.class_index == 0).unwrap().class_id, 5);

        // Cannot cancel base class slot 0.
        assert_eq!(
            store.cancel_and_replace_subclass_atomic(ch.id, 0, 24, 40, 5000, 600.0, 400.0, 200.0, "[]", &[]),
            Err(SubclassError::InvalidSlot)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_preserves_cur_cp_clamps_vitals_and_blocks_olympiad_queue() {
        let (_temp, runtime) = super::super::admin::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = super::super::admin::tests::spawn_player(
            &runtime,
            &mut state,
            1,
            "headless_cp",
            "SubCpHero",
            90,
            76,
            85_655,
            146_471,
            -3_399,
        );
        // 1. Injured vitals (especially CP < max_cp) survive apply_active_class_refresh(fill_vitals=false).
        {
            let mut st = runtime.store.lock().unwrap();
            let ch0 = st.character_by_id(p1).unwrap();
            st.record_vitals(p1, 100.0, ch0.max_hp, 50.0, ch0.max_mp, 12.0, true).unwrap();
        }
        let mut out = Vec::new();
        assert!(apply_active_class_refresh(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            p1,
            false,
            false,
            &mut out,
        ));
        let persisted = runtime.store.lock().unwrap().character_by_id(p1).unwrap();
        assert_eq!(persisted.cp, 12.0, "record_vitals must persist cur_cp, not max_cp");
        assert!(persisted.cp < persisted.max_cp);
        assert_eq!(persisted.hp, 100.0);
        assert_eq!(persisted.mp, 50.0);
        let _ = state.hot_world.set_vitals(p1 as u32, 100.0, 9999.0, 50.0, 9999.0, 12.0, 9999.0);
        // 2. Over-max DB vitals (e.g., from cleared buffs) are clamped in both DB and rebuilt UserInfo.
        {
            let mut st = runtime.store.lock().unwrap();
            st.record_vitals(p1, 99_999.0, 99_999.0, 99_999.0, 99_999.0, 99_999.0, true).unwrap();
        }
        let mut out2 = Vec::new();
        assert!(apply_active_class_refresh(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            p1,
            false,
            false,
            &mut out2,
        ));
        let clamped = runtime.store.lock().unwrap().character_by_id(p1).unwrap();
        assert!(clamped.hp <= clamped.max_hp && clamped.hp < 99_999.0);
        assert!(clamped.mp <= clamped.max_mp && clamped.mp < 99_999.0);
        assert!(clamped.cp < 99_999.0);
        let ui_pkt = out2
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(1, bytes) if bytes.len() > 2 && bytes[2] == 0x04 => Some(&bytes[2..]),
                _ => None,
            })
            .next()
            .expect("UserInfo packet emitted");
        let mut r = l2_c4_protocol::wire::PacketReader::new(ui_pkt);
        assert_eq!(r.opcode(), Some(0x04));
        for _ in 0..5 { let _ = r.read_d().unwrap(); } // x, y, z, boat, object_id
        let _ = r.read_s().unwrap(); // name
        for _ in 0..11 { let _ = r.read_d().unwrap(); } // race..men (incl. level+exp)
        let max_hp = r.read_d().unwrap();
        let hp = r.read_d().unwrap();
        let max_mp = r.read_d().unwrap();
        let mp = r.read_d().unwrap();
        assert!(hp <= max_hp && hp < 99_999, "UserInfo hp={hp} max_hp={max_hp} not clamped");
        assert!(mp <= max_mp && mp < 99_999, "UserInfo mp={mp} max_mp={max_mp} not clamped");

        // 3. Olympiad queue blocks subclass operations.
        assert!(is_busy_for_subclass(&state, 1, p1).is_none());
        state.sim.olympiad.non_classed_queue.push(p1);
        assert!(
            is_busy_for_subclass(&state, 1, p1).is_some_and(|m| m.contains("Olympiad")),
            "Olympiad-queued player must be blocked from subclass management"
        );
    }

    #[test]
    fn apply_active_class_refresh_clears_party_spelled_for_party_mates() {
        let (_dir, runtime) = super::super::clan::tests::setup_clan_runtime("subclass-spelled");
        let mut state = runtime.state.lock().unwrap();
        let p1 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 1, "headless-account-1", "HeadlessSubA", 75,
        );
        let p2 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 2, "headless-account-2", "HeadlessSubB", 75,
        );
        let now_ms = state.wall_clock.now_ms();
        let pid = state
            .sim
            .parties
            .insert_test_party(p1, 0, &[(p1, "HeadlessSubA"), (p2, "HeadlessSubB")]);
        state.sessions.get_mut(&1).unwrap().party_id = Some(pid);
        state.sessions.get_mut(&2).unwrap().party_id = Some(pid);
        state.sessions.get_mut(&1).unwrap().effects.push(super::super::effects::ActiveEffect {
            key: "buff_1040".to_string(),
            id: 1040,
            level: 3,
            name: "Shield".to_string(),
            kind: l2_hot_combat_core::EffectKind::Buff,
            category: "buff".to_string(),
            stack_family: None,
            stack_order: 3.0,
            dispellable: true,
            toggle: false,
            stats: Vec::new(),
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: p1 as u32,
            source_playable: false,
            expires_at_ms: Some(now_ms + 60_000),
            sequence: 1,
        });
        let mut out = Vec::new();
        assert!(apply_active_class_refresh(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            p1,
            false,
            false,
            &mut out,
        ));
        let spelled_for_mate: Vec<(i32, i32, i32)> = out
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(2, f) if f.len() >= 15 && f[2] == 0xee => Some((
                    i32::from_le_bytes([f[3], f[4], f[5], f[6]]),
                    i32::from_le_bytes([f[7], f[8], f[9], f[10]]),
                    i32::from_le_bytes([f[11], f[12], f[13], f[14]]),
                )),
                _ => None,
            })
            .collect();
        assert_eq!(spelled_for_mate, vec![(0, p1 as i32, 0)]);
        assert!(
            !out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0xee)),
            "PartySpelled must not echo back to switcher p1"
        );
    }

    #[test]
    fn apply_active_class_refresh_clears_cubics_and_saved_cubics() {
        let (_dir, runtime) = super::super::clan::tests::setup_clan_runtime("subclass-cubics");
        let mut state = runtime.state.lock().unwrap();
        let p1 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 1, "headless-account-1", "HeadlessSubCub", 75,
        );
        let now_ms = state.wall_clock.now_ms();
        {
            let session = state.sessions.get_mut(&1).unwrap();
            session.cubics.push(super::super::summon::ActiveCubic {
                cubic_id: 1,
                skill_id: 67,
                skill_level: 1,
                power: 50.0,
                m_atk: 100.0,
                activation_time_ms: 10_000,
                activation_chance: 50,
                save_on_exit: true,
                expires_at_ms: now_ms + 60_000,
                next_action_ms: now_ms + 10_000,
                seq: 1,
            });
            if let Some(actor) = session.actor.as_mut() {
                actor.cubics.push(1);
            }
        }
        state.npc_world.saved_cubics.insert(
            p1,
            vec![super::super::summon::PersistedCubic {
                cubic_id: 1,
                skill_id: 67,
                skill_level: 1,
                power: 50.0,
                m_atk: 100.0,
                activation_time_ms: 10_000,
                activation_chance: 50,
                save_on_exit: true,
                remaining_ms: 60_000,
            }],
        );
        runtime
            .store
            .lock()
            .unwrap()
            .save_character_saved_cubics(p1, r#"[{"cubic_id":1}]"#)
            .unwrap();

        let mut out = Vec::new();
        assert!(apply_active_class_refresh(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            p1,
            false,
            false,
            &mut out,
        ));
        let session = state.sessions.get(&1).unwrap();
        assert!(session.cubics.is_empty(), "session.cubics must be cleared on class refresh");
        assert!(
            session.actor.as_ref().is_none_or(|a| a.cubics.is_empty()),
            "actor.cubics must be cleared on class refresh"
        );
        assert!(
            !state.npc_world.saved_cubics.contains_key(&p1),
            "in-memory saved_cubics must be cleared on class refresh"
        );
        assert_eq!(
            runtime.store.lock().unwrap().take_character_saved_cubics(p1).unwrap(),
            None,
            "SQLite character_saved_cubics must be cleared on class refresh"
        );
        let ui_pkt = out
            .iter()
            .find_map(|cmd| match cmd {
                OutboundCmd::Send(1, f) if f.len() > 2 && f[2] == 0x04 => Some(&f[2..]),
                _ => None,
            })
            .expect("UserInfo(0x04) must be emitted after class refresh");
        let mut r = l2_c4_protocol::wire::PacketReader::new(ui_pkt);
        assert_eq!(r.opcode(), Some(0x04));
        for _ in 0..5 { let _ = r.read_d().unwrap(); } // x, y, z, boat_id, actor_id
        let _ = r.read_s().unwrap(); // name
        for _ in 0..71 { let _ = r.read_d().unwrap(); } // race..flying_walk
        for _ in 0..4 { let _ = r.read_f().unwrap(); } // move_mult..size
        for _ in 0..4 { let _ = r.read_d().unwrap(); } // hair..is_gm
        let _ = r.read_s().unwrap(); // title
        for _ in 0..5 { let _ = r.read_d().unwrap(); } // clan_id..relation
        for _ in 0..3 { let _ = r.read_c().unwrap(); } // mount_type, private_store_type, is_crafter
        for _ in 0..2 { let _ = r.read_d().unwrap(); } // pk, pvp
        let cubic_count = r.read_h().unwrap();
        assert_eq!(cubic_count, 0, "UserInfo must report zero cubics after class refresh");
    }

    #[test]
    fn q235_mimirs_elixir_gates_subclass_add_and_menu() {
        let (_temp, runtime) = super::super::admin::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = super::super::admin::tests::spawn_player(
            &runtime,
            &mut state,
            1,
            "headless_q235",
            "SubQ235Hero",
            90,
            76,
            85_655,
            146_471,
            -3_399,
        );
        // Spawn a nearby Grand Master (7109 = Hannavalt) and set active_npc_talk so nearby_subclass_master succeeds.
        let gm_obj = super::super::teleport::tests::spawn_npc_in_world(
            &runtime.world_data,
            &mut state,
            7109,
            85_655,
            146_471,
            -3_399,
        );
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7109,
            object_id: gm_obj,
            name: "Hannavalt".to_string(),
            title: "Grand Master".to_string(),
        });
        let extract_html = |cmds: &[OutboundCmd]| -> String {
            cmds.iter()
                .find_map(|cmd| match cmd {
                    OutboundCmd::Send(1, f) if f.len() > 2 && f[2] == 0x0f => {
                        let mut r = l2_c4_protocol::wire::PacketReader::new(&f[2..]);
                        let _ = r.read_d().unwrap(); // npc obj id
                        r.read_s().ok()
                    }
                    _ => None,
                })
                .unwrap_or_default()
        };

        // Negative control 1: no Q235 row -> both add-menu and add refused.
        let mut out_menu_no = Vec::new();
        handle_bypass_subclass(&runtime, &mut state, 1, &["subclass", "add-menu"], &mut out_menu_no);
        assert!(extract_html(&out_menu_no).contains("Mimir's Elixir"));
        let mut out_add_no = Vec::new();
        handle_bypass_subclass(&runtime, &mut state, 1, &["subclass", "add", "12"], &mut out_add_no);
        assert!(extract_html(&out_add_no).contains("Mimir's Elixir"));
        assert!(runtime.store.lock().unwrap().fetch_subclasses(p1).is_empty());

        // Negative control 2: Q235 only started (not completed) -> still refused.
        let started_outcome = {
            let mut st = runtime.store.lock().unwrap();
            let empty_vars = std::collections::BTreeMap::new();
            let mut started_vars = std::collections::BTreeMap::new();
            started_vars.insert("cond".to_string(), "1".to_string());
            st.apply_quest_step(
                p1,
                MIMIRS_ELIXIR_QUEST_ID,
                "created",
                &empty_vars,
                "started",
                &started_vars,
                &[],
                &[],
                0,
                0,
                None,
                78,
            )
            .unwrap()
        };
        let mut out_menu_started = Vec::new();
        handle_bypass_subclass(&runtime, &mut state, 1, &["subclass", "add-menu"], &mut out_menu_started);
        assert!(extract_html(&out_menu_started).contains("Mimir's Elixir"));
        let mut out_add_started = Vec::new();
        handle_bypass_subclass(&runtime, &mut state, 1, &["subclass", "add", "12"], &mut out_add_started);
        assert!(extract_html(&out_add_started).contains("Mimir's Elixir"));
        assert!(runtime.store.lock().unwrap().fetch_subclasses(p1).is_empty());

        // Positive control: Q235 completed -> add-menu lists candidates and add succeeds.
        {
            let mut st = runtime.store.lock().unwrap();
            let empty_vars = std::collections::BTreeMap::new();
            st.apply_quest_step(
                p1,
                MIMIRS_ELIXIR_QUEST_ID,
                "started",
                &started_outcome.variables,
                "completed",
                &empty_vars,
                &[],
                &[],
                0,
                0,
                None,
                78,
            )
            .unwrap();
        }
        let mut out_menu_ok = Vec::new();
        handle_bypass_subclass(&runtime, &mut state, 1, &["subclass", "add-menu"], &mut out_menu_ok);
        assert!(extract_html(&out_menu_ok).contains("bypass -h subclass add 12"));
        let mut out_add_ok = Vec::new();
        handle_bypass_subclass(&runtime, &mut state, 1, &["subclass", "add", "12"], &mut out_add_ok);
        let html_ok = extract_html(&out_add_ok);
        assert!(html_ok.contains("slot 1"), "expected subclass add success, got: {html_ok}");
        assert_eq!(runtime.store.lock().unwrap().fetch_subclasses(p1).len(), 2);
    }
}
