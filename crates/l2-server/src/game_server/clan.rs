//! Player clan lifecycle (create / invite / join / leave / dissolve) and party invites.

use l2_c4_protocol::ex_responses::{encode_ex_pledge_crest, encode_ex_pledge_crest_missing};
use l2_c4_protocol::game_requests::{SetPledgeCrestOutcome, SetPledgeEmblemOutcome};
use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_ally_crest, encode_ask_join_ally, encode_ask_join_pledge,
    encode_console_text, encode_join_pledge, encode_manage_pledge_power, encode_pledge_crest,
    encode_pledge_info, encode_pledge_show_member_list_delete,
    encode_pledge_show_member_list_delete_all, ConsoleParam,
};
use l2_c4_protocol::s2c_world_responses::{
    encode_alliance_info, encode_alliance_info_empty, encode_nickname_changed,
    encode_pledge_status_changed, AllianceClanEntry, AllianceInfo,
};
use l2_c4_protocol::social_responses::{
    encode_pledge_show_info_update, encode_pledge_show_member_list_add,
    encode_pledge_show_member_list_all, encode_pledge_show_member_list_update,
    PLEDGE_ALL_HEADER_INTS,
};
use l2_clan_core::bmp_to_dxt1_dds;

use crate::persistence::{ClanRecord, WorldStore};

use super::*;
use super::items::refresh_actor_equipment_and_stats;

use l2_clan_core::clan_rules_ext::{
    c4_war_declaration_with_privilege, clan_war_expired, WarClanRef, C4_WAR_TIMEOUT_MS,
};
use l2_clan_core::lifecycle::{
    alliance_oust_penalty_expiry, check_clan_cancel_dissolve, check_clan_creation, check_clan_exit, check_clan_invite,
    check_clan_invite_acceptance, check_clan_leader_transfer, check_clan_level_up, check_set_clan_crest,
    check_set_clan_privileges, check_set_clan_title, clan_join_cooldown,
    clan_level_requirement, clan_oust_penalty_expiry, evaluate_alliance_cooldowns,
    evaluate_alliance_formation, evaluate_alliance_identity, evaluate_clan_dissolve,
    ALLIANCE_IDENTITY_FIELDS, CLAN_JOIN_COOLDOWN_MS, CLAN_MAX_LEVEL, CLAN_PRIV_CL_CLAN_WAR,
    MAX_ALLIANCE_CLANS, MAX_CLAN_CREST_BYTES,
};

fn actor_info(state: &WorldState, conn_id: u64) -> Option<(i64, String, i32, i64, i32)> {
    let session = state.sessions.get(&conn_id)?;
    let actor = session.actor.as_ref()?;
    Some((
        actor.char_id,
        actor.name.clone(),
        actor.level,
        actor.clan_id,
        actor.clan_privileges,
    ))
}

const CHAT_SYSTEM: i32 = 10;

fn speak_to(state: &mut WorldState, conn_id: u64, actor_id: i64, name: &str, text: &str, outbound: &mut Vec<OutboundCmd>) {
    let pkt = encode_speak(actor_id as i32, CHAT_ALL, name, text);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

fn system_to(state: &mut WorldState, conn_id: u64, actor_id: i64, name: &str, text: &str, outbound: &mut Vec<OutboundCmd>) {
    let pkt = encode_speak(actor_id as i32, CHAT_SYSTEM, name, text);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

fn clan_html(state: &mut WorldState, conn_id: u64, body: &str, outbound: &mut Vec<OutboundCmd>) {
    let npc_obj = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.active_npc_talk.as_ref().map(|t| t.object_id))
        .unwrap_or(0);
    let html = format!("<html><body>Clan Manager:<br>{body}</body></html>");
    super::npc_dialog::send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
}

pub(super) fn build_pledge_info_packet(store: &WorldStore, state: &WorldState, clan: &ClanRecord, _now_ms: u64) -> Vec<u8> {
    let leader_level = store
        .character_by_id(clan.leader_id)
        .map(|c| c.level)
        .unwrap_or(0);
    let dissolving = if clan.dissolving_expiry_time > 0 {
        3
    } else {
        0
    };
    encode_pledge_show_info_update(
        clan.id as i32,
        clan.crest_id,
        clan.level,
        super::siege::castle_owner_id_for_clan(state, clan.id),
        super::clan_hall::clan_hall_id_for_clan(store, clan.id),
        leader_level,
        dissolving,
        clan.ally_id as i32,
        &clan.ally_name,
        clan.ally_crest_id,
    )
}

pub(super) fn build_pledge_member_list_all_packet(
    store: &WorldStore,
    state: &WorldState,
    clan: &ClanRecord,
    active_char_id: i64,
    active_level: i32,
) -> Vec<u8> {
    let members = store.fetch_clan_members(clan.id);
    let visible: Vec<_> = members
        .iter()
        .filter(|m| m.id != active_char_id)
        .collect();
    let leader = members.iter().find(|m| m.id == clan.leader_id);
    let header = [
        clan.id as i32,
        clan.crest_id,
        clan.level,
        super::siege::castle_owner_id_for_clan(state, clan.id),
        super::clan_hall::clan_hall_id_for_clan(store, clan.id),
        active_level,
        0,
        clan.ally_id as i32,
        clan.ally_crest_id,
    ];
    let names: Vec<&str> = visible.iter().map(|m| m.name.as_str()).collect();
    let mut ints: Vec<i32> = Vec::with_capacity(visible.len() * 3);
    for m in &visible {
        let online = if state.char_to_conn.contains_key(&m.id) {
            m.id as i32
        } else {
            0
        };
        ints.push(m.level);
        ints.push(m.class_id);
        ints.push(online);
    }
    let leader_name = leader
        .map(|m| m.name.as_str())
        .unwrap_or("")
        .to_string();
    encode_pledge_show_member_list_all(
        &header,
        &clan.name,
        &leader_name,
        &clan.ally_name,
        &names,
        &ints,
    )
}

/// Builds the C4 login clan window pair for a clan member: `PledgeShowInfoUpdate`
/// followed by `PledgeShowMemberListAll`.
pub(super) fn build_clan_login_packets(
    store: &WorldStore,
    state: &WorldState,
    clan_id: i64,
    char_id: i64,
    char_level: i32,
    now_ms: u64,
) -> Option<(Vec<u8>, Vec<u8>)> {
    if clan_id == 0 {
        return None;
    }
    let clan = store.clan_by_id(clan_id)?;
    Some((
        build_pledge_info_packet(store, state, &clan, now_ms),
        build_pledge_member_list_all_packet(store, state, &clan, char_id, char_level),
    ))
}

pub(super) fn clan_war_relation_for_viewer(
    state: &WorldState,
    viewer_clan_id: i64,
    target_clan_id: i64,
) -> (i32, bool) {
    let (out_war, in_war) = super::death::clan_war_between(state, viewer_clan_id, target_clan_id);
    let (bits, attackable, _) = l2_clan_core::lifecycle::clan_war_relation_bits(out_war, in_war);
    (bits as i32, attackable)
}

fn refresh_clan_war_relations(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    clan_a: i64,
    clan_b: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    #[cfg(feature = "bots")]
    {
        state.sim.living.project_wars(&state.sim.player_clan_wars);
        super::bots::bot_visibility::refresh_bot_war_relations(state,clan_a,clan_b,outbound);
    }
    let leaders: HashMap<i64, i64> = store
        .lock()
        .ok()
        .map(|st| {
            [clan_a, clan_b]
                .into_iter()
                .filter_map(|cid| st.clan_by_id(cid).map(|c| (cid, c.leader_id)))
                .collect()
        })
        .unwrap_or_default();
    let targets: Vec<(u64, i64, Option<i64>)> = state
        .sessions
        .iter()
        .filter_map(|(&cid, s)| {
            let a = s.actor.as_ref()?;
            if a.clan_id == clan_a || a.clan_id == clan_b {
                Some((cid, a.clan_id, leaders.get(&a.clan_id).copied()))
            } else {
                None
            }
        })
        .collect();
    for (target_conn, target_clan, leader_id) in targets {
        broadcast_relation_changed_for(state, target_conn, target_clan, leader_id, outbound);
    }
}

/// C4 `RelationChanged` relation bitmask for a target actor: `0` when clanless,
/// otherwise `0x40` (clan member) plus `0x80` when the target leads the clan.
pub(super) fn relation_mask_for_target(
    target_clan_id: i64,
    target_char_id: i64,
    clan_leader_id: i64,
) -> i32 {
    l2_c4_rules_core::pvp::compute_relation_mask(l2_c4_rules_core::pvp::RelationMaskInput {
        clan: target_clan_id != 0,
        clan_leader: target_clan_id != 0 && clan_leader_id == target_char_id,
        ..Default::default()
    })
    .mask as i32
}

/// Turns a stored `clan_crests` payload into the client-wire crest bytes.
/// Player uploads are already DDS and stay byte-exact; legacy autonomous crest
/// rows may be 8-bit BMP assets that the C4 client cannot decode directly, so
/// they are converted to a compact DXT1 DDS payload on read (matching the
/// reference `bmpToDxt1Dds` passthrough behaviour for non-BMP data).
pub(super) fn client_crest_data(data: &[u8]) -> Vec<u8> {
    bmp_to_dxt1_dds(data).unwrap_or_else(|| data.to_vec())
}

fn send_pledge_refresh(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    clan: &ClanRecord,
    send_all: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let now_ms = state.epoch_now_ms() as u64;
    let (char_id, level) = match state.sessions.get(&conn_id).and_then(|s| s.actor.as_ref()) {
        Some(a) => (a.char_id, a.level),
        None => return,
    };
    let info = {
        let Ok(store) = runtime.store.lock() else {
            return;
        };
        build_pledge_info_packet(&store, state, clan, now_ms)
    };
    queue_send(&mut state.sessions, conn_id, &info, outbound);
    if send_all {
        let all = {
            let Ok(store) = runtime.store.lock() else {
                return;
            };
            build_pledge_member_list_all_packet(&store, state, clan, char_id, level)
        };
        queue_send(&mut state.sessions, conn_id, &all, outbound);
    }
}

fn online_clan_conns(state: &WorldState, clan_id: i64) -> Vec<u64> {
    state
        .sessions
        .iter()
        .filter_map(|(&cid, s)| {
            let a = s.actor.as_ref()?;
            if a.clan_id == clan_id {
                Some(cid)
            } else {
                None
            }
        })
        .collect()
}

fn broadcast_pledge_status_changed_for_clan(
    state: &mut WorldState,
    clan: &ClanRecord,
    outbound: &mut Vec<OutboundCmd>,
) {
    let conns = online_clan_conns(state, clan.id);
    for cid in conns {
        let Some(actor_id) = state
            .sessions
            .get(&cid)
            .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
        else {
            continue;
        };
        let pkt = encode_pledge_status_changed(
            actor_id as i32,
            clan.id as i32,
            clan.crest_id,
            clan.ally_id as i32,
            clan.ally_crest_id,
            clan.crest_large_id,
        );
        broadcast_to_player_and_viewers(state, cid, &pkt, outbound);
    }
}

fn broadcast_pledge_member_list_update(
    state: &mut WorldState,
    clan_id: i64,
    member_name: &str,
    member_level: i32,
    member_class_id: i32,
    online_object_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let pkt = encode_pledge_show_member_list_update(
        member_name,
        member_level,
        member_class_id,
        online_object_id,
    );
    for cid in online_clan_conns(state, clan_id) {
        queue_send(&mut state.sessions, cid, &pkt, outbound);
    }
}

pub(super) fn handle_bypass_clan(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(action) = parts.get(1).copied() else {
        return;
    };
    match action {
        "create" => {
            let name = parts.get(2..).map(|rest| rest.join(" ")).unwrap_or_default();
            create_clan(runtime, state, conn_id, &name, outbound);
        }
        "dissolve" => dissolve_clan(runtime, state, conn_id, outbound),
        "cancel-dissolve" => cancel_dissolve_clan(runtime, state, conn_id, outbound),
        "level-up" => level_up_clan(runtime, state, conn_id, outbound),
        "transfer-leader" => {
            let name = parts.get(2..).map(|rest| rest.join(" ")).unwrap_or_default();
            transfer_clan_leader(runtime, state, conn_id, &name, outbound);
        }
        "menu" => clan_html(
            state,
            conn_id,
            "<a action=\"bypass -h clan create-form\">Create Clan</a><br>\
             <a action=\"bypass -h clan members\">Clan Members</a><br>\
             <a action=\"bypass -h clan level-info\">Increase Clan Level</a><br>\
             <a action=\"bypass -h clan transfer-leader-form\">Transfer Clan Leadership</a><br>\
             <a action=\"bypass -h clan dissolve-confirm\">Dissolve Clan</a><br>\
             <a action=\"bypass -h clan cancel-dissolve\">Cancel Dissolution</a><br>\
             <a action=\"bypass -h clan ally-menu\">Alliance</a>",
            outbound,
        ),
        "transfer-leader-form" => clan_html(
            state,
            conn_id,
            "Transfer Clan Leadership:<br>Enter member name:<br>\
             <edit var=\"newleader\" width=160 height=16 length=16><br>\
             <button value=\"Transfer\" action=\"bypass -h clan transfer-leader $newleader\" width=75 height=21 back=\"L2UI_ch3.Btn1_normalOn\" fore=\"L2UI_ch3.Btn1_normal\"><br>\
             <a action=\"bypass -h clan menu\">Back</a>",
            outbound,
        ),
        "create-form" => clan_html(
            state,
            conn_id,
            "Create Clan:<br>Enter Clan Name:<br>\
             <edit var=\"name\" width=160 height=16 length=16><br>\
             <button value=\"Create\" action=\"bypass -h clan create $name\" width=75 height=21 back=\"L2UI_ch3.Btn1_normalOn\" fore=\"L2UI_ch3.Btn1_normal\"><br>\
             <a action=\"bypass -h clan menu\">Back</a>",
            outbound,
        ),
        "dissolve-confirm" => clan_html(
            state,
            conn_id,
            "Dissolve this clan?<br>\
             Dissolution takes 7 days and starts a 10-day clan creation cooldown.<br>\
             <a action=\"bypass -h clan dissolve\">Dissolve</a> | \
             <a action=\"bypass -h clan menu\">Cancel</a>",
            outbound,
        ),
        "members" => show_clan_members(runtime, state, conn_id, outbound),
        "level-info" => clan_level_info(runtime, state, conn_id, outbound),
        "ally-menu" => clan_html(
            state,
            conn_id,
            "<a action=\"bypass -h clan ally-create-form\">Create Alliance</a><br>\
             <a action=\"bypass -h clan ally-info\">Alliance Info</a><br>\
             <a action=\"bypass -h clan ally-invite-form\">Invite Clan to Alliance</a><br>\
             <a action=\"bypass -h clan ally-oust-form\">Oust Clan from Alliance</a><br>\
             <a action=\"bypass -h clan ally-leave\">Leave Alliance</a><br>\
             <a action=\"bypass -h clan ally-crest clear\">Remove Alliance Crest</a><br>\
             <a action=\"bypass -h clan ally-dismiss\">Dismiss Alliance</a><br>\
             <a action=\"bypass -h clan menu\">Back</a>",
            outbound,
        ),
        "ally-create-form" => clan_html(
            state,
            conn_id,
            "Create Alliance:<br>Enter Alliance Name:<br>\
             <edit var=\"allyname\" width=160 height=16 length=16><br>\
             <button value=\"Create\" action=\"bypass -h clan ally-create $allyname\" width=75 height=21 back=\"L2UI_ch3.Btn1_normalOn\" fore=\"L2UI_ch3.Btn1_normal\"><br>\
             <a action=\"bypass -h clan ally-menu\">Back</a>",
            outbound,
        ),
        "ally-create" => {
            let name = parts.get(2..).map(|rest| rest.join(" ")).unwrap_or_default();
            create_alliance(runtime, state, conn_id, &name, outbound);
        }
        "ally-invite-form" => clan_html(
            state,
            conn_id,
            "Invite Clan to Alliance:<br>Enter target clan leader name:<br>\
             <edit var=\"allytarget\" width=160 height=16 length=16><br>\
             <button value=\"Invite\" action=\"bypass -h clan ally-invite $allytarget\" width=75 height=21 back=\"L2UI_ch3.Btn1_normalOn\" fore=\"L2UI_ch3.Btn1_normal\"><br>\
             <a action=\"bypass -h clan ally-menu\">Back</a>",
            outbound,
        ),
        "ally-invite" => {
            let target = parts.get(2..).map(|rest| rest.join(" ")).unwrap_or_default();
            invite_clan_to_alliance(runtime, state, conn_id, &target, outbound);
        }
        "ally-accept" => answer_alliance_invite(runtime, state, conn_id, 1, outbound),
        "ally-decline" => answer_alliance_invite(runtime, state, conn_id, 0, outbound),
        "ally-oust-form" => clan_html(
            state,
            conn_id,
            "Oust Clan from Alliance:<br>Enter clan name:<br>\
             <edit var=\"allyclan\" width=160 height=16 length=16><br>\
             <button value=\"Oust\" action=\"bypass -h clan ally-oust $allyclan\" width=75 height=21 back=\"L2UI_ch3.Btn1_normalOn\" fore=\"L2UI_ch3.Btn1_normal\"><br>\
             <a action=\"bypass -h clan ally-menu\">Back</a>",
            outbound,
        ),
        "ally-oust" => {
            let target_clan = parts.get(2..).map(|rest| rest.join(" ")).unwrap_or_default();
            oust_alliance_clan(runtime, state, conn_id, &target_clan, outbound);
        }
        "ally-leave" => leave_alliance(runtime, state, conn_id, outbound),
        "ally-dismiss" => dismiss_alliance(runtime, state, conn_id, outbound),
        "ally-info" => show_alliance_info(runtime, state, conn_id, outbound),
        "ally-crest" => {
            let action_or_hex = parts.get(2..).map(|rest| rest.join(" ")).unwrap_or_default();
            set_alliance_crest(runtime, state, conn_id, &action_or_hex, outbound);
        }
        _ => {}
    }
}

fn cooldown_remaining_label(expiry_ms: i64, now_ms: i64) -> String {
    let removed_at = expiry_ms.saturating_sub(CLAN_JOIN_COOLDOWN_MS);
    clan_join_cooldown(removed_at, now_ms)
        .remaining_text
        .unwrap_or_else(|| "a short while".to_string())
}

fn show_clan_members(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((_, _, _, clan_id, _)) = actor_info(state, conn_id) else {
        return;
    };
    if clan_id == 0 {
        clan_html(state, conn_id, "No clan.", outbound);
        return;
    }
    let body = {
        let Ok(store) = runtime.store.lock() else {
            return;
        };
        let Some(clan) = store.clan_by_id(clan_id) else {
            drop(store);
            clan_html(state, conn_id, "No clan.", outbound);
            return;
        };
        let members = store.fetch_clan_members(clan.id);
        let online_count = members
            .iter()
            .filter(|m| state.char_to_conn.contains_key(&m.id))
            .count();
        let max_members = l2_clan_core::rules::member_limit(f64::from(clan.level));
        let mut lines = String::with_capacity(128 + members.len() * 64);
        lines.push_str(&format!(
            "Clan Members: <font color=\"LEVEL\">{}</font> (Lv{}, {}/{} members, {} online)<br>",
            super::npc_dialog::html_esc(&clan.name),
            clan.level,
            members.len(),
            max_members,
            online_count,
        ));
        for m in &members {
            let class_name = super::observer_bridge::class_name(&runtime.world_data, m.class_id);
            let status = if state.char_to_conn.contains_key(&m.id) {
                "<font color=\"00FF00\">Online</font>"
            } else {
                "<font color=\"808080\">Offline</font>"
            };
            let leader_tag = if m.id == clan.leader_id {
                " [Leader]"
            } else {
                ""
            };
            lines.push_str(&format!(
                "{}{} (Lv{} {}) - {}<br1>",
                super::npc_dialog::html_esc(&m.name),
                leader_tag,
                m.level,
                super::npc_dialog::html_esc(&class_name),
                status,
            ));
        }
        lines.push_str("<br><a action=\"bypass -h clan menu\">Back</a>");
        lines
    };
    clan_html(state, conn_id, &body, outbound);
}

fn clan_level_info(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((_, _, _, clan_id, _)) = actor_info(state, conn_id) else {
        return;
    };
    if clan_id == 0 {
        clan_html(state, conn_id, "No clan.", outbound);
        return;
    }
    let clan = {
        let Ok(store) = runtime.store.lock() else {
            return;
        };
        store.clan_by_id(clan_id)
    };
    let Some(clan) = clan else {
        clan_html(state, conn_id, "No clan.", outbound);
        return;
    };
    let Some(req) = clan_level_requirement(clan.level) else {
        clan_html(
            state,
            conn_id,
            &format!("Clan is already at maximum level ({CLAN_MAX_LEVEL})."),
            outbound,
        );
        return;
    };
    let proof = match req.item_id {
        Some(item_id) => {
            let name = runtime
                .world_data
                .item_wire
                .get(&item_id)
                .map(|w| w.name.as_str())
                .unwrap_or("Proof Item");
            format!("<br>Proof Item: <font color=\"LEVEL\">{name}</font>")
        }
        None => String::new(),
    };
    let body = format!(
        "Clan Level: <font color=\"LEVEL\">{}</font> -&gt; <font color=\"LEVEL\">{}</font><br>\
         SP: {}<br>Adena: {}{}<br><br>\
         <a action=\"bypass -h clan level-up\">Increase Clan Level</a>",
        clan.level, req.next_level, req.sp, req.adena, proof
    );
    clan_html(state, conn_id, &body, outbound);
}

pub(super) const CLAN_SIEGE_LEADER_SKILLS: [(i32, &str); 2] = [
    (l2_siege_core::rules::SEAL, "Seal of Ruler"),
    (l2_siege_core::rules::HEADQUARTERS, "Build Headquarters"),
];

/// Grants or revokes C4 Lv4+ clan-leader siege skills (246 Seal of Ruler, 247 Build HQ)
/// in SQLite and `session.known_skills`, optionally sending a refreshed `SkillsList` (0x58).
pub(super) fn sync_clan_leader_siege_skills(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    is_lv4_leader: bool,
    send_list: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(char_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
    else {
        return;
    };
    let skills_refresh = {
        let Ok(mut st) = store.lock() else {
            return;
        };
        if is_lv4_leader {
            let specs: Vec<crate::persistence::NewSkillSpec> = CLAN_SIEGE_LEADER_SKILLS
                .iter()
                .map(|&(self_id, name)| crate::persistence::NewSkillSpec {
                    self_id: self_id as u32,
                    name: name.to_string(),
                    passive: false,
                    level: 1,
                })
                .collect();
            if let Err(err) = st.upsert_skills(char_id, &specs) {
                eprintln!("l2-server: failed to grant siege leader skills to char {char_id}: {err}");
                return;
            }
        } else {
            let ids: [i32; 2] = [
                CLAN_SIEGE_LEADER_SKILLS[0].0,
                CLAN_SIEGE_LEADER_SKILLS[1].0,
            ];
            if let Err(err) = st.delete_skills(char_id, &ids) {
                eprintln!("l2-server: failed to revoke siege leader skills from char {char_id}: {err}");
                return;
            }
        }
        if send_list {
            let learned = st.skills_for_character(char_id);
            let armor_set_ids = st
                .character_by_id(char_id)
                .map(|c| super::skills_list::armor_set_skill_ids_for_items(&c.items))
                .unwrap_or_default();
            Some(super::skills_list::build_skills_list_packet(
                &learned,
                &armor_set_ids,
            ))
        } else {
            None
        }
    };
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        for &(self_id, _) in &CLAN_SIEGE_LEADER_SKILLS {
            if is_lv4_leader {
                session.known_skills.insert(self_id, (1, false));
            } else {
                session.known_skills.remove(&self_id);
            }
        }
    }
    if let Some(pkt) = skills_refresh {
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
}

fn level_up_clan(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, char_name, clan_id, dead, busy)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        let dead = state
            .hot_world
            .get_entity(actor.char_id as u32)
            .is_none_or(|snap| (snap.flags & FLAG_ALIVE) == 0);
        let busy = s.combat.is_active()
            || actor.private_store_type != 0
            || s.active_trade.is_some()
            || s.active_merchant_trade.is_some()
            || s.active_enchant_item.is_some();
        Some((actor.char_id, actor.name.clone(), actor.clan_id, dead, busy))
    }) else {
        return;
    };
    if dead || busy {
        clan_html(
            state,
            conn_id,
            "You cannot increase the clan level while dead, in combat, trading, or busy.",
            outbound,
        );
        return;
    }
    if super::teleport::has_nearby_talk_npc(state, conn_id).is_none() {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    if clan_id == 0 {
        clan_html(state, conn_id, "No clan.", outbound);
        return;
    }
    let now_ms = state.epoch_now_ms();
    let result: Result<(ClanRecord, i32), &'static str> = {
        let Ok(mut store) = runtime.store.lock() else {
            return;
        };
        let Some(clan) = store.clan_by_id(clan_id) else {
            drop(store);
            clan_html(state, conn_id, "No clan.", outbound);
            return;
        };
        let Some(ch) = store.character_by_id(char_id) else {
            return;
        };
        let adena: i64 = ch
            .items
            .iter()
            .filter(|it| it.self_id == l2_world_data::ADENA_ITEM_ID && it.amount > 0)
            .fold(0i64, |acc, it| acc.saturating_add(it.amount));
        let proof_item_id = clan_level_requirement(clan.level)
            .and_then(|req| req.item_id)
            .filter(|&pid| {
                ch.items
                    .iter()
                    .any(|it| it.self_id == pid && !it.equipped && it.amount > 0)
            });
        match check_clan_level_up(
            clan.level,
            clan.leader_id == char_id,
            clan.dissolving_expiry_time > 0,
            ch.sp,
            adena,
            proof_item_id,
        ) {
            Err(code) => Err(code),
            Ok(outcome) => {
                let req = clan_level_requirement(clan.level).expect("checked requirement");
                match store.level_up_clan_atomic(
                    clan.id,
                    char_id,
                    clan.level,
                    outcome.next_level,
                    req.sp,
                    req.adena,
                    outcome.consumed_item_id,
                    now_ms,
                ) {
                    Ok(Ok(_)) => match store.clan_by_id(clan.id) {
                        Some(updated) => Ok((updated, outcome.next_level)),
                        None => Err("no_clan"),
                    },
                    Ok(Err(code)) => Err(code),
                    Err(_) => Err("storage_error"),
                }
            }
        }
    };
    match result {
        Ok((updated_clan, next_level)) => {
            let _ = refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                true,
                true,
                true,
                outbound,
            );
            let info_pkt = {
                let Ok(store) = runtime.store.lock() else {
                    return;
                };
                build_pledge_info_packet(&store, state, &updated_clan, now_ms.max(0) as u64)
            };
            for cid in online_clan_conns(state, updated_clan.id) {
                if cid != conn_id {
                    queue_send(&mut state.sessions, cid, &info_pkt, outbound);
                }
            }
            if next_level >= l2_siege_core::rules::MIN_CLAN_LEVEL {
                sync_clan_leader_siege_skills(
                    &runtime.store,
                    state,
                    conn_id,
                    true,
                    true,
                    outbound,
                );
            }
            send_pledge_refresh(runtime, state, conn_id, &updated_clan, true, outbound);
            speak_to(
                state,
                conn_id,
                char_id,
                &char_name,
                &format!("Clan {} is now level {next_level}.", updated_clan.name),
                outbound,
            );
            clan_html(
                state,
                conn_id,
                &format!(
                    "Clan <font color=\"LEVEL\">{}</font> has been raised to level <font color=\"LEVEL\">{next_level}</font>.",
                    updated_clan.name
                ),
                outbound,
            );
        }
        Err(code) => {
            let msg = match code {
                "not_leader" => "Only the clan leader may increase the clan level.",
                "clan_dissolving" => "You cannot increase the level of a dissolving clan.",
                "max_level" => "Your clan has already reached the maximum level.",
                "insufficient_sp" => "You do not have enough SP to increase the clan level.",
                "insufficient_adena" => "You do not have enough Adena to increase the clan level.",
                "missing_proof_item" => "You are missing the required proof item.",
                _ => "The clan level could not be increased.",
            };
            clan_html(state, conn_id, msg, outbound);
        }
    }
}

fn clan_in_active_siege(state: &WorldState, clan_id: i64) -> bool {
    clan_id > 0
        && state.sim.sieges.iter().any(|castle| {
            castle.active
                && (castle.owner_clan_id == Some(clan_id)
                    || castle.registrations.iter().any(|(id, _)| *id == clan_id)
                    || state
                        .npc_world
                        .siege_runtime
                        .original_owners
                        .get(&castle.id)
                        .copied()
                        == Some(clan_id)
                    || state
                        .npc_world
                        .siege_runtime
                        .former_owners
                        .get(&castle.id)
                        .is_some_and(|list| list.contains(&clan_id)))
        })
}

fn transfer_clan_leader(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    raw_name: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, _char_name, clan_id, dead, busy)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        let dead = state
            .hot_world
            .get_entity(actor.char_id as u32)
            .is_none_or(|snap| (snap.flags & FLAG_ALIVE) == 0);
        let busy = s.combat.is_active()
            || actor.private_store_type != 0
            || s.active_trade.is_some()
            || s.active_merchant_trade.is_some()
            || s.active_enchant_item.is_some();
        Some((actor.char_id, actor.name.clone(), actor.clan_id, dead, busy))
    }) else {
        return;
    };
    if dead || busy {
        clan_html(
            state,
            conn_id,
            "You cannot transfer clan leadership while dead, in combat, trading, or busy.",
            outbound,
        );
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    if super::teleport::has_nearby_talk_npc(state, conn_id).is_none() {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let trimmed = raw_name.trim();
    let active_siege = clan_in_active_siege(state, clan_id);
    let now_ms = state.epoch_now_ms();
    let result: Result<(ClanRecord, crate::persistence::ClanLeaderTransfer, String), &'static str> = {
        let Ok(mut store) = runtime.store.lock() else {
            return;
        };
        if clan_id == 0 {
            Err("no_clan")
        } else if let Some(clan) = store.clan_by_id(clan_id) {
            let members = store.fetch_clan_members(clan_id);
            let target = if trimmed.is_empty() {
                None
            } else {
                members
                    .into_iter()
                    .find(|m| m.name.eq_ignore_ascii_case(trimmed))
            };
            let target_self = target.as_ref().is_some_and(|m| m.id == char_id);
            let target_in_clan = target.is_some();
            if let Err(code) = check_clan_leader_transfer(
                true,
                clan.leader_id == char_id,
                clan.dissolving_expiry_time > 0,
                active_siege,
                trimmed,
                target_self,
                target_in_clan,
            ) {
                Err(code)
            } else {
                let target = target.expect("validated clan member");
                match store.transfer_clan_leader_atomic(clan.id, char_id, target.id) {
                    Ok(Ok(xfer)) => {
                        let Some(updated_clan) = store.clan_by_id(clan.id) else {
                            return;
                        };
                        // Persist siege leader skill handoff even if the new leader is offline.
                        if updated_clan.level >= l2_siege_core::rules::MIN_CLAN_LEVEL
                            && !state.char_to_conn.contains_key(&xfer.new_leader_id)
                        {
                            let specs: Vec<crate::persistence::NewSkillSpec> =
                                CLAN_SIEGE_LEADER_SKILLS
                                    .iter()
                                    .map(|&(self_id, name)| crate::persistence::NewSkillSpec {
                                        self_id: self_id as u32,
                                        name: name.to_string(),
                                        passive: false,
                                        level: 1,
                                    })
                                    .collect();
                            if let Err(err) = store.upsert_skills(xfer.new_leader_id, &specs) {
                                eprintln!(
                                    "l2-server: failed to grant siege leader skills to offline char {}: {err}",
                                    xfer.new_leader_id
                                );
                            }
                        }
                        Ok((updated_clan, xfer, target.name))
                    }
                    Ok(Err(code)) => Err(code),
                    Err(_) => Err("storage_error"),
                }
            }
        } else {
            Err("no_clan")
        }
    };

    match result {
        Ok((updated_clan, xfer, target_name)) => {
            if let Some(actor) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
                actor.clan_privileges = xfer.old_leader_privileges;
            }
            let new_leader_conn = online_clan_member_conn(state, xfer.new_leader_id, updated_clan.id);
            if let Some(new_conn) = new_leader_conn {
                if let Some(actor) = state.sessions.get_mut(&new_conn).and_then(|s| s.actor.as_mut()) {
                    actor.clan_privileges = xfer.new_leader_privileges;
                }
            }

            sync_clan_leader_siege_skills(&runtime.store, state, conn_id, false, true, outbound);
            if let Some(new_conn) = new_leader_conn {
                sync_clan_leader_siege_skills(
                    &runtime.store,
                    state,
                    new_conn,
                    updated_clan.level >= l2_siege_core::rules::MIN_CLAN_LEVEL,
                    true,
                    outbound,
                );
            }

            let _ = refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                true,
                true,
                false,
                outbound,
            );
            broadcast_relation_changed_for(
                state,
                conn_id,
                updated_clan.id,
                Some(xfer.new_leader_id),
                outbound,
            );
            if let Some(new_conn) = new_leader_conn {
                let _ = refresh_actor_equipment_and_stats(
                    &runtime.world_data,
                    &runtime.store,
                    state,
                    new_conn,
                    true,
                    true,
                    false,
                    outbound,
                );
                broadcast_relation_changed_for(
                    state,
                    new_conn,
                    updated_clan.id,
                    Some(xfer.new_leader_id),
                    outbound,
                );
            }

            let member_conns = online_clan_conns(state, updated_clan.id);
            let packets: Vec<(u64, Vec<u8>, Vec<u8>)> = {
                let Ok(store) = runtime.store.lock() else {
                    return;
                };
                let info_pkt =
                    build_pledge_info_packet(&store, state, &updated_clan, now_ms.max(0) as u64);
                member_conns
                    .into_iter()
                    .filter_map(|cid| {
                        let actor = state.sessions.get(&cid)?.actor.as_ref()?;
                        let all_pkt = build_pledge_member_list_all_packet(
                            &store,
                            state,
                            &updated_clan,
                            actor.char_id,
                            actor.level,
                        );
                        Some((cid, info_pkt.clone(), all_pkt))
                    })
                    .collect()
            };
            for (cid, info_pkt, all_pkt) in packets {
                queue_send(&mut state.sessions, cid, &info_pkt, outbound);
                queue_send(&mut state.sessions, cid, &all_pkt, outbound);
            }

            clan_html(
                state,
                conn_id,
                &format!(
                    "Clan leadership has been transferred to <font color=\"LEVEL\">{}</font>.",
                    target_name
                ),
                outbound,
            );
        }
        Err(code) => {
            let msg = match code {
                "no_clan" => "No clan.",
                "not_leader" => "Only the clan leader may transfer clan leadership.",
                "clan_dissolving" => "You cannot transfer leadership of a dissolving clan.",
                "active_siege" => "You cannot transfer clan leadership during an active siege.",
                "invalid_target" => "Please enter a valid clan member name.",
                "self_transfer" => "You are already the clan leader.",
                "target_not_member" => "That character is not a member of your clan.",
                _ => "Clan leadership could not be transferred.",
            };
            clan_html(state, conn_id, msg, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

fn create_clan(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    raw_name: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, char_name, level, current_clan, _)) = actor_info(state, conn_id) else {
        return;
    };
    let now_ms = state.epoch_now_ms();
    let (join_expiry, create_expiry) = {
        let Ok(store) = runtime.store.lock() else {
            return;
        };
        store
            .character_by_id(char_id)
            .map(|c| (c.clan_join_expiry_time, c.clan_create_expiry_time))
            .unwrap_or((0, 0))
    };
    let check = check_clan_creation(
        level,
        current_clan,
        raw_name,
        now_ms,
        join_expiry,
        create_expiry,
        false,
    );
    let name = match check.code {
        Some("already_in_clan") | Some("level_too_low") => {
            clan_html(state, conn_id, "You cannot create a clan yet.", outbound);
            return;
        }
        Some("join_cooldown") | Some("create_cooldown") => {
            let active_expiry = join_expiry.max(create_expiry);
            let remaining = cooldown_remaining_label(active_expiry, now_ms);
            clan_html(
                state,
                conn_id,
                &format!("You cannot create a clan for another {remaining}."),
                outbound,
            );
            return;
        }
        Some(_) => {
            clan_html(state, conn_id, "Invalid clan name.", outbound);
            return;
        }
        None => match check.name {
            Some(valid) => valid,
            None => return,
        },
    };
    let created = {
        let Ok(mut store) = runtime.store.lock() else {
            return;
        };
        if store.clan_by_name(&name).is_some() {
            Err(io::Error::new(io::ErrorKind::AlreadyExists, "name_exists"))
        } else {
            store.create_clan(&name, char_id)
        }
    };
    let Ok(clan) = created else {
        clan_html(state, conn_id, "Clan name is already in use.", outbound);
        return;
    };
    send_pledge_refresh(runtime, state, conn_id, &clan, true, outbound);
    // Reload the actor (clan id/privileges) and send computed UserInfo.
    let _ = refresh_actor_equipment_and_stats(
        &runtime.world_data,
        &runtime.store,
        state,
        conn_id,
        true,
        false,
        false,
        outbound,
    );
    speak_to(state, conn_id, char_id, &char_name, &format!("Clan {} has been created.", clan.name), outbound);
    clan_html(
        state,
        conn_id,
        &format!("Clan <font color=\"LEVEL\">{}</font> has been created.", clan.name),
        outbound,
    );
}

fn dissolve_clan(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, char_name, _level, clan_id, _privs)) = actor_info(state, conn_id) else {
        return;
    };
    if clan_id == 0 {
        clan_html(state, conn_id, "No clan.", outbound);
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let now_ms = state.epoch_now_ms();
    let updated_clan = {
        let Ok(mut store) = runtime.store.lock() else {
            return;
        };
        let Some(clan) = store.clan_by_id(clan_id) else {
            return;
        };
        let hall_owned_or_bid = store.clan_hall_for_clan(clan_id).is_some()
            || store.clan_hall_has_bid_for_clan(clan_id);
        let dissolve = evaluate_clan_dissolve(
            true,
            clan.leader_id == char_id,
            hall_owned_or_bid,
            clan.dissolving_expiry_time > 0,
            now_ms,
        );
        if !dissolve.ok {
            drop(store);
            let msg = match dissolve.code {
                Some("clan_hall_owned_or_bid") => {
                    "You cannot dissolve a clan that owns or is bidding on a clan hall."
                }
                Some("already_dissolving") => "Clan dissolution is already pending.",
                _ => "Only the clan leader may dissolve the clan.",
            };
            clan_html(state, conn_id, msg, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        match store.schedule_clan_dissolve(
            clan_id,
            char_id,
            now_ms,
            dissolve.dissolving_expiry,
            dissolve.member_create_expiry,
        ) {
            Ok(Ok(())) => store.clan_by_id(clan_id),
            Ok(Err("clan_hall_owned_or_bid")) => {
                drop(store);
                clan_html(
                    state,
                    conn_id,
                    "You cannot dissolve a clan that owns or is bidding on a clan hall.",
                    outbound,
                );
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
            Ok(Err("already_dissolving")) => {
                drop(store);
                clan_html(state, conn_id, "Clan dissolution is already pending.", outbound);
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
            _ => {
                drop(store);
                clan_html(state, conn_id, "Failed to schedule clan dissolution.", outbound);
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
        }
    };
    let Some(clan) = updated_clan else {
        return;
    };
    let info_pkt = {
        let Ok(store) = runtime.store.lock() else {
            return;
        };
        build_pledge_info_packet(&store, state, &clan, now_ms.max(0) as u64)
    };
    for cid in online_clan_conns(state, clan_id) {
        queue_send(&mut state.sessions, cid, &info_pkt, outbound);
    }
    broadcast_pledge_status_changed_for_clan(state, &clan, outbound);
    speak_to(
        state,
        conn_id,
        char_id,
        &char_name,
        &format!(
            "Clan {} is scheduled for dissolution in 7 days. You cannot create another clan for 10 days.",
            clan.name
        ),
        outbound,
    );
    clan_html(
        state,
        conn_id,
        &format!(
            "Clan <font color=\"LEVEL\">{}</font> will dissolve in 7 days (10-day create cooldown started).",
            clan.name
        ),
        outbound,
    );
}

fn cancel_dissolve_clan(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, char_name, _level, clan_id, _privs)) = actor_info(state, conn_id) else {
        return;
    };
    if clan_id == 0 {
        clan_html(state, conn_id, "No clan.", outbound);
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let now_ms = state.epoch_now_ms();
    let updated_clan = {
        let Ok(mut store) = runtime.store.lock() else {
            return;
        };
        let Some(clan) = store.clan_by_id(clan_id) else {
            drop(store);
            clan_html(state, conn_id, "No clan.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        if let Err(code) = check_clan_cancel_dissolve(
            true,
            clan.leader_id == char_id,
            clan.dissolving_expiry_time,
            now_ms,
        ) {
            drop(store);
            let msg = match code {
                "not_dissolving" => "Clan dissolution is not pending.",
                "dissolve_expired" => {
                    "Clan dissolution has already expired and cannot be cancelled."
                }
                _ => "Only the clan leader may cancel clan dissolution.",
            };
            clan_html(state, conn_id, msg, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        match store.cancel_clan_dissolve(clan_id, char_id, now_ms) {
            Ok(Ok(())) => store.clan_by_id(clan_id),
            Ok(Err("not_dissolving")) => {
                drop(store);
                clan_html(state, conn_id, "Clan dissolution is not pending.", outbound);
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
            Ok(Err("dissolve_expired")) => {
                drop(store);
                clan_html(
                    state,
                    conn_id,
                    "Clan dissolution has already expired and cannot be cancelled.",
                    outbound,
                );
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
            _ => {
                drop(store);
                clan_html(state, conn_id, "Failed to cancel clan dissolution.", outbound);
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
        }
    };
    let Some(clan) = updated_clan else {
        return;
    };
    let info_pkt = {
        let Ok(store) = runtime.store.lock() else {
            return;
        };
        build_pledge_info_packet(&store, state, &clan, u64::try_from(now_ms).unwrap_or(0))
    };
    for cid in online_clan_conns(state, clan_id) {
        queue_send(&mut state.sessions, cid, &info_pkt, outbound);
    }
    broadcast_pledge_status_changed_for_clan(state, &clan, outbound);
    speak_to(
        state,
        conn_id,
        char_id,
        &char_name,
        &format!("Clan {} dissolution has been cancelled.", clan.name),
        outbound,
    );
    clan_html(
        state,
        conn_id,
        &format!(
            "Clan <font color=\"LEVEL\">{}</font> dissolution has been cancelled.",
            clan.name
        ),
        outbound,
    );
}

fn clan_is_fighting(state: &WorldState, clan_id: i64) -> bool {
    let now_wall_ms = state.wall_clock.now_ms();
    let player = state.sessions.values().any(|s| {
        s.phase == ConnPhase::InWorld
            && s.actor.as_ref().is_some_and(|a| a.clan_id == clan_id)
            && (super::pvp::session_pvp_flag_wire(s, now_wall_ms) != 0
                || s.combat.swing_end_ms > now_wall_ms
                || (s.combat.in_stance && s.combat.stance_expires_at_ms > now_wall_ms)
                || s.combat.active_cast.is_some()
                || s.combat.pending_hit.is_some()
                || !s.combat.extra_hits.is_empty()
                || s.actor.as_ref().is_some_and(|a| {
                    state
                        .hot_world
                        .get_entity(a.char_id as u32)
                        .is_some_and(|snap| (snap.flags & l2_hot_world_core::FLAG_COMBAT) != 0)
                }))
    });
    if player {
        return true;
    }
    #[cfg(feature = "bots")]
    {
        let l = &state.sim.living;
        let at = state.epoch_now_ms();
        let busy = |b: &super::bots::living_world::BotState| {
            b.clan_id == clan_id
                && !b.dead
                && (b.activity == "pvp"
                    || b.flag_until() > at
                    || state
                        .hot_world
                        .get_entity(b.id as u32)
                        .is_some_and(|snap| snap.flags & l2_hot_world_core::FLAG_COMBAT != 0))
        };
        if let Some(c) = l.clans.iter().find(|c| c.id == clan_id) {
            return c
                .members
                .iter()
                .filter_map(|id| l.by_id.get(id))
                .any(|&i| busy(&l.bots[i]));
        }
        return l.bots.iter().any(busy);
    }
    #[cfg(not(feature = "bots"))]
    false
}

#[cfg(feature = "bots")]
pub(super) fn tick_autonomous_war(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(id) = state.sim.living.next_war_review(&state.sim.config, now) else {
        return;
    };
    let players = super::bots::living_world::observe_players(state,id);
    state.sim.living.observe_war(id,now,state.sim.config.clan_wars.intel_ttl_ms,&players);
    let fighting = clan_is_fighting(state, id);
    let Some(change) =
        state
            .sim
            .living
            .run_war_review(id, store, &state.sim.config.clan_wars, fighting, now)
    else {
        return;
    };
    let pair = (change.from, change.command.target);
    if change.command.declare {
        state.sim.player_clan_wars.insert(pair);
    } else {
        state.sim.player_clan_wars.remove(&pair);
    }
    refresh_clan_war_relations(store, state, pair.0, pair.1, outbound);
}

/// Expires active clan war declarations whose `startedAt` has reached the canonical
/// 24-hour C4 timeout (`C4_WAR_TIMEOUT_MS`). Zero SQLite overhead when no player wars exist.
pub(super) fn tick_clan_wars(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if state.sim.player_clan_wars.is_empty() {
        return;
    }
    let expired = {
        let Ok(mut st) = store.lock() else {
            return;
        };
        match st.expire_clan_wars_where(|started_at| {
            clan_war_expired(true, started_at, now_ms, C4_WAR_TIMEOUT_MS)
        }) {
            Ok(pairs) => pairs,
            Err(err) => {
                eprintln!("clan war expiry tick error: {err}");
                return;
            }
        }
    };
    for (attacker_id, defender_id) in expired {
        state.sim.player_clan_wars.remove(&(attacker_id, defender_id));
        #[cfg(feature = "bots")]
        state.sim.living.project_wars(&state.sim.player_clan_wars);
        refresh_clan_war_relations(store, state, attacker_id, defender_id, outbound);
    }
}

/// Finalizes any clans whose 7-day pending dissolution timer has elapsed.
pub(super) fn tick_clans(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    tick_clan_wars(store, state, now_ms, outbound);
    let finalized = {
        let Ok(mut st) = store.lock() else {
            return;
        };
        match st.finalize_expired_dissolving_clans(now_ms) {
            Ok(rows) => rows,
            Err(err) => {
                eprintln!("clan dissolve finalization tick error: {err}");
                return;
            }
        }
    };
    if finalized.is_empty() {
        return;
    }
    let del_all = encode_pledge_show_member_list_delete_all();
    let mut detached_ally_clans = Vec::new();
    for entry in finalized {
        let clan_id = entry.clan_id;
        let member_ids = entry.member_ids;
        detached_ally_clans.extend(entry.detached_ally_clan_ids);
        state.sim.clan_hall_regen_zones.remove(&clan_id);
        state
            .sim
            .player_clan_wars
            .retain(|&(a, d)| a != clan_id && d != clan_id);
        #[cfg(feature = "bots")]
        {
            state.sim.living.clans.retain(|c|c.id!=clan_id);
            state.sim.living.project_wars(&state.sim.player_clan_wars);
        }
        let members: HashSet<i64> = member_ids.into_iter().collect();
        let conns: Vec<u64> = state
            .sessions
            .iter()
            .filter_map(|(&cid, s)| {
                let a = s.actor.as_ref()?;
                if members.contains(&a.char_id) || a.clan_id == clan_id {
                    Some(cid)
                } else {
                    None
                }
            })
            .collect();
        for cid in conns {
            if let Some(session) = state.sessions.get_mut(&cid) {
                if let Some(actor) = session.actor.as_mut() {
                    actor.clan_id = 0;
                    actor.clan_privileges = 0;
                }
            }
            let had_siege_skills = state.sessions.get(&cid).is_some_and(|s| {
                CLAN_SIEGE_LEADER_SKILLS
                    .iter()
                    .any(|&(id, _)| s.known_skills.contains_key(&id))
            });
            if had_siege_skills {
                if let Some(session) = state.sessions.get_mut(&cid) {
                    for &(self_id, _) in &CLAN_SIEGE_LEADER_SKILLS {
                        session.known_skills.remove(&self_id);
                    }
                }
                let target_char_id = state
                    .sessions
                    .get(&cid)
                    .and_then(|s| s.actor.as_ref().map(|a| a.char_id));
                if let Some(tchar) = target_char_id {
                    let pkt = store.lock().ok().map(|st| {
                        let learned = st.skills_for_character(tchar);
                        let armor_set_ids = st
                            .character_by_id(tchar)
                            .map(|c| super::skills_list::armor_set_skill_ids_for_items(&c.items))
                            .unwrap_or_default();
                        super::skills_list::build_skills_list_packet(&learned, &armor_set_ids)
                    });
                    if let Some(pkt) = pkt {
                        queue_send(&mut state.sessions, cid, &pkt, outbound);
                    }
                }
            }
            queue_send(&mut state.sessions, cid, &del_all, outbound);
            let _ = refresh_actor_equipment_and_stats(
                world_data,
                store,
                state,
                cid,
                true,
                true,
                false,
                outbound,
            );
        }
        let bot_members: Vec<i64> = members
            .iter()
            .copied()
            .filter(|id| super::bots::contains_bot_id(&state.sim.living, *id))
            .collect();
        for bot_id in bot_members {
            super::bots::refresh_bot_clan_view(state, bot_id, 0, outbound);
        }
    }
    if !detached_ally_clans.is_empty() {
        detached_ally_clans.sort_unstable();
        detached_ally_clans.dedup();
        refresh_alliance_online_members_parts(
            world_data,
            store,
            state,
            &detached_ally_clans,
            outbound,
        );
    }
}

const DAY_MS: i64 = 86_400_000;
const HOUR_MS: i64 = 3_600_000;
const ALLY_INVITE_TTL_MS: i64 = 60_000;

fn alliance_cooldown_days_and_hours(clan: &ClanRecord, now_ms: i64) -> (i64, i64) {
    let days_since_dissolve = if clan.ally_dissolve_at <= 0 {
        i64::MAX / 4
    } else {
        now_ms.saturating_sub(clan.ally_dissolve_at).max(0) / DAY_MS
    };
    let hours_since_oust = if clan.ally_oust_at <= 0 {
        i64::MAX / 4
    } else {
        now_ms.saturating_sub(clan.ally_oust_at).max(0) / HOUR_MS
    };
    (days_since_dissolve, hours_since_oust)
}

fn refresh_alliance_online_members(
    runtime: &GameRuntime,
    state: &mut WorldState,
    clan_ids: &[i64],
    outbound: &mut Vec<OutboundCmd>,
) {
    refresh_alliance_online_members_parts(
        &runtime.world_data,
        &runtime.store,
        state,
        clan_ids,
        outbound,
    );
}

fn refresh_alliance_online_members_parts(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    clan_ids: &[i64],
    outbound: &mut Vec<OutboundCmd>,
) {
    let now_ms = state.epoch_now_ms().max(0) as u64;
    let conns: Vec<(u64, i64)> = state
        .sessions
        .iter()
        .filter_map(|(&cid, s)| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            clan_ids
                .contains(&actor.clan_id)
                .then_some((cid, actor.clan_id))
        })
        .collect();
    for (conn_id, clan_id) in conns {
        let _ = refresh_actor_equipment_and_stats(
            world_data,
            store,
            state,
            conn_id,
            true,
            true,
            false,
            outbound,
        );
        let pkt = {
            let Ok(store) = store.lock() else {
                continue;
            };
            store.clan_by_id(clan_id).map(|clan| {
                let info = build_pledge_info_packet(&store, state, &clan, now_ms);
                let basic = encode_pledge_info(clan.id as i32, &clan.name, &clan.ally_name);
                (info, basic)
            })
        };
        if let Some((info, basic)) = pkt {
            queue_send(&mut state.sessions, conn_id, &info, outbound);
            queue_send(&mut state.sessions, conn_id, &basic, outbound);
        }
    }
}

pub(super) fn create_alliance(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    raw_name: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, char_name, _level, clan_id, _privs)) = actor_info(state, conn_id) else {
        return;
    };
    if clan_id == 0 {
        clan_html(state, conn_id, "You must belong to a clan to create an alliance.", outbound);
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let trimmed = match l2_clan_core::rules::validate_clan_name(raw_name) {
        Ok(name) => name,
        Err(_) => {
            clan_html(state, conn_id, "Invalid alliance name.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
    };
    let now_ms = state.epoch_now_ms();
    let result = {
        let Ok(mut store) = runtime.store.lock() else {
            return;
        };
        let Some(clan) = store.clan_by_id(clan_id) else {
            return;
        };
        if clan.leader_id != char_id {
            Err("Only the clan leader may create an alliance.")
        } else if clan.dissolving_expiry_time > 0 {
            Err("You cannot create an alliance while your clan is dissolving.")
        } else if clan.ally_id != 0 {
            Err("Your clan already belongs to an alliance.")
        } else {
            let (days, hours) = alliance_cooldown_days_and_hours(&clan, now_ms);
            let (dissolve_ok, _) = evaluate_alliance_cooldowns(days, hours);
            let formation = evaluate_alliance_formation(1, MAX_ALLIANCE_CLANS, Some(clan.level), None);
            if !dissolve_ok {
                Err("You must wait 10 days after dissolving an alliance before creating another.")
            } else if !formation.form_ok {
                Err("Your clan must be at least level 5 to create an alliance.")
            } else if store.alliance_by_name(&trimmed).is_some() {
                Err("An alliance with that name already exists.")
            } else {
                store
                    .create_alliance(&trimmed, clan.id, now_ms)
                    .map_err(|_| "Failed to create alliance.")
            }
        }
    };
    match result {
        Ok(ally) => {
            refresh_alliance_online_members(runtime, state, &[clan_id], outbound);
            system_to(
                state,
                conn_id,
                char_id,
                &char_name,
                &format!("Alliance {} has been created.", ally.name),
                outbound,
            );
            clan_html(
                state,
                conn_id,
                &format!("Alliance <font color=\"LEVEL\">{}</font> has been created.", ally.name),
                outbound,
            );
        }
        Err(msg) => {
            clan_html(state, conn_id, msg, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

pub(super) fn invite_clan_to_alliance(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    target_char_name: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, char_name, _level, clan_id, _privs)) = actor_info(state, conn_id) else {
        return;
    };
    let trimmed_target = target_char_name.trim();
    let target_conn = if trimmed_target.is_empty() {
        None
    } else {
        state.sessions.iter().find_map(|(&cid, s)| {
            let a = s.actor.as_ref()?;
            (s.phase == ConnPhase::InWorld && a.name.eq_ignore_ascii_case(trimmed_target))
                .then_some((cid, a.char_id, a.clan_id))
        })
    };
    let Some((target_conn_id, target_char_id, target_clan_id)) = target_conn else {
        clan_html(state, conn_id, "Target clan leader is not online.", outbound);
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    if target_char_id == char_id {
        clan_html(state, conn_id, "You cannot invite your own clan.", outbound);
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let now_ms = state.epoch_now_ms();
    let check = {
        let Ok(store) = runtime.store.lock() else {
            return;
        };
        let Some(clan) = store.clan_by_id(clan_id) else {
            drop(store);
            clan_html(state, conn_id, "You must belong to a clan.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let Some(ally) = store.alliance_by_id(clan.ally_id) else {
            drop(store);
            clan_html(state, conn_id, "Your clan does not belong to an alliance.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let Some(target_clan) = store.clan_by_id(target_clan_id) else {
            drop(store);
            clan_html(state, conn_id, "Target player does not belong to a clan.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        if clan.leader_id != char_id || ally.leader_clan_id != clan.id {
            Err("Only the alliance leader may invite clans.")
        } else if clan.dissolving_expiry_time > 0 {
            Err("Your clan cannot invite clans while dissolving.")
        } else if target_clan.dissolving_expiry_time > 0 {
            Err("Target clan is dissolving and cannot join an alliance.")
        } else if target_clan.leader_id != target_char_id {
            Err("Target must be a clan leader.")
        } else if target_clan.ally_id != 0 {
            Err("Target clan already belongs to an alliance.")
        } else {
            let member_clans = store.alliance_member_clans(ally.id);
            let formation = evaluate_alliance_formation(
                member_clans.len().saturating_add(1),
                MAX_ALLIANCE_CLANS,
                None,
                None,
            );
            let (days, hours) = alliance_cooldown_days_and_hours(&target_clan, now_ms);
            let (_, oust_ok) = evaluate_alliance_cooldowns(days, hours);
            let (leader_days, leader_hours) = alliance_cooldown_days_and_hours(&clan, now_ms);
            let (_, leader_oust_ok) = evaluate_alliance_cooldowns(leader_days, leader_hours);
            let ally_locked = ally.oust_penalty_expiry > now_ms || !leader_oust_ok;
            let at_war = member_clans.iter().any(|&mid| {
                store.has_clan_war(mid, target_clan.id).unwrap_or(false)
                    || store.has_clan_war(target_clan.id, mid).unwrap_or(false)
            });
            if !formation.form_ok {
                Err("Alliance has reached its maximum clan capacity.")
            } else if ally_locked {
                Err("Your alliance is still under the 24-hour penalty after ousting a clan.")
            } else if !oust_ok {
                Err("Target clan is still under the 24-hour alliance penalty.")
            } else if at_war {
                Err("Cannot invite a clan that is at war with an alliance member.")
            } else {
                Ok((ally.id, ally.name, clan.id, clan.name))
            }
        }
    };
    match check {
        Ok((ally_id, ally_name, inviter_clan_id, inviter_clan_name)) => {
            if let Some(target_sess) = state.sessions.get_mut(&target_conn_id) {
                target_sess.pending_ally_invite = Some(PendingAllyInvite {
                    ally_id,
                    ally_name: ally_name.clone(),
                    inviter_clan_id,
                    expires_at_ms: now_ms + ALLY_INVITE_TTL_MS,
                });
            }
            let ask_pkt = encode_ask_join_ally(
                i32::try_from(char_id).unwrap_or(0),
                &inviter_clan_name,
                &ally_name,
                &char_name,
            );
            queue_send(&mut state.sessions, target_conn_id, &ask_pkt, outbound);
            clan_html(
                state,
                target_conn_id,
                &format!(
                    "Alliance <font color=\"LEVEL\">{ally_name}</font> invites your clan.<br>\
                     <a action=\"bypass -h clan ally-accept\">Accept</a> | \
                     <a action=\"bypass -h clan ally-decline\">Decline</a>"
                ),
                outbound,
            );
            clan_html(state, conn_id, "Alliance invitation sent.", outbound);
        }
        Err(msg) => {
            clan_html(state, conn_id, msg, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

pub(super) fn answer_alliance_invite(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    answer: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, _char_name, _level, clan_id, _privs)) = actor_info(state, conn_id) else {
        return;
    };
    let invite = state
        .sessions
        .get_mut(&conn_id)
        .and_then(|s| s.pending_ally_invite.take());
    let Some(invite) = invite else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let now_ms = state.epoch_now_ms();
    if answer != 1 || now_ms > invite.expires_at_ms {
        clan_html(state, conn_id, "Alliance invitation declined or expired.", outbound);
        return;
    }
    let result = {
        let Ok(mut store) = runtime.store.lock() else {
            return;
        };
        let Some(target_clan) = store.clan_by_id(clan_id) else {
            drop(store);
            clan_html(state, conn_id, "You must belong to a clan.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let Some(ally) = store.alliance_by_id(invite.ally_id) else {
            drop(store);
            clan_html(state, conn_id, "That alliance no longer exists.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        if target_clan.leader_id != char_id || target_clan.ally_id != 0 {
            Err("Your clan cannot accept this alliance invitation.")
        } else if target_clan.dissolving_expiry_time > 0 {
            Err("Your clan cannot join an alliance while dissolving.")
        } else {
            let member_clans = store.alliance_member_clans(ally.id);
            let formation = evaluate_alliance_formation(
                member_clans.len().saturating_add(1),
                MAX_ALLIANCE_CLANS,
                None,
                None,
            );
            let (days, hours) = alliance_cooldown_days_and_hours(&target_clan, now_ms);
            let (_, oust_ok) = evaluate_alliance_cooldowns(days, hours);
            let leader_clan = store.clan_by_id(ally.leader_clan_id);
            let leader_dissolving = leader_clan
                .as_ref()
                .map(|lc| lc.dissolving_expiry_time > 0)
                .unwrap_or(true);
            let leader_oust_ok = leader_clan
                .as_ref()
                .map(|lc| {
                    let (ld, lh) = alliance_cooldown_days_and_hours(lc, now_ms);
                    evaluate_alliance_cooldowns(ld, lh).1
                })
                .unwrap_or(false);
            let ally_locked = ally.oust_penalty_expiry > now_ms || !leader_oust_ok;
            let at_war = member_clans.iter().any(|&mid| {
                store.has_clan_war(mid, target_clan.id).unwrap_or(false)
                    || store.has_clan_war(target_clan.id, mid).unwrap_or(false)
            });
            if !formation.form_ok {
                Err("Alliance has reached its maximum clan capacity.")
            } else if leader_dissolving {
                Err("That alliance's leader clan is dissolving.")
            } else if ally_locked {
                Err("That alliance is still under the 24-hour penalty after ousting a clan.")
            } else if !oust_ok {
                Err("Your clan is still under the 24-hour alliance penalty.")
            } else if at_war {
                Err("Cannot join an alliance while at war with one of its clans.")
            } else {
                store
                    .add_clan_to_alliance(ally.id, target_clan.id)
                    .map(|()| {
                        let mut affected = member_clans;
                        affected.push(target_clan.id);
                        affected
                    })
                    .map_err(|_| "Failed to join alliance.")
            }
        }
    };
    match result {
        Ok(affected_clans) => {
            refresh_alliance_online_members(runtime, state, &affected_clans, outbound);
            clan_html(
                state,
                conn_id,
                &format!("Your clan has joined alliance <font color=\"LEVEL\">{}</font>.", invite.ally_name),
                outbound,
            );
        }
        Err(msg) => {
            clan_html(state, conn_id, msg, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

pub(super) fn oust_alliance_clan(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    target_clan_name: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, _char_name, _level, clan_id, _privs)) = actor_info(state, conn_id) else {
        return;
    };
    let now_ms = state.epoch_now_ms();
    let result = {
        let Ok(mut store) = runtime.store.lock() else {
            return;
        };
        let Some(clan) = store.clan_by_id(clan_id) else {
            drop(store);
            clan_html(state, conn_id, "You must belong to a clan.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let Some(ally) = store.alliance_by_id(clan.ally_id) else {
            drop(store);
            clan_html(state, conn_id, "Your clan does not belong to an alliance.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let Some(target) = store.clan_by_name(target_clan_name.trim()) else {
            drop(store);
            clan_html(state, conn_id, "Clan not found.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        if clan.leader_id != char_id || ally.leader_clan_id != clan.id {
            Err("Only the alliance leader may oust clans.")
        } else if target.id == clan.id || target.ally_id != ally.id {
            Err("That clan cannot be ousted from this alliance.")
        } else {
            let affected = vec![clan.id, target.id];
            let penalty_expiry = alliance_oust_penalty_expiry(now_ms);
            store
                .oust_clan_from_alliance(ally.id, target.id, now_ms, penalty_expiry)
                .map(|_| (affected, target.name))
                .map_err(|_| "Failed to oust clan.")
        }
    };
    match result {
        Ok((affected, target_name)) => {
            refresh_alliance_online_members(runtime, state, &affected, outbound);
            clan_html(
                state,
                conn_id,
                &format!("Clan <font color=\"LEVEL\">{target_name}</font> was ousted from the alliance."),
                outbound,
            );
        }
        Err(msg) => {
            clan_html(state, conn_id, msg, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

pub(super) fn leave_alliance(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, _char_name, _level, clan_id, _privs)) = actor_info(state, conn_id) else {
        return;
    };
    let now_ms = state.epoch_now_ms();
    let result = {
        let Ok(mut store) = runtime.store.lock() else {
            return;
        };
        let Some(clan) = store.clan_by_id(clan_id) else {
            drop(store);
            clan_html(state, conn_id, "You must belong to a clan.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let Some(ally) = store.alliance_by_id(clan.ally_id) else {
            drop(store);
            clan_html(state, conn_id, "Your clan does not belong to an alliance.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        if clan.leader_id != char_id {
            Err("Only the clan leader may withdraw from an alliance.")
        } else if ally.leader_clan_id == clan.id {
            Err("The alliance leader clan must dismiss the alliance instead of leaving.")
        } else {
            match store.leave_alliance(ally.id, clan.id, now_ms) {
                Ok(true) => Ok((ally.name, vec![clan.id, ally.leader_clan_id])),
                Ok(false) => Err("Unable to leave alliance."),
                Err(_) => Err("Failed to leave alliance."),
            }
        }
    };
    match result {
        Ok((ally_name, affected)) => {
            refresh_alliance_online_members(runtime, state, &affected, outbound);
            clan_html(
                state,
                conn_id,
                &format!("Your clan has left alliance <font color=\"LEVEL\">{ally_name}</font>."),
                outbound,
            );
        }
        Err(msg) => {
            clan_html(state, conn_id, msg, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

pub(super) fn dismiss_alliance(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, _char_name, _level, clan_id, _privs)) = actor_info(state, conn_id) else {
        return;
    };
    let now_ms = state.epoch_now_ms();
    let result = {
        let Ok(mut store) = runtime.store.lock() else {
            return;
        };
        let Some(clan) = store.clan_by_id(clan_id) else {
            drop(store);
            clan_html(state, conn_id, "You must belong to a clan.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let Some(ally) = store.alliance_by_id(clan.ally_id) else {
            drop(store);
            clan_html(state, conn_id, "Your clan does not belong to an alliance.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        if clan.leader_id != char_id || ally.leader_clan_id != clan.id {
            Err("Only the alliance leader may dismiss the alliance.")
        } else {
            store
                .dismiss_alliance(ally.id, now_ms)
                .map(|members| (members, ally.name))
                .map_err(|_| "Failed to dismiss alliance.")
        }
    };
    match result {
        Ok((members, ally_name)) => {
            refresh_alliance_online_members(runtime, state, &members, outbound);
            clan_html(
                state,
                conn_id,
                &format!("Alliance <font color=\"LEVEL\">{ally_name}</font> has been dismissed."),
                outbound,
            );
        }
        Err(msg) => {
            clan_html(state, conn_id, msg, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

fn set_alliance_crest_bytes(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    crest_bytes: Option<&[u8]>,
    emit_html: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, _char_name, _level, clan_id, _privs)) = actor_info(state, conn_id) else {
        return;
    };
    let now_ms = state.epoch_now_ms();
    let result = {
        let Ok(mut store) = runtime.store.lock() else {
            return;
        };
        let Some(clan) = store.clan_by_id(clan_id) else {
            drop(store);
            if emit_html {
                clan_html(state, conn_id, "You must belong to a clan.", outbound);
            }
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let Some(ally) = store.alliance_by_id(clan.ally_id) else {
            drop(store);
            if emit_html {
                clan_html(state, conn_id, "Your clan does not belong to an alliance.", outbound);
            }
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        if clan.leader_id != char_id || ally.leader_clan_id != clan.id {
            Err("Only the alliance leader may manage the alliance crest.")
        } else if clan.dissolving_expiry_time > 0 {
            Err("You cannot manage the alliance crest while your clan is dissolving.")
        } else if crest_bytes.is_some_and(|b| b.len() > MAX_CLAN_CREST_BYTES) {
            Err("Alliance crest exceeds the 3072-byte limit.")
        } else {
            store
                .set_alliance_crest(ally.id, clan.id, crest_bytes, now_ms)
                .map_err(|_| "Failed to update alliance crest.")
        }
    };
    match result {
        Ok((members, crest_id)) => {
            refresh_alliance_online_members(runtime, state, &members, outbound);
            if emit_html {
                clan_html(
                    state,
                    conn_id,
                    &format!("Alliance crest updated (crestId={crest_id})."),
                    outbound,
                );
            }
        }
        Err(msg) => {
            if emit_html {
                clan_html(state, conn_id, msg, outbound);
            }
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

pub(super) fn set_alliance_crest(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    action: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let trimmed = action.trim();
    let crest_bytes: Option<&[u8]> = if trimmed.eq_ignore_ascii_case("clear") || trimmed.is_empty() {
        None
    } else {
        Some(trimmed.as_bytes())
    };
    set_alliance_crest_bytes(runtime, state, conn_id, crest_bytes, true, outbound);
}

pub(super) fn show_alliance_info(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((_, _, _, clan_id, _)) = actor_info(state, conn_id) else {
        return;
    };
    let html = {
        let Ok(store) = runtime.store.lock() else {
            return;
        };
        let Some(clan) = store.clan_by_id(clan_id) else {
            return;
        };
        let Some(ally) = store.alliance_by_id(clan.ally_id) else {
            drop(store);
            clan_html(state, conn_id, "Your clan does not belong to an alliance.", outbound);
            return;
        };
        let ally_clans = store.alliance_member_clans(ally.id);
        let castle_owner = state
            .sim
            .sieges
            .iter()
            .find_map(|c| c.owner_clan_id.filter(|id| ally_clans.contains(id)))
            .unwrap_or(0);
        let identity = evaluate_alliance_identity(
            ally.id,
            &ally.name,
            i64::from(ally.crest_id),
            ally.id,
            clan.id,
            castle_owner,
            &ally_clans,
        );
        format!(
            "Alliance ({}): {}={} {}={} {}={}<br>Clans: {} / {MAX_ALLIANCE_CLANS}<br>Castle Alliance: {}",
            ALLIANCE_IDENTITY_FIELDS.join(", "),
            ALLIANCE_IDENTITY_FIELDS[0],
            identity.ally_id,
            ALLIANCE_IDENTITY_FIELDS[1],
            identity.ally_name,
            ALLIANCE_IDENTITY_FIELDS[2],
            identity.ally_crest_id,
            ally_clans.len(),
            if identity.member_clan_is_castle_clan { "yes" } else { "no" }
        )
    };
    clan_html(state, conn_id, &html, outbound);
}

fn war_clan_ref(clan: &ClanRecord, member_count: usize) -> WarClanRef {
    WarClanRef {
        id: Some(clan.id as f64),
        level: f64::from(clan.level),
        members: member_count as f64,
        ally_id: clan.ally_id as f64,
        dissolving_expiry_time: clan.dissolving_expiry_time as f64,
    }
}

fn war_refusal_message(code: &str) -> &'static str {
    match code {
        "no_privilege" => "Clan war: you do not have permission to declare war.",
        "clan_not_found" => "Clan war: clan not found.",
        "own_clan" => "Clan war: cannot declare war on your own clan.",
        "same_alliance" => "Clan war: cannot declare war on an allied clan.",
        "clan_dissolving" => "Clan war: clan is dissolving.",
        "clan_level" => "Clan war: clan level must be at least 3.",
        "clan_members" => "Clan war: clan must have at least 15 members.",
        "war_limit" => "Clan war: maximum war declarations reached.",
        _ => "Clan war: war failed.",
    }
}

impl GameRuntime {
    pub(super) fn on_clan_war_declare(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        name: Option<&str>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, char_name, _level, clan_id, privs)) = actor_info(state, conn_id) else {
            return;
        };
        let Some(raw_name) = name.map(str::trim).filter(|s| !s.is_empty()) else {
            system_to(state, conn_id, char_id, &char_name, "Clan war: invalid clan name.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let has_priv = (privs & CLAN_PRIV_CL_CLAN_WAR) != 0;
        let now_ms = state.epoch_now_ms();
        let result = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            let actor_clan = if clan_id > 0 {
                store.clan_by_id(clan_id)
            } else {
                None
            };
            let target_clan = store.clan_by_name(raw_name);
            let actor_members = actor_clan
                .as_ref()
                .map(|c| store.fetch_clan_members(c.id).len())
                .unwrap_or(0);
            let target_members = target_clan
                .as_ref()
                .map(|c| store.fetch_clan_members(c.id).len())
                .unwrap_or(0);
            let outgoing = match actor_clan.as_ref() {
                Some(c) => match store.clan_war_outgoing_count(c.id) {
                    Ok(n) => Ok(n),
                    Err(_) => Err("Clan war: war failed."),
                },
                None => Ok(0),
            };
            let replying = match (&actor_clan, &target_clan) {
                (Some(a), Some(t)) => match store.has_clan_war(t.id, a.id) {
                    Ok(flag) => Ok(flag),
                    Err(_) => Err("Clan war: war failed."),
                },
                _ => Ok(false),
            };
            match (outgoing, replying) {
                (Err(msg), _) | (_, Err(msg)) => Err(msg),
                (Ok(outgoing), Ok(replying)) => {
                    let same_ally_refused = match (&actor_clan, &target_clan) {
                        (Some(a), Some(t)) => {
                            let ally_clans = if a.ally_id > 0 {
                                store.alliance_member_clans(a.ally_id)
                            } else {
                                Vec::new()
                            };
                            evaluate_alliance_identity(
                                a.ally_id,
                                &a.ally_name,
                                i64::from(a.ally_crest_id),
                                t.ally_id,
                                a.id,
                                0,
                                &ally_clans,
                            )
                            .same_alliance_refuses_war
                        }
                        _ => false,
                    };
                    let actor_ref = actor_clan.as_ref().map(|c| war_clan_ref(c, actor_members));
                    let target_ref = target_clan.as_ref().map(|c| war_clan_ref(c, target_members));
                    if same_ally_refused {
                        Err(war_refusal_message("same_alliance"))
                    } else if let Some(code) = c4_war_declaration_with_privilege(
                        has_priv,
                        actor_ref.as_ref(),
                        target_ref.as_ref(),
                        outgoing as f64,
                        replying,
                        true,
                    ) {
                        Err(war_refusal_message(code))
                    } else {
                        let (Some(a), Some(t)) = (actor_clan, target_clan) else {
                            return;
                        };
                        match store.declare_clan_war(a.id, t.id, now_ms) {
                            Ok(true) => Ok((a.id, t.id, t.name)),
                            Ok(false) => Err("Clan war: war already declared."),
                            Err(_) => Err("Clan war: war failed."),
                        }
                    }
                }
            }
        };
        match result {
            Ok((attacker_id, defender_id, target_name)) => {
                state.sim.player_clan_wars.insert((attacker_id, defender_id));
                refresh_clan_war_relations(&self.store, state, attacker_id, defender_id, outbound);
                system_to(
                    state,
                    conn_id,
                    char_id,
                    &char_name,
                    &format!("Clan war declared against {target_name}."),
                    outbound,
                );
            }
            Err(msg) => {
                system_to(state, conn_id, char_id, &char_name, msg, outbound);
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            }
        }
    }

    pub(super) fn on_clan_war_withdraw(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        name: Option<&str>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, char_name, _level, clan_id, privs)) = actor_info(state, conn_id) else {
            return;
        };
        let Some(raw_name) = name.map(str::trim).filter(|s| !s.is_empty()) else {
            system_to(state, conn_id, char_id, &char_name, "Clan war: invalid clan name.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        if clan_id == 0 {
            system_to(state, conn_id, char_id, &char_name, "Clan war: clan not found.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        if (privs & CLAN_PRIV_CL_CLAN_WAR) == 0 {
            system_to(
                state,
                conn_id,
                char_id,
                &char_name,
                "Clan war: you do not have permission to end war.",
                outbound,
            );
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        let member_in_combat = clan_is_fighting(state,clan_id);
        if member_in_combat {
            system_to(
                state,
                conn_id,
                char_id,
                &char_name,
                "Clan war: cannot withdraw while a clan member is in combat.",
                outbound,
            );
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        let result = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            match store.clan_by_name(raw_name) {
                None => Err("Clan war: clan not found."),
                Some(target) => match store.stop_clan_war(clan_id, target.id) {
                    Ok(true) => Ok((clan_id, target.id, target.name)),
                    Ok(false) => Err("Clan war: war not found."),
                    Err(_) => Err("Clan war: war failed."),
                },
            }
        };
        match result {
            Ok((attacker_id, defender_id, target_name)) => {
                state.sim.player_clan_wars.remove(&(attacker_id, defender_id));
                #[cfg(feature = "bots")]
                state.sim.living.project_wars(&state.sim.player_clan_wars);
                refresh_clan_war_relations(&self.store, state, attacker_id, defender_id, outbound);
                system_to(
                    state,
                    conn_id,
                    char_id,
                    &char_name,
                    &format!("Clan war with {target_name} ended."),
                    outbound,
                );
            }
            Err(msg) => {
                system_to(state, conn_id, char_id, &char_name, msg, outbound);
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            }
        }
    }

    pub(super) fn on_request_join_pledge(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        target_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let fail = encode_action_failed();
        let Some((requestor_id, _name, _level, clan_id, privileges)) = actor_info(state, conn_id) else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let target_conn = state.char_to_conn.get(&i64::from(target_id)).copied();
        let Some(target_conn) = target_conn else {
            let bot_id = i64::from(target_id);
            let known_bot = state
                .sessions
                .get(&conn_id)
                .is_some_and(|s| s.known_bots.contains(&bot_id))
                && super::bots::contains_bot_id(&state.sim.living, bot_id);
            if !known_bot {
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let now_ms = state.epoch_now_ms();
            let (clan_opt, accept_err, target_join_expiry) = {
                let Ok(store) = self.store.lock() else {
                    return;
                };
                let target_ch = store.character_by_id(bot_id);
                let target_clan = target_ch.as_ref().map(|c| c.clan_id).unwrap_or(0);
                let target_join_expiry = target_ch
                    .as_ref()
                    .map(|c| c.clan_join_expiry_time)
                    .unwrap_or(0);
                let clan = (clan_id != 0).then(|| store.clan_by_id(clan_id)).flatten();
                let (clan_penalty, member_count, clan_level, dissolving) = match clan.as_ref() {
                    Some(c) => (
                        c.char_penalty_expiry_time,
                        store.fetch_clan_members(c.id).len() as i64,
                        c.level,
                        c.dissolving_expiry_time > 0,
                    ),
                    None => (0, 0, 0, false),
                };
                let err = if dissolving {
                    Some("clan_dissolving")
                } else {
                    check_clan_invite(
                        clan_id != 0,
                        privileges,
                        target_ch.is_some(),
                        bot_id == requestor_id,
                        clan_penalty,
                        target_clan,
                        target_join_expiry,
                        member_count,
                        clan_level,
                        now_ms,
                    )
                    .err()
                    .or_else(|| {
                        check_clan_invite_acceptance(
                            1,
                            true,
                            target_clan == 0,
                            clan_id != 0,
                            privileges,
                            target_join_expiry,
                            member_count,
                            clan_level,
                            now_ms,
                        )
                        .err()
                    })
                };
                (clan, err, target_join_expiry)
            };
            if let Some(code) = accept_err {
                if code == "target_join_cooldown" {
                    let remaining = cooldown_remaining_label(target_join_expiry, now_ms);
                    if let Some((req_id, req_name, _, _, _)) = actor_info(state, conn_id) {
                        system_to(
                            state,
                            conn_id,
                            req_id,
                            &req_name,
                            &format!("Target cannot join a clan for another {remaining}."),
                            outbound,
                        );
                    }
                }
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let Some(clan) = clan_opt else {
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let new_member = {
                let Ok(mut store) = self.store.lock() else {
                    return;
                };
                if !store.add_clan_member(bot_id, clan.id, 0).unwrap_or(false) {
                    None
                } else {
                    store
                        .fetch_clan_members(clan.id)
                        .into_iter()
                        .find(|m| m.id == bot_id)
                }
            };
            let Some(member) = new_member else {
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            super::bots::refresh_bot_clan_view(state, bot_id, clan.id, outbound);
            let add_pkt = encode_pledge_show_member_list_add(
                &member.name,
                member.level,
                member.class_id,
                bot_id as i32,
            );
            for cid in online_clan_conns(state, clan.id) {
                queue_send(&mut state.sessions, cid, &add_pkt, outbound);
            }
            send_pledge_refresh(self, state, conn_id, &clan, false, outbound);
            #[cfg(feature = "bots")]
            super::bots::chatter::joined(state, clan.id, bot_id, outbound);
            return;
        };
        let Some((target_char_id, _tname, _tlvl, target_clan, _)) = actor_info(state, target_conn) else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if state
            .sessions
            .get(&target_conn)
            .is_some_and(|s| super::interaction::is_blocked_from(s, requestor_id))
        {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let now_ms = state.epoch_now_ms();
        let (clan, invite_err, target_join_expiry) = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            let target_join_expiry = store
                .character_by_id(target_char_id)
                .map(|c| c.clan_join_expiry_time)
                .unwrap_or(0);
            let clan = if clan_id != 0 {
                store.clan_by_id(clan_id)
            } else {
                None
            };
            let (clan_penalty, member_count, clan_level, dissolving) = match clan.as_ref() {
                Some(c) => (
                    c.char_penalty_expiry_time,
                    store.fetch_clan_members(c.id).len() as i64,
                    c.level,
                    c.dissolving_expiry_time > 0,
                ),
                None => (0, 0, 0, false),
            };
            let err = if dissolving {
                Some("clan_dissolving")
            } else {
                check_clan_invite(
                    clan_id != 0,
                    privileges,
                    true,
                    target_char_id == requestor_id,
                    clan_penalty,
                    target_clan,
                    target_join_expiry,
                    member_count,
                    clan_level,
                    now_ms,
                )
                .err()
            };
            (clan, err, target_join_expiry)
        };
        if let Some(code) = invite_err {
            if code == "target_join_cooldown" {
                let remaining = cooldown_remaining_label(target_join_expiry, now_ms);
                if let Some((req_id, req_name, _, _, _)) = actor_info(state, conn_id) {
                    system_to(
                        state,
                        conn_id,
                        req_id,
                        &req_name,
                        &format!("Target cannot join a clan for another {remaining}."),
                        outbound,
                    );
                }
            } else if code == "clan_dissolving" {
                if let Some((req_id, req_name, _, _, _)) = actor_info(state, conn_id) {
                    system_to(
                        state,
                        conn_id,
                        req_id,
                        &req_name,
                        "You cannot invite members while your clan is dissolving.",
                        outbound,
                    );
                }
            }
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let Some(clan) = clan else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if let Some(session) = state.sessions.get_mut(&target_conn) {
            session.pending_clan_invite = Some(PendingClanInvite {
                requestor_conn: conn_id,
                requestor_char_id: requestor_id,
                invited_char_id: target_char_id,
                clan_id: clan.id,
            });
        }
        let pkt = encode_ask_join_pledge(requestor_id as i32, &clan.name);
        queue_send(&mut state.sessions, target_conn, &pkt, outbound);
    }

    pub(super) fn on_request_answer_join_pledge(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        answer: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let fail = encode_action_failed();
        let Some((char_id, _name, _level, _clan_id, _privs)) = actor_info(state, conn_id) else {
            return;
        };
        let invite = state
            .sessions
            .get_mut(&conn_id)
            .and_then(|s| s.pending_clan_invite.take());
        let Some(invite) = invite else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if invite.invited_char_id != char_id {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if answer != 1 {
            // The JS server notifies the inviting requestor when the target declines.
            queue_send(&mut state.sessions, invite.requestor_conn, &fail, outbound);
            return;
        }
        let now_ms = state.epoch_now_ms();
        let requestor_info = actor_info(state, invite.requestor_conn);
        let (accept_err, target_join_expiry) = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            let target_char = store.character_by_id(char_id);
            let target_still_clanless = target_char.as_ref().is_some_and(|c| c.clan_id == 0);
            let target_join_expiry = target_char
                .as_ref()
                .map(|c| c.clan_join_expiry_time)
                .unwrap_or(0);
            let (inviter_in_clan, inviter_privs) = requestor_info
                .as_ref()
                .map(|(_, _, _, c, p)| (*c == invite.clan_id, *p))
                .unwrap_or((false, 0));
            let (member_count, clan_level, clan_penalty, dissolving) = store
                .clan_by_id(invite.clan_id)
                .map(|c| {
                    (
                        store.fetch_clan_members(c.id).len() as i64,
                        c.level,
                        c.char_penalty_expiry_time,
                        c.dissolving_expiry_time > 0,
                    )
                })
                .unwrap_or((0, 0, 0, false));
            let err = if dissolving {
                Some("clan_dissolving")
            } else if clan_penalty > now_ms {
                Some("clan_invite_cooldown")
            } else {
                check_clan_invite_acceptance(
                    answer,
                    true,
                    target_still_clanless,
                    inviter_in_clan,
                    inviter_privs,
                    target_join_expiry,
                    member_count,
                    clan_level,
                    now_ms,
                )
                .err()
            };
            (err, target_join_expiry)
        };
        if let Some(code) = accept_err {
            if code == "target_join_cooldown" {
                let remaining = cooldown_remaining_label(target_join_expiry, now_ms);
                if let Some((cid, cname, _, _, _)) = actor_info(state, conn_id) {
                    system_to(
                        state,
                        conn_id,
                        cid,
                        &cname,
                        &format!("You cannot join a clan for another {remaining}."),
                        outbound,
                    );
                }
            }
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let joined = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            let added = store
                .add_clan_member(char_id, invite.clan_id, 0)
                .unwrap_or(false);
            if added {
                store.clan_by_id(invite.clan_id)
            } else {
                None
            }
        };
        let Some(clan) = joined else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let join_pkt = encode_join_pledge(clan.id as i32);
        queue_send(&mut state.sessions, conn_id, &join_pkt, outbound);
        let _ = refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            false,
            false,
            false,
            outbound,
        );
        send_pledge_refresh(self, state, conn_id, &clan, true, outbound);
        let _ = refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            true,
            true,
            false,
            outbound,
        );
        // Notify other online members with PledgeShowMemberListAdd.
        let new_member = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            store
                .fetch_clan_members(clan.id)
                .into_iter()
                .find(|m| m.id == char_id)
        };
        if let Some(member) = new_member {
            let add_pkt = encode_pledge_show_member_list_add(
                &member.name,
                member.level,
                member.class_id,
                char_id as i32,
            );
            for cid in online_clan_conns(state, clan.id) {
                if cid != conn_id {
                    queue_send(&mut state.sessions, cid, &add_pkt, outbound);
                }
            }
            broadcast_pledge_member_list_update(
                state,
                clan.id,
                &member.name,
                member.level,
                member.class_id,
                char_id as i32,
                outbound,
            );
        }
        let status_pkt = encode_pledge_status_changed(
            char_id as i32,
            clan.id as i32,
            clan.crest_id,
            clan.ally_id as i32,
            clan.ally_crest_id,
            clan.crest_large_id,
        );
        broadcast_to_player_and_viewers(state, conn_id, &status_pkt, outbound);
    }

    pub(super) fn on_request_pledge_member_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let fail = encode_action_failed();
        let Some((char_id, _name, level, clan_id, _)) = actor_info(state, conn_id) else {
            return;
        };
        if clan_id == 0 {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let now_ms = state.epoch_now_ms() as u64;
        let (info_pkt, all_pkt) = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            let Some(clan) = store.clan_by_id(clan_id) else {
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            (
                build_pledge_info_packet(&store, state, &clan, now_ms),
                build_pledge_member_list_all_packet(&store, state, &clan, char_id, level),
            )
        };
        queue_send(&mut state.sessions, conn_id, &info_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &all_pkt, outbound);
    }

    pub(super) fn on_request_withdrawal_pledge(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let fail = encode_action_failed();
        let Some((char_id, _name, _level, clan_id, _)) = actor_info(state, conn_id) else {
            return;
        };
        if clan_id == 0 {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let is_leader = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            store
                .clan_by_id(clan_id)
                .is_some_and(|c| c.leader_id == char_id)
        };
        let now_ms = state.epoch_now_ms();
        let Ok(exit) = check_clan_exit("leave", true, is_leader, is_leader, true, true, now_ms)
        else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let removed = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            store
                .remove_clan_member_with_penalty(char_id, clan_id, exit.join_expiry, None)
                .unwrap_or(false)
        };
        if !removed {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if let Some(actor) = session.actor.as_mut() {
                actor.clan_id = 0;
                actor.clan_privileges = 0;
            }
        }
        let del_all = encode_pledge_show_member_list_delete_all();
        queue_send(&mut state.sessions, conn_id, &del_all, outbound);
        let status_pkt = encode_pledge_status_changed(char_id as i32, 0, 0, 0, 0, 0);
        broadcast_to_player_and_viewers(state, conn_id, &status_pkt, outbound);
        let _ = refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            true,
            true,
            false,
            outbound,
        );
        let del_member = {
            let name = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref().map(|a| a.name.clone()))
                .unwrap_or_default();
            encode_pledge_show_member_list_delete(&name)
        };
        for cid in online_clan_conns(state, clan_id) {
            queue_send(&mut state.sessions, cid, &del_member, outbound);
        }
    }

    /// Handles `RequestPledgeInfo` (`0x66`): replies `PledgeInfo` (`0x83`) for the
    /// requested clan id, or `ActionFailed` when no such clan exists.
    pub(super) fn on_request_pledge_info(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        clan_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.phase == ConnPhase::InWorld)
        {
            return;
        }
        let pkt = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            store
                .clan_by_id(i64::from(clan_id))
                .map(|clan| encode_pledge_info(clan.id as i32, &clan.name, &clan.ally_name))
        };
        match pkt {
            Some(pkt) => queue_send(&mut state.sessions, conn_id, &pkt, outbound),
            None => {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
        }
    }

    /// Handles `RequestPledgeCrest` (`0x68`): serves a stored pledge crest blob
    /// (`PledgeCrest` `0x6c`), converting legacy BMP rows to DXT1 DDS on read,
    /// or `ActionFailed` when the crest does not exist.
    pub(super) fn on_request_pledge_crest(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        crest_id: i32,
        _clan_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.phase == ConnPhase::InWorld)
        {
            return;
        }
        let crest = if crest_id > 0 {
            let Ok(store) = self.store.lock() else {
                return;
            };
            store
                .fetch_clan_crest(crest_id)
                .filter(|crest| crest.kind == "pledge")
        } else {
            None
        };
        match crest {
            Some(crest) => {
                let wire_data = client_crest_data(&crest.data);
                let pkt = encode_pledge_crest(crest.id, &wire_data);
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            }
            None => {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
        }
    }

    /// Handles `ExRequestPledgeEmblem` (`0xd0:0x0010`): replies `ExPledgeCrest`
    /// (`0xfe:0x0028`) with stored large emblem bytes (`kind == "pledge_large"`),
    /// or the zero-length missing reply when absent.
    pub(super) fn on_request_pledge_emblem(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        crest_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((_char_id, _name, _level, viewer_clan_id, _privs)) = actor_info(state, conn_id)
        else {
            return;
        };
        let crest = if crest_id > 0 {
            let Ok(store) = self.store.lock() else {
                return;
            };
            store
                .fetch_clan_crest(crest_id)
                .filter(|c| c.kind == "pledge_large")
        } else {
            None
        };
        let pkt = match crest {
            Some(c) => {
                let wire_data = client_crest_data(&c.data);
                encode_ex_pledge_crest(c.clan_id as i32, c.id, &wire_data)
            }
            None => encode_ex_pledge_crest_missing(viewer_clan_id as i32, crest_id),
        };
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    /// Handles `ExSetPledgeEmblem` (`0xd0:0x0011`): stores (`<= 3072B`) or clears (`0B`)
    /// the clan's large emblem and broadcasts `PledgeStatusChanged` (`0xcd`).
    pub(super) fn on_request_set_pledge_emblem(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outcome: SetPledgeEmblemOutcome,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let fail = encode_action_failed();
        let Some((_char_id, _name, _level, clan_id, privileges)) = actor_info(state, conn_id) else {
            return;
        };
        let data: Vec<u8> = match outcome {
            SetPledgeEmblemOutcome::Empty => Vec::new(),
            SetPledgeEmblemOutcome::Valid(bytes) => bytes,
            SetPledgeEmblemOutcome::TooLarge { .. } => {
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
        };
        if check_set_clan_crest(clan_id != 0, privileges, false, i32::MAX, data.len()).is_err() {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let clan_ok = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            store.clan_by_id(clan_id).is_some_and(|clan| {
                check_set_clan_crest(
                    true,
                    privileges,
                    clan.dissolving_expiry_time > 0,
                    clan.level,
                    data.len(),
                )
                .is_ok()
            })
        };
        if !clan_ok {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let stored = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            store.set_clan_large_crest(clan_id, &data).is_ok()
        };
        if !stored {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let now_ms = state.epoch_now_ms();
        let (clan, info_pkt, leader_id) = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            let Some(clan) = store.clan_by_id(clan_id) else {
                return;
            };
            let pkt = build_pledge_info_packet(&store, state, &clan, now_ms.max(0) as u64);
            let lid = clan.leader_id;
            (clan, pkt, lid)
        };
        for cid in online_clan_conns(state, clan_id) {
            queue_send(&mut state.sessions, cid, &info_pkt, outbound);
            broadcast_relation_changed_for(state, cid, clan_id, Some(leader_id), outbound);
        }
        broadcast_pledge_status_changed_for_clan(state, &clan, outbound);
    }

    /// Handles `RequestJoinAlly` (`0x82`): resolves the target online character and sends `AskJoinAlly` (`0xa8`).
    pub(super) fn on_request_join_ally(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        target_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(target_name) = state
            .char_to_conn
            .get(&i64::from(target_id))
            .and_then(|&cid| state.sessions.get(&cid))
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| a.name.clone()))
        else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        invite_clan_to_alliance(self, state, conn_id, &target_name, outbound);
    }

    /// Handles `RequestAnswerJoinAlly` (`0x83`): accepts (`1`) or declines a pending alliance invite.
    pub(super) fn on_request_answer_join_ally(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        answer: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        answer_alliance_invite(self, state, conn_id, answer, outbound);
    }

    /// Handles `RequestWithdrawalAlly` (`0x84`): voluntary withdrawal of a non-leader clan.
    pub(super) fn on_request_withdrawal_ally(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        leave_alliance(self, state, conn_id, outbound);
    }

    /// Handles `RequestOustAlly` (`0x85`): removes a member clan and starts the dual 24h penalty.
    pub(super) fn on_request_oust_ally(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        name: String,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        oust_alliance_clan(self, state, conn_id, &name, outbound);
    }

    /// Handles `RequestDismissAlly` (`0x86`): dissolves the alliance and starts the 10-day cooldown.
    pub(super) fn on_request_dismiss_ally(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        dismiss_alliance(self, state, conn_id, outbound);
    }

    /// Handles `RequestSetAllyCrest` (`0x87`): uploads (`<= 3072B`) or clears (`0B`) the alliance crest.
    pub(super) fn on_request_set_ally_crest(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outcome: SetPledgeCrestOutcome,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let SetPledgeCrestOutcome::Valid { data, .. } = outcome else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let bytes = (!data.is_empty()).then_some(data.as_slice());
        set_alliance_crest_bytes(self, state, conn_id, bytes, false, outbound);
    }

    /// Handles `RequestAllyCrest` (`0x88`): replies `AllyCrest` (`0xae`) for `kind == "ally"` rows only.
    pub(super) fn on_request_ally_crest(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        crest_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.phase == ConnPhase::InWorld)
        {
            return;
        }
        let crest = if crest_id > 0 {
            let Ok(store) = self.store.lock() else {
                return;
            };
            store
                .fetch_clan_crest(crest_id)
                .filter(|crest| crest.kind == "ally")
        } else {
            None
        };
        match crest {
            Some(crest) => {
                let wire_data = client_crest_data(&crest.data);
                let pkt = encode_ally_crest(crest.id, &wire_data);
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            }
            None => {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            }
        }
    }

    /// Handles `RequestAllyInfo` (`0x8e`): emits C4 `AllianceInfo` (`0xb4`) and
    /// `SystemMessage` (`0x64`) alliance summary lines (`491..=501`).
    pub(super) fn on_request_ally_info(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((_char_id, _char_name, _level, clan_id, _privs)) = actor_info(state, conn_id) else {
            return;
        };
        let packets: Option<Vec<Vec<u8>>> = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            let Some(clan) = store.clan_by_id(clan_id) else {
                drop(store);
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            };
            let Some(ally) = store.alliance_by_id(clan.ally_id) else {
                drop(store);
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            };
            let member_ids = store.alliance_member_clans(ally.id);
            let mut clan_rows = Vec::with_capacity(member_ids.len());
            let mut total_members: i32 = 0;
            let mut total_online: i32 = 0;
            let mut leader_clan_name = String::new();
            let mut leader_char_name = String::new();
            for mid in member_ids {
                if let Some(mc) = store.clan_by_id(mid) {
                    let members = store.fetch_clan_members(mc.id);
                    let m_total = i32::try_from(members.len()).unwrap_or(i32::MAX);
                    let m_online = i32::try_from(
                        members
                            .iter()
                            .filter(|m| state.char_to_conn.contains_key(&m.id))
                            .count(),
                    )
                    .unwrap_or(i32::MAX);
                    total_members = total_members.saturating_add(m_total);
                    total_online = total_online.saturating_add(m_online);
                    let mc_leader_name = members
                        .iter()
                        .find(|m| m.id == mc.leader_id)
                        .map(|m| m.name.clone())
                        .unwrap_or_default();
                    if mc.id == ally.leader_clan_id {
                        leader_clan_name.clone_from(&mc.name);
                        leader_char_name.clone_from(&mc_leader_name);
                    }
                    clan_rows.push((mc.name, mc.crest_id, mc.level, mc_leader_name, m_total, m_online));
                }
            }
            let clan_total = i32::try_from(clan_rows.len()).unwrap_or(i32::MAX);
            let mut out = Vec::with_capacity(7 + clan_rows.len() * 5);
            if clan_rows.is_empty() {
                out.push(encode_alliance_info_empty(
                    &ally.name,
                    total_members,
                    total_online,
                    &leader_clan_name,
                    &leader_char_name,
                ));
            } else {
                let ally_entries: Vec<AllianceClanEntry<'_>> = clan_rows
                    .iter()
                    .map(|(cname, crest_id, level, lname, m_total, m_online)| AllianceClanEntry {
                        clan_name: cname,
                        crest_id: *crest_id,
                        level: *level,
                        leader_name: lname,
                        member_count: *m_total,
                        online_count: *m_online,
                    })
                    .collect();
                out.push(encode_alliance_info(&AllianceInfo {
                    ally_name: &ally.name,
                    total_members,
                    online_members: total_online,
                    leader_clan_name: &leader_clan_name,
                    leader_name: &leader_char_name,
                    clans: &ally_entries,
                }));
            }
            out.push(encode_console_text(491, &[]));
            out.push(encode_console_text(492, &[ConsoleParam::Text(&ally.name)]));
            out.push(encode_console_text(
                493,
                &[
                    ConsoleParam::Int {
                        kind: 1,
                        value: total_online,
                    },
                    ConsoleParam::Int {
                        kind: 1,
                        value: total_members,
                    },
                ],
            ));
            out.push(encode_console_text(
                494,
                &[
                    ConsoleParam::Text(&leader_clan_name),
                    ConsoleParam::Text(&leader_char_name),
                ],
            ));
            out.push(encode_console_text(
                495,
                &[ConsoleParam::Int {
                    kind: 1,
                    value: clan_total,
                }],
            ));
            out.push(encode_console_text(496, &[]));
            for (cname, _crest_id, level, lname, _m_total, _m_online) in &clan_rows {
                out.push(encode_console_text(497, &[ConsoleParam::Text(cname)]));
                out.push(encode_console_text(498, &[ConsoleParam::Text(lname)]));
                out.push(encode_console_text(
                    499,
                    &[ConsoleParam::Int {
                        kind: 1,
                        value: *level,
                    }],
                ));
                out.push(encode_console_text(500, &[]));
            }
            out.push(encode_console_text(501, &[]));
            Some(out)
        };
        if let Some(pkts) = packets {
            for pkt in pkts {
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            }
        }
    }

    /// Handles `RequestSetPledgeCrest` (`0x53`): validates the upload (privilege,
    /// dissolving state, level `>= 3`, `<= 3072` bytes), stores the crest and
    /// broadcasts `PledgeShowInfoUpdate` to online clan members.
    pub(super) fn on_request_set_pledge_crest(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outcome: SetPledgeCrestOutcome,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let fail = encode_action_failed();
        let Some((_char_id, _name, _level, clan_id, privileges)) = actor_info(state, conn_id) else {
            return;
        };
        let SetPledgeCrestOutcome::Valid { data, .. } = outcome else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if check_set_clan_crest(clan_id != 0, privileges, false, i32::MAX, data.len()).is_err() {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let now_ms = state.epoch_now_ms();
        let clan_ok = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            store.clan_by_id(clan_id).is_some_and(|clan| {
                check_set_clan_crest(
                    true,
                    privileges,
                    clan.dissolving_expiry_time > 0,
                    clan.level,
                    data.len(),
                )
                .is_ok()
            })
        };
        if !clan_ok {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let stored = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            store.set_clan_crest(clan_id, &data).is_ok()
        };
        if !stored {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        // JS RequestSetPledgeCrest: PledgeShowInfoUpdate to the uploader plus
        // broadcastAppearance to every online clan member (UserInfo, viewer
        // CharInfo and RelationChanged) so the new crest id reaches UserInfo and
        // CharInfo fields immediately.
        let (clan, info_pkt, clan_conns, leader_id) = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            let Some(clan) = store.clan_by_id(clan_id) else {
                return;
            };
            let pkt = build_pledge_info_packet(&store, state, &clan, now_ms.max(0) as u64);
            let conns = online_clan_conns(state, clan_id);
            let lid = clan.leader_id;
            (clan, pkt, conns, lid)
        };
        for cid in clan_conns {
            queue_send(&mut state.sessions, cid, &info_pkt, outbound);
            let _ = refresh_actor_equipment_and_stats(
                &self.world_data,
                &self.store,
                state,
                cid,
                true,
                true,
                false,
                outbound,
            );
            broadcast_relation_changed_for(state, cid, clan_id, Some(leader_id), outbound);
        }
        broadcast_pledge_status_changed_for_clan(state, &clan, outbound);
    }

    /// Handles `RequestGiveNickName` (`0x55`): clan members with `CP_CL_GIVE_TITLE`
    /// in a level `>= 3` clan set an online member's or simulated bot's title.
    pub(super) fn on_request_give_nick_name(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        name: String,
        title: String,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let fail = encode_action_failed();
        let Some((_char_id, _actor_name, _level, clan_id, privileges)) = actor_info(state, conn_id)
        else {
            return;
        };
        if check_set_clan_title(clan_id != 0, privileges, i32::MAX, true, &title).is_err() {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let (target_member, clan_leader_id) = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            let Some(clan) = store.clan_by_id(clan_id) else {
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            if check_set_clan_title(true, privileges, clan.level, true, &title).is_err() {
                (None, clan.leader_id)
            } else {
                (
                    store
                        .fetch_clan_members(clan_id)
                        .into_iter()
                        .find(|member| member.name.eq_ignore_ascii_case(name.trim())),
                    clan.leader_id,
                )
            }
        };
        let Some(member) = target_member else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        #[cfg(feature = "bots")]
        if member.is_bot
            && let Some(&i) = state.sim.living.by_id.get(&member.id)
            && state.sim.living.bots[i].clan_id == clan_id
        {
            let updated = self.store.lock().is_ok_and(|mut store| {
                store.give_bot_title(clan_id, _char_id, member.id, &title).unwrap_or(false)
            });
            if updated {
                super::bots::bot_visibility::refresh_bot_title(state, member.id, &title, outbound);
            } else {
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
            return;
        }
        let target_conn = online_clan_member_conn(state, member.id, clan_id);
        let Some(target_conn) = target_conn else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let updated = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            store.set_character_title(member.id, &title).unwrap_or(false)
        };
        if !updated {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        // UserInfo to the target, CharInfo to the target's viewers, plus NicknameChanged (0xcc).
        let _ = refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            target_conn,
            true,
            true,
            false,
            outbound,
        );
        let nick_pkt = encode_nickname_changed(member.id as i32, &title);
        broadcast_to_player_and_viewers(state, target_conn, &nick_pkt, outbound);
        broadcast_pledge_member_list_update(
            state,
            clan_id,
            &member.name,
            member.level,
            member.class_id,
            member.id as i32,
            outbound,
        );
        broadcast_relation_changed_for(
            state,
            target_conn,
            clan_id,
            Some(clan_leader_id),
            outbound,
        );
    }

    /// Handles `RequestPledgePower` (`0xc0`): action 1 queries own privileges,
    /// action 2 queries a member's privileges (leader only), action 3 updates a
    /// member's privileges (leader only).
    pub(super) fn on_request_pledge_power(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        parsed: Option<(i32, i32, i32)>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let fail = encode_action_failed();
        let Some((char_id, _name, _level, clan_id, privileges)) = actor_info(state, conn_id) else {
            return;
        };
        let Some((member_id, action, privileges_arg)) = parsed else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if clan_id == 0 {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let Some(clan) = ({
            let Ok(store) = self.store.lock() else {
                return;
            };
            store.clan_by_id(clan_id)
        }) else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        match action {
            1 => {
                let pkt = encode_manage_pledge_power(privileges);
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            }
            2 => {
                if clan.leader_id != char_id {
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                let Some(target_conn) = online_clan_member_conn(state, i64::from(member_id), clan_id)
                else {
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                };
                let Some(target_privileges) = state
                    .sessions
                    .get(&target_conn)
                    .and_then(|s| s.actor.as_ref().map(|a| a.clan_privileges))
                else {
                    return;
                };
                let pkt = encode_manage_pledge_power(target_privileges);
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            }
            3 => {
                if clan.leader_id != char_id
                    || privileges_arg < 0
                    || i64::from(member_id) == char_id
                {
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                let Some(target_conn) = online_clan_member_conn(state, i64::from(member_id), clan_id)
                else {
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                };
                let Ok(value) = check_set_clan_privileges(
                    clan.leader_id == char_id,
                    true,
                    i64::from(member_id) == char_id,
                    true,
                    f64::from(privileges_arg),
                ) else {
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                };
                let updated = {
                    let Ok(mut store) = self.store.lock() else {
                        return;
                    };
                    store
                        .set_character_clan_privileges(i64::from(member_id), value)
                        .unwrap_or(false)
                };
                if !updated {
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                let _ = refresh_actor_equipment_and_stats(
                    &self.world_data,
                    &self.store,
                    state,
                    target_conn,
                    true,
                    false,
                    false,
                    outbound,
                );
                let (info_pkt, updated_member) = {
                    let Ok(store) = self.store.lock() else {
                        return;
                    };
                    let Some(clan) = store.clan_by_id(clan_id) else {
                        return;
                    };
                    let m = store
                        .fetch_clan_members(clan_id)
                        .into_iter()
                        .find(|m| m.id == i64::from(member_id));
                    (
                        build_pledge_info_packet(&store, state, &clan, state.epoch_now_ms().max(0) as u64),
                        m,
                    )
                };
                queue_send(&mut state.sessions, target_conn, &info_pkt, outbound);
                if let Some(m) = updated_member {
                    broadcast_pledge_member_list_update(
                        state,
                        clan_id,
                        &m.name,
                        m.level,
                        m.class_id,
                        m.id as i32,
                        outbound,
                    );
                }
            }
            _ => {
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
        }
    }

    /// Handles `RequestOustPledgeMember` (`0x27`): the clan leader removes an online
    /// member; the member's actor loses clan state and all online members receive
    /// `PledgeShowMemberListDelete` + `PledgeShowInfoUpdate`.
    pub(super) fn on_request_oust_pledge_member(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        name: String,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let fail = encode_action_failed();
        let Some((char_id, _actor_name, _level, clan_id, _privileges)) = actor_info(state, conn_id)
        else {
            return;
        };
        if clan_id == 0 {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let Some(clan) = ({
            let Ok(store) = self.store.lock() else {
                return;
            };
            store.clan_by_id(clan_id)
        }) else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let now_ms = state.epoch_now_ms();
        if check_clan_exit(
            "oust",
            true,
            false,
            clan.leader_id == char_id,
            false,
            true,
            now_ms,
        )
        .is_err()
        {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let Some(member) = ({
            let Ok(store) = self.store.lock() else {
                return;
            };
            store
                .fetch_clan_members(clan_id)
                .into_iter()
                .find(|member| member.name.eq_ignore_ascii_case(name.trim()))
        }) else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let Ok(exit) = check_clan_exit(
            "oust",
            true,
            false,
            true,
            member.id == char_id,
            true,
            now_ms,
        ) else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let clan_penalty_expiry = clan_oust_penalty_expiry(now_ms);
        let removed = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            store
                .remove_clan_member_with_penalty(
                    member.id,
                    clan_id,
                    exit.join_expiry,
                    Some(clan_penalty_expiry),
                )
                .unwrap_or(false)
        };
        if !removed {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let target_conn = online_clan_member_conn(state, member.id, clan_id);
        if let Some(target_conn) = target_conn {
            let _ = refresh_actor_equipment_and_stats(
                &self.world_data,
                &self.store,
                state,
                target_conn,
                true,
                true,
                false,
                outbound,
            );
            let delete_pkt = encode_pledge_show_member_list_delete(&member.name);
            queue_send(&mut state.sessions, target_conn, &delete_pkt, outbound);
            let status_pkt = encode_pledge_status_changed(member.id as i32, 0, 0, 0, 0, 0);
            broadcast_to_player_and_viewers(state, target_conn, &status_pkt, outbound);
            broadcast_relation_changed_for(state, target_conn, 0, None, outbound);
        } else if super::bots::contains_bot_id(&state.sim.living, member.id) {
            super::bots::refresh_bot_clan_view(state, member.id, 0, outbound);
        }

        let (info_pkt, remaining_conns) = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            let Some(updated_clan) = store.clan_by_id(clan_id) else {
                return;
            };
            (
                build_pledge_info_packet(
                    &store,
                    state,
                    &updated_clan,
                    state.epoch_now_ms().max(0) as u64,
                ),
                online_clan_conns(state, clan_id),
            )
        };
        let delete_pkt = encode_pledge_show_member_list_delete(&member.name);
        for cid in remaining_conns {
            queue_send(&mut state.sessions, cid, &delete_pkt, outbound);
            queue_send(&mut state.sessions, cid, &info_pkt, outbound);
        }
    }
}

fn online_clan_member_conn(state: &WorldState, char_id: i64, clan_id: i64) -> Option<u64> {
    let conn_id = state.char_to_conn.get(&char_id).copied()?;
    state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| s.actor.as_ref())
        .filter(|actor| actor.char_id == char_id && actor.clan_id == clan_id)
        .map(|_| conn_id)
}

/// Sends `RelationChanged` (`0xce`) for `conn_id`'s actor to all known actors.
/// `clan_leader` is `Some(leader_id)` while the target is in a clan, `None` after
/// removal; the mask carries the C4 clan-member / clan-leader bits.
pub(super) fn broadcast_relation_changed_for(
    state: &mut WorldState,
    conn_id: u64,
    target_clan_id: i64,
    clan_leader: Option<i64>,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, karma, pvp_flag, neighbors)) = state.sessions.get(&conn_id).and_then(|s| {
        let actor = s.actor.as_ref()?;
        Some((
            actor.char_id,
            actor.karma,
            actor.pvp_flag,
            s.known_actors.iter().copied().collect::<Vec<_>>(),
        ))
    }) else {
        return;
    };
    let base_relation = match clan_leader {
        Some(leader_id) => relation_mask_for_target(target_clan_id, char_id, leader_id),
        None => 0,
    };
    let (actor_x, actor_y, actor_z) = state
        .hot_world
        .get_entity(char_id as u32)
        .map(|snap| (f64::from(snap.x), f64::from(snap.y), f64::from(snap.z)))
        .unwrap_or((0.0, 0.0, 0.0));
    for other_id in neighbors {
        let Some(&other_conn) = state.char_to_conn.get(&other_id) else {
            continue;
        };
        // C4 RelationChanged is viewer-dependent for active-siege participants:
        // 0x800 ally / 0x1000 enemy bits (JS Siege/Runtime.relation) and the
        // siege-enemy auto-attackable flag.
        let (siege_bits, siege_enemy, war_bits, war_attackable) = match state
            .sessions
            .get(&other_conn)
            .and_then(|session| session.actor.as_ref())
        {
            Some(viewer) => {
                let (viewer_x, viewer_y, viewer_z) = state
                    .hot_world
                    .get_entity(viewer.char_id as u32)
                    .map(|snap| (f64::from(snap.x), f64::from(snap.y), f64::from(snap.z)))
                    .unwrap_or((0.0, 0.0, 0.0));
                let (war_bits, war_attackable) =
                    clan_war_relation_for_viewer(state, viewer.clan_id, target_clan_id);
                (
                    super::siege::relation_bits(
                        state,
                        target_clan_id,
                        actor_x,
                        actor_y,
                        actor_z,
                        Some((viewer.clan_id, viewer_x, viewer_y, viewer_z)),
                    ),
                    super::siege::siege_enemies(
                        state,
                        target_clan_id,
                        actor_x,
                        actor_y,
                        actor_z,
                        viewer.clan_id,
                        viewer_x,
                        viewer_y,
                        viewer_z,
                    ),
                    war_bits,
                    war_attackable,
                )
            }
            None => (0, false, 0, false),
        };
        let relation = base_relation | siege_bits | war_bits;
        let auto_attackable = i32::from(
            siege_enemy
                || l2_c4_rules_core::pvp::is_auto_attackable(
                    l2_c4_rules_core::pvp::AutoAttackableInput {
                        mutual_war: war_attackable,
                        karma,
                        pvp_flag,
                        ..l2_c4_rules_core::pvp::AutoAttackableInput::default()
                    },
                ),
        );
        let pkt =
            encode_relation_changed(char_id as i32, relation, auto_attackable, karma, pvp_flag);
        queue_send(&mut state.sessions, other_conn, &pkt, outbound);
    }
}

/// Keeps `encode_pledge_show_member_list_update` referenced for future live updates.
#[allow(dead_code)]
fn _unused_update(name: &str, level: i32, class_id: i32, online_object_id: i32) -> Vec<u8> {
    encode_pledge_show_member_list_update(name, level, class_id, online_object_id)
}

/// Keep `PLEDGE_ALL_HEADER_INTS` asserted so the encoder layout cannot drift silently.
#[allow(dead_code)]
const _: () = assert!(PLEDGE_ALL_HEADER_INTS == 9);

/// A legacy-sized 8-bit paletted BMP crest row (36x24, 16-colour palette, 982
/// bytes, matching the autonomous crest rows that predate DDS uploads).
#[cfg(test)]
pub(super) fn legacy_bmp_crest_fixture() -> Vec<u8> {
    let width = 36usize;
    let height = 24usize;
    let palette_entries = 16usize;
    let pixel_offset = 54 + palette_entries * 4;
    let pixel_bytes = width * height;
    let file_len = pixel_offset + pixel_bytes;
    let mut bmp = vec![0u8; file_len];
    bmp[0..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&(file_len as u32).to_le_bytes());
    bmp[10..14].copy_from_slice(&(pixel_offset as u32).to_le_bytes());
    bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&(width as i32).to_le_bytes());
    bmp[22..26].copy_from_slice(&(height as i32).to_le_bytes());
    bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
    bmp[28..30].copy_from_slice(&8u16.to_le_bytes());
    bmp[30..34].copy_from_slice(&0u32.to_le_bytes());
    bmp[34..38].copy_from_slice(&(pixel_bytes as u32).to_le_bytes());
    for index in 0..palette_entries {
        let at = 54 + index * 4;
        let i = index as u8;
        bmp[at] = i.wrapping_mul(12);
        bmp[at + 1] = 200u8.wrapping_sub(i.wrapping_mul(8));
        bmp[at + 2] = 255u8.wrapping_sub(i.wrapping_mul(10));
        bmp[at + 3] = 0;
    }
    for y in 0..height {
        for x in 0..width {
            bmp[pixel_offset + y * width + x] = ((x / 4 + y / 4) % palette_entries) as u8;
        }
    }
    bmp
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn crest_bytes_convert_legacy_bmp_and_passthrough_other_payloads() {
        let bmp = legacy_bmp_crest_fixture();
        assert_eq!(bmp.len(), 982, "legacy-sized BMP row");
        assert_eq!(&bmp[0..2], b"BM");

        let dds = bmp_to_dxt1_dds(&bmp).expect("legacy BMP fixture must be convertible");
        assert!(dds.starts_with(b"DDS "), "converted payload is a DXT1 DDS");
        // 36x24 pads to 64x32: 128-byte DDS header + 64*32/2 DXT1 bytes.
        assert_eq!(dds.len(), 128 + (64 * 32) / 2);
        assert_eq!(&dds[84..88], b"DXT1");
        assert_eq!(u32::from_le_bytes([dds[16], dds[17], dds[18], dds[19]]), 64);
        assert_eq!(u32::from_le_bytes([dds[12], dds[13], dds[14], dds[15]]), 32);
        assert_eq!(client_crest_data(&bmp), dds);

        // DDS uploads, short/non-BMP payloads and empty payloads stay byte-exact.
        let dds_upload = b"DDS wave1-crest".to_vec();
        assert_eq!(client_crest_data(&dds_upload), dds_upload);
        let short = b"short".to_vec();
        assert_eq!(client_crest_data(&short), short);
        let empty: Vec<u8> = Vec::new();
        assert_eq!(client_crest_data(&empty), empty);

        // Malformed BMP (24bpp) falls back to the original bytes unchanged.
        let mut invalid_bpp = bmp.clone();
        invalid_bpp[28..30].copy_from_slice(&24u16.to_le_bytes());
        assert_eq!(client_crest_data(&invalid_bpp), invalid_bpp);
        // Truncated BMP also passes through unchanged.
        let truncated = bmp[..500].to_vec();
        assert_eq!(client_crest_data(&truncated), truncated);
    }

    pub(in crate::game_server) struct ClanTestDir(pub(in crate::game_server) std::path::PathBuf);

    impl ClanTestDir {
        fn new(tag: &str) -> Self {
            static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2_clan_test_{tag}_{}_{}",
                std::process::id(),
                n
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for ClanTestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub(in crate::game_server) fn setup_clan_runtime(tag: &str) -> (ClanTestDir, GameRuntime) {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let temp = ClanTestDir::new(tag);
        let (mut store, _) = WorldStore::open(&temp.0.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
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
        (temp, runtime)
    }

    pub(in crate::game_server) fn spawn_clan_player(
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
        account: &str,
        name: &str,
        level: i32,
    ) -> i64 {
        let ch = {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account(account, "test").unwrap();
            st.create_character(NewCharacterSpec {
                username: account.to_string(),
                name: name.to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level,
                hp: 200.0,
                max_hp: 200.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap()
        };
        let (_, view) = build_user_info_and_view(&ch, &runtime.world_data, 0);
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.username = Some(account.to_string());
        session.selected_char_id = Some(ch.id);
        session.actor = Some(view);
        state.sessions.insert(conn_id, session);
        state.char_to_conn.insert(ch.id, conn_id);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: ch.id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 200.0,
            max_hp: 200.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 50.0,
            max_cp: 50.0,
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
        });
        ch.id
    }

    fn pkts_for(outbound: &[OutboundCmd], conn_id: u64) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(cid, framed) if *cid == conn_id => {
                    unframe_body(framed).ok().map(|b| b.to_vec())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn clan_join_cooldown_persists_enforces_and_expires() {
        let (_temp, runtime) = setup_clan_runtime("cooldown");
        let mut state = runtime.state.lock().unwrap();
        let leader = spawn_clan_player(&runtime, &mut state, 1, "headless_1", "ClanLead", 20);
        let member = spawn_clan_player(&runtime, &mut state, 2, "headless_2", "ClanMate", 20);
        let other = spawn_clan_player(&runtime, &mut state, 3, "headless_3", "ClanOust", 20);

        let clan_id = {
            let mut st = runtime.store.lock().unwrap();
            let clan = st.create_clan("CoolClan", leader).unwrap();
            assert!(st.add_clan_member(member, clan.id, 0).unwrap());
            assert!(st.add_clan_member(other, clan.id, 0).unwrap());
            clan.id
        };
        for (cid, char_id) in [(1, leader), (2, member), (3, other)] {
            let _ = refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                cid,
                false,
                false,
                false,
                &mut Vec::new(),
            );
            assert_eq!(state.sessions[&cid].actor.as_ref().unwrap().clan_id, clan_id);
            let _ = char_id;
        }

        let now_before = state.epoch_now_ms();
        let five_days_ms = 5 * DAY_MS;
        // 1. Voluntary withdrawal writes 5d clanJoinExpiryTime and does NOT set clan charPenaltyExpiryTime.
        let mut out = Vec::new();
        runtime.on_request_withdrawal_pledge(&mut state, 2, &mut out);
        let exp_withdraw = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(member)
            .unwrap()
            .clan_join_expiry_time;
        assert!(
            exp_withdraw >= now_before + five_days_ms - 5_000
                && exp_withdraw <= now_before + five_days_ms + 5_000,
            "withdrawal must persist 5d clanJoinExpiryTime, got {exp_withdraw}"
        );
        assert_eq!(
            runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().char_penalty_expiry_time,
            0,
            "voluntary leave must not penalize the clan"
        );

        // 2. Oust writes 5d clanJoinExpiryTime AND 5d clan charPenaltyExpiryTime atomically.
        let oust_before = state.epoch_now_ms();
        out.clear();
        runtime.on_request_oust_pledge_member(&mut state, 1, "ClanOust".to_string(), &mut out);
        let exp_oust = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(other)
            .unwrap()
            .clan_join_expiry_time;
        let clan_pen = runtime
            .store
            .lock()
            .unwrap()
            .clan_by_id(clan_id)
            .unwrap()
            .char_penalty_expiry_time;
        assert!(
            exp_oust >= oust_before + five_days_ms - 5_000
                && exp_oust <= oust_before + five_days_ms + 5_000,
            "oust must persist 5d clanJoinExpiryTime, got {exp_oust}"
        );
        assert!(
            clan_pen >= oust_before + five_days_ms - 5_000
                && clan_pen <= oust_before + five_days_ms + 5_000,
            "oust must persist 5d clan charPenaltyExpiryTime, got {clan_pen}"
        );

        // 3. Active cooldown blocks invite, acceptance, and clan creation (plus clan-side penalty blocks fresh player).
        let fresh = spawn_clan_player(&runtime, &mut state, 4, "headless_4", "ClanFresh", 20);
        out.clear();
        runtime.on_request_join_pledge(&mut state, 1, fresh as i32, &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p[0] == 0x25));
        assert!(
            state.sessions[&4].pending_clan_invite.is_none(),
            "clan oust penalty must block inviting a fresh player"
        );
        state.sessions.get_mut(&4).unwrap().pending_clan_invite = Some(PendingClanInvite {
            requestor_conn: 1,
            requestor_char_id: leader,
            invited_char_id: fresh,
            clan_id,
        });
        out.clear();
        runtime.on_request_answer_join_pledge(&mut state, 4, 1, &mut out);
        assert_eq!(runtime.store.lock().unwrap().character_by_id(fresh).unwrap().clan_id, 0);

        out.clear();
        runtime.on_request_join_pledge(&mut state, 1, member as i32, &mut out);
        let inv_pkts = pkts_for(&out, 1);
        assert!(inv_pkts.iter().any(|p| p[0] == 0x25), "invite rejected with ActionFailed");
        assert!(
            state.sessions[&2].pending_clan_invite.is_none(),
            "cooldown target must not receive pending invite"
        );

        state.sessions.get_mut(&2).unwrap().pending_clan_invite = Some(PendingClanInvite {
            requestor_conn: 1,
            requestor_char_id: leader,
            invited_char_id: member,
            clan_id,
        });
        out.clear();
        runtime.on_request_answer_join_pledge(&mut state, 2, 1, &mut out);
        assert_eq!(
            runtime.store.lock().unwrap().character_by_id(member).unwrap().clan_id,
            0,
            "cooldown target must not accept invite"
        );
        assert!(pkts_for(&out, 2).iter().any(|p| p[0] == 0x25));

        out.clear();
        create_clan(&runtime, &mut state, 2, "BlockedClan", &mut out);
        assert!(
            runtime.store.lock().unwrap().clan_by_name("BlockedClan").is_none(),
            "cooldown target must not create a clan"
        );
        assert_eq!(
            runtime.store.lock().unwrap().character_by_id(member).unwrap().clan_id,
            0
        );

        // 4. Positive control: expired member AND clan cooldown permits both re-invite/accept and create.
        {
            let mut st = runtime.store.lock().unwrap();
            let expired = now_before - 1_000;
            assert!(st.add_clan_member(member, clan_id, 0).unwrap());
            assert!(st.remove_clan_member_with_penalty(member, clan_id, expired, Some(expired)).unwrap());
            assert!(st.add_clan_member(other, clan_id, 0).unwrap());
            assert!(st.remove_clan_member_with_penalty(other, clan_id, expired, Some(expired)).unwrap());
        }
        out.clear();
        runtime.on_request_join_pledge(&mut state, 1, member as i32, &mut out);
        assert!(state.sessions[&2].pending_clan_invite.is_some());
        out.clear();
        runtime.on_request_answer_join_pledge(&mut state, 2, 1, &mut out);
        assert_eq!(
            runtime.store.lock().unwrap().character_by_id(member).unwrap().clan_id,
            clan_id
        );

        out.clear();
        create_clan(&runtime, &mut state, 3, "FreshClan", &mut out);
        assert!(runtime.store.lock().unwrap().clan_by_name("FreshClan").is_some());

        // 5. Dissolve schedules 7d pending dissolve + 10d leader create cooldown;
        //    re-dissolve and invites are blocked; tick_clans finalizes after 7d
        //    while preserving the leader's 10d create cooldown (blocking recreate at +7d, allowing at +10d).
        let dis_before = state.epoch_now_ms();
        out.clear();
        dissolve_clan(&runtime, &mut state, 1, &mut out);
        let dis_clan = runtime.store.lock().unwrap().clan_by_id(clan_id).expect("pending 7d");
        let leader_create_exp = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(leader)
            .unwrap()
            .clan_create_expiry_time;
        assert!(
            dis_clan.dissolving_expiry_time >= dis_before + 7 * DAY_MS - 5_000
                && dis_clan.dissolving_expiry_time <= dis_before + 7 * DAY_MS + 5_000
        );
        assert!(
            leader_create_exp >= dis_before + 10 * DAY_MS - 5_000
                && leader_create_exp <= dis_before + 10 * DAY_MS + 5_000
        );
        out.clear();
        dissolve_clan(&runtime, &mut state, 1, &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p[0] == 0x25));
        out.clear();
        runtime.on_request_join_pledge(&mut state, 1, fresh as i32, &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p[0] == 0x25));

        out.clear();
        tick_clans(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            dis_clan.dissolving_expiry_time,
            &mut out,
        );
        assert!(runtime.store.lock().unwrap().clan_by_id(clan_id).is_none());
        assert_eq!(
            runtime.store.lock().unwrap().character_by_id(leader).unwrap().clan_create_expiry_time,
            leader_create_exp,
            "finalizing 7d dissolve must preserve leader's 10d create cooldown"
        );
        assert_eq!(state.sessions[&1].actor.as_ref().unwrap().clan_id, 0);
        // Simulate epoch at +7d (+1ms past dissolve): recreate MUST still be blocked by 10d cooldown.
        state.sim.epoch_origin_ms = dis_clan.dissolving_expiry_time;
        out.clear();
        create_clan(&runtime, &mut state, 1, "TooSoonClan", &mut out);
        assert!(runtime.store.lock().unwrap().clan_by_name("TooSoonClan").is_none());
        // Simulate epoch past +10d: recreate succeeds.
        state.sim.epoch_origin_ms = leader_create_exp;
        out.clear();
        create_clan(&runtime, &mut state, 1, "After10dClan", &mut out);
        assert!(runtime.store.lock().unwrap().clan_by_name("After10dClan").is_some());
    }

    #[test]
    fn alliance_oust_sets_24h_alliance_and_clan_penalties() {
        let (_temp, runtime) = setup_clan_runtime("ally_oust_24h");
        let mut state = runtime.state.lock().unwrap();
        let lead_a = spawn_clan_player(&runtime, &mut state, 1, "headless_1", "AllyLeadA", 50);
        let lead_b = spawn_clan_player(&runtime, &mut state, 2, "headless_2", "AllyLeadB", 50);
        let lead_c = spawn_clan_player(&runtime, &mut state, 3, "headless_3", "AllyLeadC", 50);
        let lead_d = spawn_clan_player(&runtime, &mut state, 4, "headless_4", "AllyLeadD", 50);
        let (clan_a, clan_b, clan_c, clan_d) = {
            let mut st = runtime.store.lock().unwrap();
            let a = st.create_clan("OustAllyA", lead_a).unwrap();
            let b = st.create_clan("OustAllyB", lead_b).unwrap();
            let c = st.create_clan("OustAllyC", lead_c).unwrap();
            let d = st.create_clan("OustAllyD", lead_d).unwrap();
            st.set_clan_level(a.id, 5).unwrap();
            st.set_clan_level(d.id, 5).unwrap();
            (a.id, b.id, c.id, d.id)
        };
        for (cid, clan_id) in [(1, clan_a), (2, clan_b), (3, clan_c), (4, clan_d)] {
            state.sessions.get_mut(&cid).unwrap().actor.as_mut().unwrap().clan_id = clan_id;
        }
        state.sim.epoch_origin_ms = 1_700_000_000_000;
        let t0 = state.epoch_now_ms();
        let mut out = Vec::new();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-create", "AllyOne"], &mut out);
        handle_bypass_clan(&runtime, &mut state, 4, &["clan", "ally-create", "AllyTwo"], &mut out);
        let ally1 = runtime.store.lock().unwrap().clan_by_id(clan_a).unwrap().ally_id;
        let ally2 = runtime.store.lock().unwrap().clan_by_id(clan_d).unwrap().ally_id;
        assert!(ally1 > 0 && ally2 > 0);

        // Voluntary leave does NOT set alliance oustPenaltyExpiry; AllyOne can immediately invite ClanC.
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-invite", "AllyLeadB"], &mut out);
        handle_bypass_clan(&runtime, &mut state, 2, &["clan", "ally-accept"], &mut out);
        handle_bypass_clan(&runtime, &mut state, 2, &["clan", "ally-leave"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().alliance_by_id(ally1).unwrap().oust_penalty_expiry, 0);
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-invite", "AllyLeadC"], &mut out);
        assert!(state.sessions[&3].pending_ally_invite.is_some());
        handle_bypass_clan(&runtime, &mut state, 3, &["clan", "ally-accept"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_c).unwrap().ally_id, ally1);

        // Prepare a pending invite for a fresh clan E, then oust ClanC -> BOTH invite and pending accept blocked for 24h.
        let lead_e = spawn_clan_player(&runtime, &mut state, 5, "headless_5", "AllyLeadE", 50);
        let clan_e = {
            let mut st = runtime.store.lock().unwrap();
            let e = st.create_clan("OustAllyE", lead_e).unwrap();
            e.id
        };
        state.sessions.get_mut(&5).unwrap().actor.as_mut().unwrap().clan_id = clan_e;
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-invite", "AllyLeadE"], &mut out);
        assert!(state.sessions[&5].pending_ally_invite.is_some());
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-oust", "OustAllyC"], &mut out);
        let oust_exp = runtime.store.lock().unwrap().alliance_by_id(ally1).unwrap().oust_penalty_expiry;
        assert!(oust_exp >= t0 + 24 * HOUR_MS - 5_000 && oust_exp <= t0 + 24 * HOUR_MS + 5_000);
        // Pending accept on AllyOne must now fail.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 5, &["clan", "ally-accept"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_e).unwrap().ally_id, 0);
        // New invite from AllyOne to unpenalized ClanE must fail.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-invite", "AllyLeadE"], &mut out);
        assert!(state.sessions[&5].pending_ally_invite.is_none());
        // Inviting ousted ClanC into unpenalized AllyTwo must fail.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 4, &["clan", "ally-invite", "AllyLeadC"], &mut out);
        assert!(state.sessions[&3].pending_ally_invite.is_none());

        // After 24h expires, both AllyOne -> ClanE and AllyTwo -> ClanC succeed.
        state.sim.epoch_origin_ms = oust_exp;
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-invite", "AllyLeadE"], &mut out);
        assert!(state.sessions[&5].pending_ally_invite.is_some());
        handle_bypass_clan(&runtime, &mut state, 5, &["clan", "ally-accept"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_e).unwrap().ally_id, ally1);
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 4, &["clan", "ally-invite", "AllyLeadC"], &mut out);
        assert!(state.sessions[&3].pending_ally_invite.is_some());
        handle_bypass_clan(&runtime, &mut state, 3, &["clan", "ally-accept"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_c).unwrap().ally_id, ally2);
    }

    #[test]
    fn clan_level_up_validates_sp_adena_proof_and_max_level() {
        let (_temp, runtime) = setup_clan_runtime("levelup");
        let mut state = runtime.state.lock().unwrap();
        let leader = spawn_clan_player(&runtime, &mut state, 1, "headless_1", "LvLead", 40);
        let member = spawn_clan_player(&runtime, &mut state, 2, "headless_2", "LvMate", 40);
        let clan_id = {
            let mut st = runtime.store.lock().unwrap();
            let clan = st.create_clan("LevelClan", leader).unwrap();
            assert!(st.add_clan_member(member, clan.id, 0).unwrap());
            clan.id
        };
        for cid in [1, 2] {
            let _ = refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                cid,
                false,
                false,
                false,
                &mut Vec::new(),
            );
        }

        let npc_html_for = |outbound: &[OutboundCmd], cid: u64| -> String {
            let pkt = pkts_for(outbound, cid)
                .into_iter()
                .find(|p| p.first() == Some(&0x0f))
                .expect("expected NpcHtmlMessage (0x0f)");
            let mut r = l2_c4_protocol::PacketReader::new(&pkt);
            let _ = r.read_d().unwrap();
            r.read_s().unwrap()
        };

        // Attach a nearby talked Village Master NPC (within talk distance of origin).
        let vm_id = state.npc_world.allocate_id();
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: vm_id,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 10.0,
            y: 10.0,
            z: 0.0,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let vm_tmpl = Arc::clone(runtime.world_data.npc_templates.get(&7070).expect("npc 7070"));
        state.npc_world.npcs.insert(
            vm_id,
            NpcInstance {
                id: vm_id,
                template: vm_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 10,
                home_y: 10,
                home_z: 0,
            },
        );
        for cid in [1, 2] {
            state.sessions.get_mut(&cid).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: vm_id,
                self_id: 7070,
                name: "Village Master".to_string(),
                title: String::new(),
            });
        }

        // Missing SP/Adena refused with explicit SP message.
        let mut out = Vec::new();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "level-up"], &mut out);
        assert!(npc_html_for(&out, 1).contains("not have enough SP"));
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().level, 0);

        // Give exact Lv0->1 requirements (30_000 SP, 650_000 Adena) BEFORE testing guards
        // so removing any single guard would actually succeed and fail the test.
        {
            let mut st = runtime.store.lock().unwrap();
            let req0 = clan_level_requirement(0).unwrap();
            st.record_experience(leader, 1, 0, req0.sp, true).unwrap();
            st.add_item(
                leader,
                crate::persistence::AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: req0.adena,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        }

        // Without a nearby talked NPC, level-up is refused with ActionFailed (0x25).
        let saved_talk = state.sessions.get_mut(&1).unwrap().active_npc_talk.take();
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "level-up"], &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p[0] == 0x25));
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().level, 0);
        state.sessions.get_mut(&1).unwrap().active_npc_talk = saved_talk;

        // Dead leader refused with explicit dead/busy HTML.
        let orig_flags = state.hot_world.get_entity(leader as u32).unwrap().flags;
        let _ = state.hot_world.set_flags(leader as u32, orig_flags & !FLAG_ALIVE);
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "level-up"], &mut out);
        assert!(npc_html_for(&out, 1).contains("dead, in combat, trading, or busy"));
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().level, 0);
        let _ = state.hot_world.set_flags(leader as u32, orig_flags);

        // Busy leader (private store) refused with explicit dead/busy HTML.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = 1;
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "level-up"], &mut out);
        assert!(npc_html_for(&out, 1).contains("dead, in combat, trading, or busy"));
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().level, 0);
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = 0;

        // Non-leader refused with explicit leader-only HTML.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 2, &["clan", "level-up"], &mut out);
        assert!(npc_html_for(&out, 2).contains("Only the clan leader"));
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().level, 0);

        // Positive control: valid Lv0->1 succeeds and consumes exact SP/Adena.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "level-up"], &mut out);
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(st.clan_by_id(clan_id).unwrap().level, 1);
            let ch = st.character_by_id(leader).unwrap();
            assert_eq!(ch.sp, 0);
            assert!(ch.items.iter().all(|i| i.self_id != 57));
        }

        // Lv2->3 requires proof item 1419 (Blood Mark) + 500_000 SP.
        {
            let mut st = runtime.store.lock().unwrap();
            st.set_clan_level(clan_id, 2).unwrap();
            st.record_experience(leader, 40, 0, 500_000, true).unwrap();
        }
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "level-up"], &mut out);
        assert_eq!(
            runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().level,
            2,
            "missing proof item 1419 must refuse Lv2->3"
        );
        assert_eq!(
            runtime.store.lock().unwrap().character_by_id(leader).unwrap().sp,
            500_000,
            "failed level-up must not debit SP"
        );

        {
            let mut st = runtime.store.lock().unwrap();
            st.add_item(
                leader,
                crate::persistence::AddItemSpec {
                    self_id: 1419,
                    name: "Blood Mark".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        }
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "level-up"], &mut out);
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(st.clan_by_id(clan_id).unwrap().level, 3);
            let ch = st.character_by_id(leader).unwrap();
            assert_eq!(ch.sp, 0);
            assert!(ch.items.iter().all(|i| i.self_id != 1419), "proof item consumed");
        }

        // Max level (Lv5) refused.
        {
            let mut st = runtime.store.lock().unwrap();
            st.set_clan_level(clan_id, CLAN_MAX_LEVEL).unwrap();
            st.record_experience(leader, 40, 0, 10_000_000, true).unwrap();
        }
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "level-up"], &mut out);
        assert_eq!(
            runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().level,
            CLAN_MAX_LEVEL
        );
    }

    #[test]
    fn alliance_lifecycle_enforces_level_cooldowns_identity_crest_and_war_refusal() {
        let (_temp, runtime) = setup_clan_runtime("alliance_contract");
        let mut state = runtime.state.lock().unwrap();
        let leader_a = spawn_clan_player(&runtime, &mut state, 1, "headless-account-1", "HeadlessAllyA", 40);
        let leader_b = spawn_clan_player(&runtime, &mut state, 2, "headless-account-2", "HeadlessAllyB", 40);
        let (clan_a, clan_b) = {
            let mut st = runtime.store.lock().unwrap();
            let a = st.create_clan("AllyClanA", leader_a).unwrap();
            let b = st.create_clan("AllyClanB", leader_b).unwrap();
            st.set_clan_level(a.id, 4).unwrap();
            st.set_clan_level(b.id, 5).unwrap();
            (a.id, b.id)
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = clan_a;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_privileges =
            l2_clan_core::lifecycle::CLAN_PRIV_ALL;
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_id = clan_b;
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_privileges =
            l2_clan_core::lifecycle::CLAN_PRIV_ALL;

        // Negative control: Lv4 clan cannot create an alliance.
        let mut out = Vec::new();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-create", "Vanguard"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_a).unwrap().ally_id, 0);

        // Positive control: Lv5 clan creates alliance.
        runtime.store.lock().unwrap().set_clan_level(clan_a, 5).unwrap();
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-create", "Vanguard"], &mut out);
        let ally_id = runtime.store.lock().unwrap().clan_by_id(clan_a).unwrap().ally_id;
        assert!(ally_id > 0);
        assert_eq!(
            runtime.store.lock().unwrap().clan_by_id(clan_a).unwrap().ally_name,
            "Vanguard"
        );

        // Invite and accept second clan.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-invite", "HeadlessAllyB"], &mut out);
        assert!(state.sessions[&2].pending_ally_invite.is_some());
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 2, &["clan", "ally-accept"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_b).unwrap().ally_id, ally_id);

        // Crest set (high range, persisted in clan_crests) and info display.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-crest", "banner1"], &mut out);
        let crest_id = runtime.store.lock().unwrap().clan_by_id(clan_b).unwrap().ally_crest_id;
        assert!(l2_clan_core::lifecycle::is_high_range_crest_id(crest_id));
        assert_eq!(
            runtime.store.lock().unwrap().fetch_clan_crest(crest_id).map(|c| c.kind),
            Some("ally".to_string())
        );
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-info"], &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x0f)));

        // Same-alliance war declaration must be refused.
        out.clear();
        runtime.on_clan_war_declare(&mut state, 1, Some("AllyClanB"), &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert!(!state.sim.player_clan_wars.contains(&(clan_a, clan_b)));

        // Non-leader clan can leave voluntarily via ally-leave; leader clan cannot.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-leave"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_a).unwrap().ally_id, ally_id);
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 2, &["clan", "ally-leave"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_b).unwrap().ally_id, 0);

        // War-block: clans at war cannot be invited into the alliance.
        runtime.store.lock().unwrap().declare_clan_war(clan_a, clan_b, 1).unwrap();
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-invite", "HeadlessAllyB"], &mut out);
        assert!(state.sessions[&2].pending_ally_invite.is_none());

        // Clear war, re-join (clearing penalty timestamp in test), then dissolve leader clan -> no zombie alliance!
        runtime.store.lock().unwrap().stop_clan_war(clan_a, clan_b).unwrap();
        state.sim.epoch_origin_ms = 86_400_000 * 30;
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-invite", "HeadlessAllyB"], &mut out);
        assert!(state.sessions[&2].pending_ally_invite.is_some());
        handle_bypass_clan(&runtime, &mut state, 2, &["clan", "ally-accept"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_b).unwrap().ally_id, ally_id);
        assert!(runtime.store.lock().unwrap().dissolve_clan(clan_a, leader_a).unwrap().is_some());
        assert!(runtime.store.lock().unwrap().alliance_by_id(ally_id).is_none(), "zombie alliance must be cleaned");
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_b).unwrap().ally_id, 0);

        // Recreate clan_a at Lv5 + alliance to verify oust/dismiss and 10-day cooldown.
        let clan_a2 = {
            let mut st = runtime.store.lock().unwrap();
            let a2 = st.create_clan("AllyClanA2", leader_a).unwrap();
            st.set_clan_level(a2.id, 5).unwrap();
            a2.id
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = clan_a2;
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-create", "Vanguard2"], &mut out);
        let ally2 = runtime.store.lock().unwrap().clan_by_id(clan_a2).unwrap().ally_id;
        assert!(ally2 > 0);
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-invite", "HeadlessAllyB"], &mut out);
        handle_bypass_clan(&runtime, &mut state, 2, &["clan", "ally-accept"], &mut out);
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-oust", "AllyClanB"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_b).unwrap().ally_id, 0);
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-crest", "banner2"], &mut out);
        let crest2 = runtime.store.lock().unwrap().clan_by_id(clan_a2).unwrap().ally_crest_id;
        assert!(l2_clan_core::lifecycle::is_high_range_crest_id(crest2));
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-dismiss"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_a2).unwrap().ally_id, 0);
        assert!(
            runtime.store.lock().unwrap().fetch_clan_crest(crest2).is_none(),
            "dismiss_alliance must remove orphaned ally crest row"
        );

        // Negative control: creating immediately after dissolve is blocked by 10-day cooldown.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-create", "Reborn"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_a2).unwrap().ally_id, 0);
    }

    #[test]
    fn clan_level_up_atomic_serializes_duplicate_attempts() {
        let (_temp, runtime) = setup_clan_runtime("levelup_atomic");
        let mut state = runtime.state.lock().unwrap();
        let leader = spawn_clan_player(&runtime, &mut state, 1, "headless_1", "LvAtom", 40);
        let non_leader = spawn_clan_player(&runtime, &mut state, 2, "headless_2", "LvNonL", 40);
        let mut st = runtime.store.lock().unwrap();
        let clan = st.create_clan("AtomClan", leader).unwrap();
        st.add_clan_member(non_leader, clan.id, 0).unwrap();
        st.record_experience(leader, 1, 0, 30_000, true).unwrap();
        let _ = st
            .add_item(
                leader,
                crate::persistence::AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: 650_000,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();

        // Negative controls: non-leader and insufficient Adena leave state untouched.
        assert_eq!(
            st.level_up_clan_atomic(clan.id, non_leader, 0, 1, 30_000, 650_000, None, 900)
                .unwrap(),
            Err("not_leader")
        );
        assert_eq!(
            st.level_up_clan_atomic(clan.id, leader, 0, 1, 30_000, 650_001, None, 901)
                .unwrap(),
            Err("insufficient_adena")
        );
        assert_eq!(st.clan_by_id(clan.id).unwrap().level, 0);
        assert_eq!(st.character_by_id(leader).unwrap().sp, 30_000);

        // First atomic upgrade 0 -> 1 succeeds and consumes exact SP + Adena.
        let r1 = st
            .level_up_clan_atomic(clan.id, leader, 0, 1, 30_000, 650_000, None, 1_000)
            .unwrap();
        assert!(r1.is_ok());
        assert_eq!(st.clan_by_id(clan.id).unwrap().level, 1);
        let adena_after: i64 = st
            .character_by_id(leader)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == 57)
            .map(|i| i.amount)
            .sum();
        assert_eq!(adena_after, 0, "exact Adena must be deducted");

        // Stale duplicate targeting expected_level=0 fails with level_changed.
        let r_stale = st
            .level_up_clan_atomic(clan.id, leader, 0, 1, 30_000, 650_000, None, 1_001)
            .unwrap();
        assert_eq!(r_stale, Err("level_changed"));

        // Second attempt at updated level=1 with zero remaining SP rolls back cleanly.
        let r2 = st
            .level_up_clan_atomic(clan.id, leader, 1, 2, 150_000, 2_500_000, None, 1_002)
            .unwrap();
        assert_eq!(r2, Err("insufficient_sp"));
        assert_eq!(st.clan_by_id(clan.id).unwrap().level, 1);
        assert_eq!(st.character_by_id(leader).unwrap().sp, 0);

        // Proof-item tier (2 -> 3, Blood Mark 1419) + duplicate rejection + max level.
        st.set_clan_level(clan.id, 2).unwrap();
        st.record_experience(leader, 1, 0, 1_900_000, true).unwrap();
        let _ = st
            .add_item(
                leader,
                crate::persistence::AddItemSpec {
                    self_id: 1419,
                    name: "Blood Mark".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        assert!(st
            .level_up_clan_atomic(clan.id, leader, 2, 3, 500_000, 0, Some(1419), 1_003)
            .unwrap()
            .is_ok());
        assert_eq!(st.clan_by_id(clan.id).unwrap().level, 3);
        assert_eq!(
            st.level_up_clan_atomic(clan.id, leader, 2, 3, 500_000, 0, Some(1419), 1_004)
                .unwrap(),
            Err("level_changed")
        );
        st.set_clan_level(clan.id, 5).unwrap();
        assert_eq!(
            st.level_up_clan_atomic(clan.id, leader, 5, 6, 0, 0, None, 1_005)
                .unwrap(),
            Err("invalid_level")
        );
    }

    #[cfg(feature = "bots")]
    #[test]
    fn bot_clan_invite_enforces_c4_checks_and_updates_db_and_view() {
        let (_dir, runtime) = setup_clan_runtime("bot-clan-invite");
        let mut state = runtime.state.lock().unwrap();
        let leader = spawn_clan_player(
            &runtime, &mut state, 1, "headless-account-1", "HeadlessClanLead", 50,
        );
        let (clan_id, bot_id) = {
            let mut st = runtime.store.lock().unwrap();
            let clan = st.create_clan("HeadlessBotClan", leader).unwrap();
            st.set_clan_level(clan.id, 0).unwrap();
            st.ensure_account("headless_2", "pw").unwrap();
            let bot_ch = st
                .create_character(crate::persistence::NewCharacterSpec {
                    username: "headless_2".to_string(),
                    name: "HeadlessBot1".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 25,
                    hp: 200.0,
                    max_hp: 200.0,
                    mp: 100.0,
                    max_mp: 100.0,
                    cp: 100.0,
                    max_cp: 100.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            (clan.id, bot_ch.id)
        };
        if let Some(a) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            a.clan_id = clan_id;
            a.clan_privileges = l2_clan_core::lifecycle::CLAN_PRIV_ALL;
        }
        let mut bot = super::super::bots::bot_visibility::tests::make_test_bot(
            &runtime.world_data,
            0,
            10,
            0,
            0,
        );
        bot.id = bot_id;
        bot.name = "HeadlessBot1".to_string();
        bot.clan_id = 0;
        state.sim.living.add_bot(bot);
        state.sessions.get_mut(&1).unwrap().known_bots.insert(bot_id);

        // Negative control: bot on 24h join cooldown is rejected.
        {
            let mut st = runtime.store.lock().unwrap();
            assert!(st.add_clan_member(bot_id, clan_id, 0).unwrap());
            assert!(st
                .remove_clan_member(bot_id, state.epoch_now_ms() + 86_400_000)
                .unwrap());
        }
        let mut out = Vec::new();
        runtime.on_request_join_pledge(&mut state, 1, bot_id as i32, &mut out);
        assert_eq!(state.sim.living.bots[state.sim.living.by_id[&bot_id]].clan_id, 0);
        assert!(runtime.store.lock().unwrap().character_by_id(bot_id).unwrap().clan_id == 0);

        // Positive control: clear cooldown -> bot accepts, DB + living state update,
        // and PledgeShowMemberListAdd (0x55) is emitted.
        {
            let mut st = runtime.store.lock().unwrap();
            assert!(st.add_clan_member(bot_id, clan_id, 0).unwrap());
            assert!(st.remove_clan_member(bot_id, 0).unwrap());
        }
        out.clear();
        runtime.on_request_join_pledge(&mut state, 1, bot_id as i32, &mut out);
        assert_eq!(
            state.sim.living.bots[state.sim.living.by_id[&bot_id]].clan_id,
            clan_id
        );
        assert_eq!(
            runtime.store.lock().unwrap().character_by_id(bot_id).unwrap().clan_id,
            clan_id
        );
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x55)));

        // Negative control: re-inviting already-joined bot is rejected.
        let members_before = runtime.store.lock().unwrap().fetch_clan_members(clan_id).len();
        out.clear();
        runtime.on_request_join_pledge(&mut state, 1, bot_id as i32, &mut out);
        assert_eq!(
            runtime.store.lock().unwrap().fetch_clan_members(clan_id).len(),
            members_before
        );
    }

    #[test]
    fn crest_size_3072_alliance_dissolve_guard_and_war_stop_combat_flag() {
        let (_temp, runtime) = setup_clan_runtime("crest_ally_war_guards");
        let mut state = runtime.state.lock().unwrap();
        let leader_a = spawn_clan_player(&runtime, &mut state, 1, "headless_1", "GuardLeadA", 40);
        let leader_b = spawn_clan_player(&runtime, &mut state, 2, "headless_2", "GuardLeadB", 40);
        let (clan_a, clan_b) = {
            let mut st = runtime.store.lock().unwrap();
            let ca = st.create_clan("GuardClanA", leader_a).unwrap();
            st.set_clan_level(ca.id, 5).unwrap();
            let cb = st.create_clan("GuardClanB", leader_b).unwrap();
            st.set_clan_level(cb.id, 3).unwrap();
            (ca.id, cb.id)
        };
        for (cid, clan_id) in [(1, clan_a), (2, clan_b)] {
            if let Some(a) = state.sessions.get_mut(&cid).and_then(|s| s.actor.as_mut()) {
                a.clan_id = clan_id;
                a.clan_privileges = l2_clan_core::lifecycle::CLAN_PRIV_ALL;
            }
        }

        // Crest uploads: Lv3 accepts 256B, 512B, 1024B, and 3072B; rejects 3073B.
        let mut out = Vec::new();
        for valid_len in [256usize, 512, 1024, 3072] {
            out.clear();
            let data = vec![0x42u8; valid_len];
            runtime.on_request_set_pledge_crest(
                &mut state,
                2,
                SetPledgeCrestOutcome::Valid {
                    length: valid_len as i32,
                    data,
                },
                &mut out,
            );
            let crest_id = runtime.store.lock().unwrap().clan_by_id(clan_b).unwrap().crest_id;
            assert!(
                l2_clan_core::lifecycle::is_high_range_crest_id(crest_id),
                "expected high-range crest id for len={valid_len}"
            );
            assert_eq!(
                runtime
                    .store
                    .lock()
                    .unwrap()
                    .fetch_clan_crest(crest_id)
                    .map(|c| c.data.len()),
                Some(valid_len)
            );
        }
        let prev_crest_id = runtime.store.lock().unwrap().clan_by_id(clan_b).unwrap().crest_id;
        out.clear();
        runtime.on_request_set_pledge_crest(
            &mut state,
            2,
            SetPledgeCrestOutcome::Valid {
                length: 3073,
                data: vec![0x42u8; 3073],
            },
            &mut out,
        );
        assert!(pkts_for(&out, 2).iter().any(|p| p.first() == Some(&0x25)));
        assert_eq!(
            runtime.store.lock().unwrap().clan_by_id(clan_b).unwrap().crest_id,
            prev_crest_id
        );

        // Alliance crest cap: rejects 3073B, accepts valid payload.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-create", "GuardAlly"], &mut out);
        let ally_id = runtime.store.lock().unwrap().clan_by_id(clan_a).unwrap().ally_id;
        assert!(ally_id > 0);
        let big_crest = "a".repeat(MAX_CLAN_CREST_BYTES + 1);
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-crest", &big_crest], &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_a).unwrap().ally_crest_id, 0);
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-crest", "banner"], &mut out);
        assert!(l2_clan_core::lifecycle::is_high_range_crest_id(
            runtime.store.lock().unwrap().clan_by_id(clan_a).unwrap().ally_crest_id
        ));

        // War stop combat-flag guard: declaring war remains allowed while PvP-flagged,
        // while withdrawing is blocked for both active PvP flag and active melee swing,
        // and allowed once both are cleared.
        for (clan_id, prefix, base_conn) in [(clan_a, "Wa", 100u64), (clan_b, "Wb", 200u64)] {
            for i in 0..14 {
                let m = spawn_clan_player(
                    &runtime,
                    &mut state,
                    base_conn + i,
                    &format!("headless_{}", base_conn + i),
                    &format!("{prefix}Mem{i}"),
                    20,
                );
                let mut st = runtime.store.lock().unwrap();
                assert!(st.add_clan_member(m, clan_id, 0).unwrap());
            }
        }
        let now_wall = state.wall_clock.now_ms();
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.pvp_flag_started_ms = now_wall;
            s.pvp_flag_until_ms = now_wall + 20_000;
            s.pvp_flag_wire = 1;
        }
        out.clear();
        runtime.on_clan_war_declare(&mut state, 1, Some("GuardClanB"), &mut out);
        assert!(
            state.sim.player_clan_wars.contains(&(clan_a, clan_b)),
            "declaring clan war must not be blocked by member PvP flag"
        );
        #[cfg(feature = "bots")]
        state.sim.living.clans.push(super::bots::living_world::SimClan {
            id: clan_a,
            name: "GuardClanA".to_string(),
            level: 3,
            leader_id: leader_a,
            members: vec![leader_a],
            founded_at: now_wall as i64,
            at_war_with: vec![clan_b],
        });
        out.clear();
        runtime.on_clan_war_withdraw(&mut state, 1, Some("GuardClanB"), &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert!(state.sim.player_clan_wars.contains(&(clan_a, clan_b)));
        #[cfg(feature = "bots")]
        assert!(state.sim.living.clans[0].at_war_with.contains(&clan_b));
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.pvp_flag_started_ms = 0;
            s.pvp_flag_until_ms = 0;
            s.pvp_flag_wire = 0;
            s.combat.swing_end_ms = now_wall + 5_000;
        }
        out.clear();
        runtime.on_clan_war_withdraw(&mut state, 1, Some("GuardClanB"), &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert!(state.sim.player_clan_wars.contains(&(clan_a, clan_b)));
        state.sessions.get_mut(&1).unwrap().combat.swing_end_ms = 0;
        // Active 15s combat stance (pvp_flag=0, swing_end_ms=0) must block withdrawal;
        // expired stance must allow it.
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.combat.in_stance = true;
            s.combat.stance_expires_at_ms = now_wall + 15_000;
        }
        out.clear();
        runtime.on_clan_war_withdraw(&mut state, 1, Some("GuardClanB"), &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert!(state.sim.player_clan_wars.contains(&(clan_a, clan_b)));
        // Active cast must block withdrawal.
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.combat.in_stance = false;
            s.combat.stance_expires_at_ms = 0;
            s.combat.active_cast = Some(super::combat::tests::test_active_cast(leader_b as u32));
        }
        out.clear();
        runtime.on_clan_war_withdraw(&mut state, 1, Some("GuardClanB"), &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert!(state.sim.player_clan_wars.contains(&(clan_a, clan_b)));
        // Pending hit must block withdrawal.
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.combat.active_cast = None;
            s.combat.pending_hit = Some(super::combat::PlayerPendingHit {
                target_id: leader_b as u32,
                hit_at_ms: now_wall + 500,
                damage: 10,
                landed: true,
                critical: false,
                critical_anger_hp_cost: 0.0,
                reflected: 0,
                weapon_self_id: 0,
            });
        }
        out.clear();
        runtime.on_clan_war_withdraw(&mut state, 1, Some("GuardClanB"), &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert!(state.sim.player_clan_wars.contains(&(clan_a, clan_b)));
        // FLAG_COMBAT on hot_world must block withdrawal.
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.combat.pending_hit = None;
            s.combat.in_stance = true;
            s.combat.stance_expires_at_ms = now_wall.saturating_sub(1);
        }
        let prev_flags = state.hot_world.get_entity(leader_a as u32).unwrap().flags;
        let _ = state.hot_world.set_flags(leader_a as u32, prev_flags | l2_hot_world_core::FLAG_COMBAT);
        out.clear();
        runtime.on_clan_war_withdraw(&mut state, 1, Some("GuardClanB"), &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert!(state.sim.player_clan_wars.contains(&(clan_a, clan_b)));
        // Clearing FLAG_COMBAT (with expired stance_expires_at_ms) allows withdrawal.
        let _ = state.hot_world.set_flags(leader_a as u32, prev_flags & !l2_hot_world_core::FLAG_COMBAT);
        out.clear();
        runtime.on_clan_war_withdraw(&mut state, 1, Some("GuardClanB"), &mut out);
        assert!(!state.sim.player_clan_wars.contains(&(clan_a, clan_b)));
        #[cfg(feature = "bots")]
        assert!(
            !state.sim.living.clans[0].at_war_with.contains(&clan_b),
            "withdrawn war must be mirrored out of LivingWorld::clans[*].at_war_with"
        );

        // Dissolving clan cannot create or join an alliance (including after 7d expiry
        // before tick_clans finalizes it, and when ally leader starts dissolving after invite).
        state.sim.epoch_origin_ms = 1_700_000_000_000;
        let now_epoch = state.epoch_now_ms();
        let clan_c_leader = spawn_clan_player(&runtime, &mut state, 3, "headless_3", "GuardLeadC", 40);
        let clan_c = {
            let mut st = runtime.store.lock().unwrap();
            let cc = st.create_clan("GuardClanC", clan_c_leader).unwrap();
            st.set_clan_level(cc.id, 5).unwrap();
            // Intentionally set expiry in the PAST (> 0 && <= now_epoch) to test the
            // pre-finalization tick window!
            st.schedule_clan_dissolve(
                cc.id,
                clan_c_leader,
                now_epoch - 10 * 86_400_000,
                now_epoch - 1_000,
                now_epoch + 3 * 86_400_000,
            )
            .unwrap()
            .unwrap();
            cc.id
        };
        if let Some(a) = state.sessions.get_mut(&3).and_then(|s| s.actor.as_mut()) {
            a.clan_id = clan_c;
            a.clan_privileges = l2_clan_core::lifecycle::CLAN_PRIV_ALL;
        }
        // Re-dissolve during expired-but-unfinalized window must NOT reset expiry.
        out.clear();
        dissolve_clan(&runtime, &mut state, 3, &mut out);
        assert!(pkts_for(&out, 3).iter().any(|p| p.first() == Some(&0x25)));
        assert_eq!(
            runtime.store.lock().unwrap().clan_by_id(clan_c).unwrap().dissolving_expiry_time,
            now_epoch - 1_000
        );
        // Invite during expired-but-unfinalized window must fail.
        let fresh_d = spawn_clan_player(&runtime, &mut state, 4, "headless_4", "GuardFreshD", 20);
        out.clear();
        runtime.on_request_join_pledge(&mut state, 3, fresh_d as i32, &mut out);
        assert!(pkts_for(&out, 3).iter().any(|p| p.first() == Some(&0x25)));
        assert!(state.sessions[&4].pending_clan_invite.is_none());
        // Alliance create & invite during expired-but-unfinalized window must fail.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 3, &["clan", "ally-create", "DissolveAlly"], &mut out);
        assert!(pkts_for(&out, 3).iter().any(|p| p.first() == Some(&0x25)));
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_c).unwrap().ally_id, 0);
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-invite", "GuardLeadC"], &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert!(state.sessions[&3].pending_ally_invite.is_none());
        // Alliance leader starts dissolving AFTER inviting clean clan D -> ally-accept must fail.
        let clan_d = {
            let mut st = runtime.store.lock().unwrap();
            let cd = st.create_clan("GuardClanD", fresh_d).unwrap();
            st.set_clan_level(cd.id, 3).unwrap();
            cd.id
        };
        if let Some(a) = state.sessions.get_mut(&4).and_then(|s| s.actor.as_mut()) {
            a.clan_id = clan_d;
            a.clan_privileges = l2_clan_core::lifecycle::CLAN_PRIV_ALL;
        }
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-invite", "GuardFreshD"], &mut out);
        assert!(state.sessions[&4].pending_ally_invite.is_some());
        {
            let mut st = runtime.store.lock().unwrap();
            st.schedule_clan_dissolve(
                clan_a,
                leader_a,
                now_epoch,
                now_epoch + 7 * 86_400_000,
                now_epoch + 10 * 86_400_000,
            )
            .unwrap()
            .unwrap();
        }
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 4, &["clan", "ally-accept"], &mut out);
        assert!(pkts_for(&out, 4).iter().any(|p| p.first() == Some(&0x25)));
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_d).unwrap().ally_id, 0);

        // When alliance leader clan A dissolves and tick_clans finalizes it, online members
        // of surviving sibling clan B must have stale actor.clan_ally_id/crest cleared immediately.
        let (clan_e_leader, clan_e) = {
            let lead_e = spawn_clan_player(&runtime, &mut state, 5, "headless_5", "GuardLeadE", 40);
            let mut st = runtime.store.lock().unwrap();
            let ce = st.create_clan("GuardClanE", lead_e).unwrap();
            st.add_clan_to_alliance(ally_id, ce.id).unwrap();
            (lead_e, ce.id)
        };
        let _ = clan_e_leader;
        if let Some(a) = state.sessions.get_mut(&5).and_then(|s| s.actor.as_mut()) {
            a.clan_id = clan_e;
            a.clan_ally_id = ally_id;
            a.clan_ally_crest_id = 1234;
        }
        let dis_a_exp = runtime
            .store
            .lock()
            .unwrap()
            .clan_by_id(clan_a)
            .unwrap()
            .dissolving_expiry_time;
        assert!(dis_a_exp > 0);
        out.clear();
        tick_clans(&runtime.world_data, &runtime.store, &mut state, dis_a_exp, &mut out);
        let sibling_actor = state.sessions[&5].actor.as_ref().unwrap();
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_e).unwrap().ally_id, 0);
        assert_eq!(sibling_actor.clan_ally_id, 0);
        assert_eq!(sibling_actor.clan_ally_crest_id, 0);
    }

    #[test]
    fn cancel_dissolve_and_dissolving_ally_crest_guards() {
        let (_temp, runtime) = setup_clan_runtime("cancel_dissolve_guards");
        let mut state = runtime.state.lock().unwrap();
        state.sim.epoch_origin_ms = 1_700_000_000_000;
        let now_epoch = state.epoch_now_ms();
        let leader = spawn_clan_player(&runtime, &mut state, 1, "headless_1", "CancelLead", 40);
        let member = spawn_clan_player(&runtime, &mut state, 2, "headless_2", "CancelMem", 20);
        let clan_id = {
            let mut st = runtime.store.lock().unwrap();
            let c = st.create_clan("CancelClan", leader).unwrap();
            st.set_clan_level(c.id, 5).unwrap();
            assert!(st.add_clan_member(member, c.id, 0).unwrap());
            c.id
        };
        if let Some(a) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            a.clan_id = clan_id;
            a.clan_privileges = l2_clan_core::lifecycle::CLAN_PRIV_ALL;
        }
        if let Some(a) = state.sessions.get_mut(&2).and_then(|s| s.actor.as_mut()) {
            a.clan_id = clan_id;
        }
        let mut out = Vec::new();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-create", "CancelAlly"], &mut out);
        assert!(runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().ally_id > 0);

        // Not dissolving -> rejected.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "cancel-dissolve"], &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));

        // Start dissolution -> non-leader cancel rejected; ally crest upload rejected.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "dissolve"], &mut out);
        let exp = runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().dissolving_expiry_time;
        assert!(exp > now_epoch);
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 2, &["clan", "cancel-dissolve"], &mut out);
        assert!(pkts_for(&out, 2).iter().any(|p| p.first() == Some(&0x25)));
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-crest", "banner"], &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().ally_crest_id, 0);

        // Expired-but-unfinalized window -> cancel rejected.
        state.sim.epoch_origin_ms = exp;
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "cancel-dissolve"], &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().dissolving_expiry_time, exp);

        // Before expiry -> leader cancel succeeds, clearing both dissolvingExpiryTime and clanCreateExpiryTime.
        state.sim.epoch_origin_ms = now_epoch;
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "cancel-dissolve"], &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().dissolving_expiry_time, 0);
        assert_eq!(
            runtime.store.lock().unwrap().character_by_id(leader).unwrap().clan_create_expiry_time,
            0
        );
        // Ally crest upload works again after cancel.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "ally-crest", "banner"], &mut out);
        assert!(l2_clan_core::lifecycle::is_high_range_crest_id(
            runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().ally_crest_id
        ));
    }

    #[test]
    fn clan_war_auto_expires_at_24h_and_refreshes_relations() {
        let (_dir, runtime) = setup_clan_runtime("war_timeout");
        let mut state = runtime.state.lock().unwrap();
        let t0 = 1_700_000_000_000_i64;
        state.sim.epoch_origin_ms = t0;
        let lead_a = spawn_clan_player(&runtime, &mut state, 1, "headless_wt1", "WarTimeA", 40);
        let lead_b = spawn_clan_player(&runtime, &mut state, 2, "headless_wt2", "WarTimeB", 40);
        let (clan_a, clan_b) = {
            let mut st = runtime.store.lock().unwrap();
            let ca = st.create_clan("WarTimeClanA", lead_a).unwrap();
            st.set_clan_level(ca.id, 3).unwrap();
            let cb = st.create_clan("WarTimeClanB", lead_b).unwrap();
            st.set_clan_level(cb.id, 3).unwrap();
            (ca.id, cb.id)
        };
        for (cid, clan_id) in [(1, clan_a), (2, clan_b)] {
            if let Some(a) = state.sessions.get_mut(&cid).and_then(|s| s.actor.as_mut()) {
                a.clan_id = clan_id;
                a.clan_privileges = l2_clan_core::lifecycle::CLAN_PRIV_ALL;
            }
        }
        state.sessions.get_mut(&1).unwrap().known_actors.insert(lead_b);
        state.sessions.get_mut(&2).unwrap().known_actors.insert(lead_a);
        runtime.store.lock().unwrap().declare_clan_war(clan_a, clan_b, t0).unwrap();
        state.sim.player_clan_wars.insert((clan_a, clan_b));
        #[cfg(feature = "bots")]
        state.sim.living.clans.push(super::bots::living_world::SimClan {
            id: clan_a,
            name: "WarTimeClanA".to_string(),
            level: 3,
            leader_id: lead_a,
            members: vec![lead_a],
            founded_at: t0,
            at_war_with: vec![clan_b],
        });

        // 1ms before 24h timeout: war remains active.
        let mut out = Vec::new();
        tick_clan_wars(&runtime.store, &mut state, t0 + C4_WAR_TIMEOUT_MS as i64 - 1, &mut out);
        assert!(state.sim.player_clan_wars.contains(&(clan_a, clan_b)));
        #[cfg(feature = "bots")]
        assert!(state.sim.living.clans[0].at_war_with.contains(&clan_b));
        assert!(runtime.store.lock().unwrap().has_clan_war(clan_a, clan_b).unwrap());

        // Exactly at 24h timeout: war expires from DB + memory and emits RelationChanged (0xce) clearing 0x10000.
        out.clear();
        tick_clan_wars(&runtime.store, &mut state, t0 + C4_WAR_TIMEOUT_MS as i64, &mut out);
        assert!(!state.sim.player_clan_wars.contains(&(clan_a, clan_b)));
        #[cfg(feature = "bots")]
        assert!(
            !state.sim.living.clans[0].at_war_with.contains(&clan_b),
            "expired war must be mirrored out of LivingWorld::clans[*].at_war_with"
        );
        assert!(!runtime.store.lock().unwrap().has_clan_war(clan_a, clan_b).unwrap());
        let rel_pkts: Vec<Vec<u8>> = pkts_for(&out, 1)
            .into_iter()
            .filter(|p| p.first() == Some(&0xce))
            .collect();
        assert!(!rel_pkts.is_empty(), "expected RelationChanged (0xce) on war expiry");
        let last_rel = rel_pkts.last().unwrap();
        let relation = i32::from_le_bytes([last_rel[5], last_rel[6], last_rel[7], last_rel[8]]);
        let auto_atk = i32::from_le_bytes([last_rel[9], last_rel[10], last_rel[11], last_rel[12]]);
        assert_eq!(relation & 0x18000, 0);
        assert_eq!(auto_atk, 0);

        // Canonical C4 runtime target: no 5-day server redeclare cooldown.
        assert!(runtime
            .store
            .lock()
            .unwrap()
            .declare_clan_war(clan_a, clan_b, t0 + C4_WAR_TIMEOUT_MS as i64 + 1_000)
            .unwrap());
    }

    #[test]
    fn clan_emblem_ally_info_nickname_status_and_member_update_wire_opcodes() {
        use l2_c4_protocol::PacketReader;

        let assert_checksum_pad = |r: &mut PacketReader<'_>| {
            let off = r.offset();
            let aligned4 = (off + 3) & !3;
            let expected_total = aligned4 + 4 + ((aligned4 + 4) % 8);
            assert_eq!(expected_total % 8, 0);
            assert_eq!(off + r.remaining(), expected_total);
            let rem = r.remaining();
            assert!(r.read_b(rem).unwrap().iter().all(|&b| b == 0));
        };
        let (_dir, runtime) = setup_clan_runtime("wire_opcodes_2c4b");
        let mut state = runtime.state.lock().unwrap();
        let t0 = 1_700_000_000_000_i64;
        state.sim.epoch_origin_ms = t0;
        let leader = spawn_clan_player(&runtime, &mut state, 1, "headless_wc1", "WireLead", 50);
        let member = spawn_clan_player(&runtime, &mut state, 2, "headless_wc2", "WireMem", 45);
        let _outsider = spawn_clan_player(&runtime, &mut state, 3, "headless_wc3", "WireOut", 45);
        let clan_id = {
            let mut st = runtime.store.lock().unwrap();
            let c = st.create_clan("WireClan", leader).unwrap();
            st.set_clan_level(c.id, 5).unwrap();
            st.add_clan_member(member, c.id, 0).unwrap();
            c.id
        };
        let all_privs = l2_clan_core::lifecycle::CLAN_PRIV_ALL;
        for (cid, clid, privs) in [(1, clan_id, all_privs), (2, clan_id, 0)] {
            let a = state.sessions.get_mut(&cid).unwrap().actor.as_mut().unwrap();
            a.clan_id = clid;
            a.clan_privileges = privs;
        }
        state.sessions.get_mut(&1).unwrap().known_actors.insert(member);
        state.sessions.get_mut(&2).unwrap().known_actors.insert(leader);
        state.sessions.get_mut(&3).unwrap().known_actors.insert(leader);

        // Negative control: non-ally actor receives ActionFailed and no 0xb4.
        let mut out = Vec::new();
        runtime.on_request_ally_info(&mut state, 1, &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert!(!pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0xb4)));

        // Positive control: form alliance -> RequestAllyInfo (0x8e) emits valid 0xb4.
        out.clear();
        create_alliance(&runtime, &mut state, 1, "WireAlly", &mut out);
        assert!(runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().ally_id > 0);
        out.clear();
        runtime.on_request_ally_info(&mut state, 1, &mut out);
        let b4 = pkts_for(&out, 1)
            .into_iter()
            .find(|p| p.first() == Some(&0xb4))
            .expect("expected AllianceInfo 0xb4");
        let mut r = PacketReader::new(&b4);
        assert_eq!(r.opcode(), Some(0xb4));
        assert_eq!(r.read_s().unwrap(), "WireAlly");
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (2, 2));
        assert_eq!(r.read_s().unwrap(), "WireClan");
        assert_eq!(r.read_s().unwrap(), "WireLead");
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_s().unwrap(), "WireClan");
        let _crest = r.read_d().unwrap();
        assert_eq!(r.read_d().unwrap(), 5);
        assert_eq!(r.read_s().unwrap(), "WireLead");
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (2, 2));
        assert_checksum_pad(&mut r);

        // ExSetPledgeEmblem (0xd0:0x11) negative controls: non-leader and oversized rejected.
        let emblem = vec![0x44, 0x44, 0x53, 0x20, 1, 2, 3, 4];
        out.clear();
        runtime.on_request_set_pledge_emblem(
            &mut state,
            2,
            SetPledgeEmblemOutcome::Valid(emblem.clone()),
            &mut out,
        );
        assert!(pkts_for(&out, 2).iter().any(|p| p.first() == Some(&0x25)));
        assert!(!pkts_for(&out, 2).iter().any(|p| p.first() == Some(&0xcd)));
        out.clear();
        runtime.on_request_set_pledge_emblem(
            &mut state,
            1,
            SetPledgeEmblemOutcome::TooLarge { size: 4096 },
            &mut out,
        );
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));

        // Positive control: leader uploads emblem -> emits 0xcd with matching crest_large_id.
        out.clear();
        runtime.on_request_set_pledge_emblem(
            &mut state,
            1,
            SetPledgeEmblemOutcome::Valid(emblem.clone()),
            &mut out,
        );
        let large_id = runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().crest_large_id;
        assert!(large_id > 0);
        let cd_pkt = pkts_for(&out, 1)
            .into_iter()
            .find(|p| {
                p.len() >= 5
                    && p[0] == 0xcd
                    && i32::from_le_bytes([p[1], p[2], p[3], p[4]]) == leader as i32
            })
            .expect("expected PledgeStatusChanged 0xcd for leader");
        let mut r = PacketReader::new(&cd_pkt);
        assert_eq!(r.opcode(), Some(0xcd));
        assert_eq!(r.read_d().unwrap(), leader as i32);
        assert_eq!(r.read_d().unwrap(), clan_id as i32);
        let _ = (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap());
        assert_eq!(r.read_d().unwrap(), large_id);
        assert_checksum_pad(&mut r);

        // ExRequestPledgeEmblem (0xd0:0x10): found returns bytes, missing returns len=0.
        out.clear();
        runtime.on_request_pledge_emblem(&mut state, 1, large_id, &mut out);
        let ex_found = pkts_for(&out, 1)
            .into_iter()
            .find(|p| p.len() >= 3 && p[0] == 0xfe && u16::from_le_bytes([p[1], p[2]]) == 0x0028)
            .expect("expected ExPledgeCrest 0xfe:0x28");
        let mut r = PacketReader::new(&ex_found);
        assert_eq!(r.read_h().unwrap(), 0x0028);
        assert_eq!(r.read_d().unwrap(), clan_id as i32);
        assert_eq!(r.read_d().unwrap(), large_id);
        assert_eq!(r.read_d().unwrap(), emblem.len() as i32);
        assert_eq!(r.read_b(emblem.len()).unwrap(), emblem.as_slice());
        assert_checksum_pad(&mut r);

        out.clear();
        runtime.on_request_pledge_emblem(&mut state, 3, 999_999, &mut out);
        let ex_miss = pkts_for(&out, 3)
            .into_iter()
            .find(|p| p.len() >= 3 && p[0] == 0xfe && u16::from_le_bytes([p[1], p[2]]) == 0x0028)
            .expect("expected missing ExPledgeCrest 0xfe:0x28");
        let mut r = PacketReader::new(&ex_miss);
        assert_eq!(r.read_h().unwrap(), 0x0028);
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()), (0, 999_999, 0));
        assert_checksum_pad(&mut r);

        // NicknameChanged (0xcc) + PledgeShowMemberListUpdate (0x54): non-privileged rejected, leader succeeds.
        out.clear();
        runtime.on_request_give_nick_name(&mut state, 2, "WireMem".into(), "Nope".into(), &mut out);
        assert!(pkts_for(&out, 2).iter().any(|p| p.first() == Some(&0x25)));
        assert!(!pkts_for(&out, 2).iter().any(|p| p.first() == Some(&0xcc)));

        out.clear();
        runtime.on_request_give_nick_name(&mut state, 1, "WireMem".into(), "Warden".into(), &mut out);
        let cc_pkt = pkts_for(&out, 1)
            .into_iter()
            .find(|p| p.first() == Some(&0xcc))
            .expect("expected NicknameChanged 0xcc to viewer");
        let mut r = PacketReader::new(&cc_pkt);
        assert_eq!(r.opcode(), Some(0xcc));
        assert_eq!(r.read_d().unwrap(), member as i32);
        assert_eq!(r.read_s().unwrap(), "Warden");
        assert_checksum_pad(&mut r);

        let upd_pkt = pkts_for(&out, 1)
            .into_iter()
            .find(|p| p.first() == Some(&0x54))
            .expect("expected PledgeShowMemberListUpdate 0x54");
        let mut r = PacketReader::new(&upd_pkt);
        assert_eq!(r.opcode(), Some(0x54));
        assert_eq!(r.read_s().unwrap(), "WireMem");
        assert_eq!(r.read_d().unwrap(), 45);
        let _class = r.read_d().unwrap();
        let (_sex, _race) = (r.read_d().unwrap(), r.read_d().unwrap());
        assert_eq!(r.read_d().unwrap(), member as i32);
        assert_checksum_pad(&mut r);
    }

    #[test]
    fn clan_leader_transfer_updates_db_privileges_skills_packets_and_enforces_guards() {
        let (_temp, runtime) = setup_clan_runtime("leader_transfer");
        let mut state = runtime.state.lock().unwrap();
        let leader = spawn_clan_player(&runtime, &mut state, 1, "headless_1", "TransLead", 40);
        let member = spawn_clan_player(&runtime, &mut state, 2, "headless_2", "TransMate", 40);
        let _outsider = spawn_clan_player(&runtime, &mut state, 3, "headless_3", "TransOut", 40);
        let clan_id = {
            let mut st = runtime.store.lock().unwrap();
            let clan = st.create_clan("TransferClan", leader).unwrap();
            st.set_clan_level(clan.id, 4).unwrap();
            assert!(st.add_clan_member(member, clan.id, 0).unwrap());
            clan.id
        };
        for cid in [1u64, 2, 3] {
            let _ = refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                cid,
                false,
                false,
                false,
                &mut Vec::new(),
            );
        }
        sync_clan_leader_siege_skills(&runtime.store, &mut state, 1, true, false, &mut Vec::new());
        state.sessions.get_mut(&1).unwrap().known_actors.insert(member);
        state.sessions.get_mut(&2).unwrap().known_actors.insert(leader);

        let npc_html_for = |outbound: &[OutboundCmd], cid: u64| -> String {
            let pkt = pkts_for(outbound, cid)
                .into_iter()
                .find(|p| p.first() == Some(&0x0f))
                .expect("expected NpcHtmlMessage (0x0f)");
            let mut r = l2_c4_protocol::PacketReader::new(&pkt);
            let _ = r.read_d().unwrap();
            r.read_s().unwrap()
        };

        let vm_id = state.npc_world.allocate_id();
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: vm_id,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 10.0,
            y: 10.0,
            z: 0.0,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let vm_tmpl = Arc::clone(runtime.world_data.npc_templates.get(&7070).expect("npc 7070"));
        state.npc_world.npcs.insert(
            vm_id,
            NpcInstance {
                id: vm_id,
                template: vm_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 10,
                home_y: 10,
                home_z: 0,
            },
        );
        let attach_talk = |state: &mut WorldState, cid: u64| {
            state.sessions.get_mut(&cid).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: vm_id,
                self_id: 7070,
                name: "Village Master".to_string(),
                title: String::new(),
            });
        };

        // Menu and form bypasses expose leadership transfer.
        let mut out = Vec::new();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "menu"], &mut out);
        assert!(npc_html_for(&out, 1).contains("bypass -h clan transfer-leader-form"));
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "transfer-leader-form"], &mut out);
        let transfer_form_html = npc_html_for(&out, 1);
        assert!(
            transfer_form_html.contains(
                r#"<button value="Transfer" action="bypass -h clan transfer-leader $newleader" width=75 height=21 back="L2UI_ch3.Btn1_normalOn" fore="L2UI_ch3.Btn1_normal">"#
            ),
            "transfer-leader-form missing C4 button: {transfer_form_html}"
        );
        assert!(
            !transfer_form_html.contains(r#"<a action="bypass -h clan transfer-leader $newleader">"#),
            "transfer-leader-form must not use anchor tag for $newleader: {transfer_form_html}"
        );

        // Negative control 1: no nearby talked NPC.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "transfer-leader", "TransMate"], &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().leader_id, leader);

        attach_talk(&mut state, 1);
        attach_talk(&mut state, 2);

        // Negative control 2: non-leader rejected.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 2, &["clan", "transfer-leader", "TransLead"], &mut out);
        assert!(pkts_for(&out, 2).iter().any(|p| p.first() == Some(&0x25)));
        assert!(npc_html_for(&out, 2).contains("Only the clan leader"));

        // Negative control 3: empty target rejected.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "transfer-leader", ""], &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert!(npc_html_for(&out, 1).contains("valid clan member name"));

        // Negative control 4: self-transfer rejected.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "transfer-leader", "TransLead"], &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert!(npc_html_for(&out, 1).contains("already the clan leader"));

        // Negative control 5: non-member rejected.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "transfer-leader", "TransOut"], &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert!(npc_html_for(&out, 1).contains("not a member"));

        // Negative control 6: active siege rejected.
        let now_ms = state.epoch_now_ms();
        let mut castles = super::siege::build_castles(&state.sim.config, now_ms);
        castles[0].active = true;
        castles[0].owner_clan_id = Some(clan_id);
        state.sim.sieges = castles;
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "transfer-leader", "TransMate"], &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert!(npc_html_for(&out, 1).contains("active siege"));
        state.sim.sieges.clear();

        // Negative control 7: dissolving clan rejected.
        {
            let mut st = runtime.store.lock().unwrap();
            st.schedule_clan_dissolve(clan_id, leader, now_ms, now_ms + 86_400_000, now_ms + 86_400_000)
                .unwrap()
                .unwrap();
        }
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "transfer-leader", "TransMate"], &mut out);
        assert!(pkts_for(&out, 1).iter().any(|p| p.first() == Some(&0x25)));
        assert!(npc_html_for(&out, 1).contains("dissolving"));
        {
            let mut st = runtime.store.lock().unwrap();
            st.cancel_clan_dissolve(clan_id, leader, now_ms).unwrap().unwrap();
        }

        // Verify all rejections left DB leadership, privileges, and siege skills untouched.
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(st.clan_by_id(clan_id).unwrap().leader_id, leader);
            let old_skills: Vec<i32> = st.skills_for_character(leader).into_iter().map(|s| s.0).collect();
            let new_skills: Vec<i32> = st.skills_for_character(member).into_iter().map(|s| s.0).collect();
            assert!(old_skills.contains(&246) && old_skills.contains(&247));
            assert!(!new_skills.contains(&246) && !new_skills.contains(&247));
        }

        // Positive control: valid transfer updates DB, privileges, siege skills, and broadcasts refresh packets.
        out.clear();
        handle_bypass_clan(&runtime, &mut state, 1, &["clan", "transfer-leader", "TransMate"], &mut out);
        // send_npc_html always emits one trailing ActionFailed (0x25) after NpcHtmlMessage (0x0f).
        assert_eq!(
            pkts_for(&out, 1).iter().filter(|p| p.first() == Some(&0x25)).count(),
            1,
            "unexpected extra ActionFailed on valid transfer; html={}",
            npc_html_for(&out, 1)
        );
        assert!(npc_html_for(&out, 1).contains("Clan leadership has been transferred to"));
        assert!(npc_html_for(&out, 1).contains("TransMate"));

        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(st.clan_by_id(clan_id).unwrap().leader_id, member);
            let old_row = st.character_by_id(leader).unwrap();
            let new_row = st.character_by_id(member).unwrap();
            assert_eq!(old_row.clan_leader_id, member);
            assert_eq!(new_row.clan_leader_id, member);
            assert_eq!(old_row.clan_privileges, 0);
            assert_eq!(new_row.clan_privileges, l2_clan_core::lifecycle::CLAN_PRIV_ALL);
            let old_skills: Vec<i32> = st.skills_for_character(leader).into_iter().map(|s| s.0).collect();
            let new_skills: Vec<i32> = st.skills_for_character(member).into_iter().map(|s| s.0).collect();
            assert!(!old_skills.contains(&246) && !old_skills.contains(&247));
            assert!(new_skills.contains(&246) && new_skills.contains(&247));
        }

        assert_eq!(state.sessions[&1].actor.as_ref().unwrap().clan_privileges, 0);
        assert_eq!(
            state.sessions[&2].actor.as_ref().unwrap().clan_privileges,
            l2_clan_core::lifecycle::CLAN_PRIV_ALL
        );
        assert!(!state.sessions[&1].known_skills.contains_key(&246));
        assert!(!state.sessions[&1].known_skills.contains_key(&247));
        assert!(state.sessions[&2].known_skills.contains_key(&246));
        assert!(state.sessions[&2].known_skills.contains_key(&247));

        for cid in [1u64, 2] {
            let pkts = pkts_for(&out, cid);
            assert!(pkts.iter().any(|p| p.first() == Some(&0x58)), "conn {cid} missing SkillsList 0x58");
            assert!(pkts.iter().any(|p| p.first() == Some(&0x04)), "conn {cid} missing UserInfo 0x04");
            assert!(pkts.iter().any(|p| p.first() == Some(&0x88)), "conn {cid} missing PledgeShowInfoUpdate 0x88");
            let list_pkt = pkts
                .iter()
                .find(|p| p.first() == Some(&0x53))
                .expect("missing PledgeShowMemberListAll 0x53");
            let mut r = l2_c4_protocol::PacketReader::new(list_pkt);
            assert_eq!(r.opcode(), Some(0x53));
            assert_eq!(r.read_d().unwrap(), clan_id as i32);
            assert_eq!(r.read_s().unwrap(), "TransferClan");
            assert_eq!(r.read_s().unwrap(), "TransMate");
        }

        // RelationChanged (0xce): viewer 1 sees member gain 0x80; viewer 2 sees old leader lose 0x80.
        let rel_to_old = pkts_for(&out, 1)
            .into_iter()
            .filter(|p| p.first() == Some(&0xce))
            .last()
            .expect("conn 1 missing RelationChanged 0xce for new leader");
        let rel_new_bits = i32::from_le_bytes([rel_to_old[5], rel_to_old[6], rel_to_old[7], rel_to_old[8]]);
        assert_ne!(rel_new_bits & 0x80, 0, "new leader must carry leader relation bit 0x80");
        let rel_to_new = pkts_for(&out, 2)
            .into_iter()
            .filter(|p| p.first() == Some(&0xce))
            .last()
            .expect("conn 2 missing RelationChanged 0xce for old leader");
        let rel_old_bits = i32::from_le_bytes([rel_to_new[5], rel_to_new[6], rel_to_new[7], rel_to_new[8]]);
        assert_eq!(rel_old_bits & 0x80, 0, "old leader must lose leader relation bit 0x80");
    }

    #[test]
    fn clan_create_form_and_dissolve_confirm_dialogs_work() {
        let (_temp, runtime) = setup_clan_runtime("create_and_dissolve_forms");
        let mut state = runtime.state.lock().unwrap();
        let leader = spawn_clan_player(&runtime, &mut state, 1, "headless_1", "ClanFormLead", 10);
        let member = spawn_clan_player(&runtime, &mut state, 2, "headless_2", "ClanFormMate", 10);

        let npc_html_for = |outbound: &[OutboundCmd], cid: u64| -> String {
            let pkt = pkts_for(outbound, cid)
                .into_iter()
                .find(|p| p.first() == Some(&0x0f))
                .expect("expected NpcHtmlMessage (0x0f)");
            let mut r = l2_c4_protocol::PacketReader::new(&pkt);
            let _ = r.read_d().unwrap();
            r.read_s().unwrap()
        };

        // Menu exposes both create-form and dissolve-confirm bypasses.
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "clan menu", &mut out);
        let menu_html = npc_html_for(&out, 1);
        assert!(menu_html.contains(r#"<a action="bypass -h clan create-form">Create Clan</a>"#));
        assert!(menu_html.contains(r#"<a action="bypass -h clan members">Clan Members</a>"#));
        assert!(menu_html.contains(r#"<a action="bypass -h clan dissolve-confirm">Dissolve Clan</a>"#));

        // Create form renders the name edit field and canonical C4 submit button (not an anchor link).
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan create-form", &mut out);
        let create_form_html = npc_html_for(&out, 1);
        assert!(
            create_form_html.contains(r#"<edit var="name" width=160 height=16 length=16>"#),
            "create-form missing name input: {create_form_html}"
        );
        assert!(
            create_form_html.contains(
                r#"<button value="Create" action="bypass -h clan create $name" width=75 height=21 back="L2UI_ch3.Btn1_normalOn" fore="L2UI_ch3.Btn1_normal">"#
            ),
            "create-form missing C4 create button: {create_form_html}"
        );
        assert!(
            !create_form_html.contains(r#"<a action="bypass -h clan create $name">"#),
            "create-form must not use anchor tag for $name: {create_form_html}"
        );

        // Alliance create form renders the allyname edit field and canonical C4 submit button.
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan ally-create-form", &mut out);
        let ally_create_form_html = npc_html_for(&out, 1);
        assert!(
            ally_create_form_html.contains(r#"<edit var="allyname" width=160 height=16 length=16>"#),
            "ally-create-form missing allyname input: {ally_create_form_html}"
        );
        assert!(
            ally_create_form_html.contains(
                r#"<button value="Create" action="bypass -h clan ally-create $allyname" width=75 height=21 back="L2UI_ch3.Btn1_normalOn" fore="L2UI_ch3.Btn1_normal">"#
            ),
            "ally-create-form missing C4 create button: {ally_create_form_html}"
        );
        assert!(
            !ally_create_form_html.contains(r#"<a action="bypass -h clan ally-create $allyname">"#),
            "ally-create-form must not use anchor tag for $allyname: {ally_create_form_html}"
        );

        // Negative controls via real on_html_link (`split(' ')`): empty and multi-word names fail cleanly
        // without silently truncating "Dark Knights" to "Dark".
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan create ", &mut out);
        assert!(npc_html_for(&out, 1).contains("Invalid clan name."));
        assert_eq!(runtime.store.lock().unwrap().character_by_id(leader).unwrap().clan_id, 0);

        out.clear();
        runtime.on_html_link(&mut state, 1, "clan create Dark Knights", &mut out);
        assert!(npc_html_for(&out, 1).contains("Invalid clan name."));
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(st.character_by_id(leader).unwrap().clan_id, 0);
            assert!(st.clan_by_name("Dark").is_none());
            assert!(st.clan_by_name("Dark Knights").is_none());
        }

        // Positive control: leading spaces from `split(' ')` join back into "  MyClan" and normalize cleanly.
        let trimmer = spawn_clan_player(&runtime, &mut state, 3, "headless_3", "ClanFormTrim", 10);
        out.clear();
        runtime.on_html_link(&mut state, 3, "clan create   MyClan", &mut out);
        let trimmed_html = npc_html_for(&out, 3);
        assert!(trimmed_html.contains("MyClan"), "missing trimmed clan name in html: {trimmed_html}");
        assert!(trimmed_html.contains("has been created"), "missing success text: {trimmed_html}");
        {
            let st = runtime.store.lock().unwrap();
            let trimmed_clan = st.clan_by_name("MyClan").expect("clan MyClan persisted");
            assert_eq!(trimmed_clan.leader_id, trimmer);
        }

        // Positive control: eligible Lv10+ clanless player creates clan via on_html_link.
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan create MyTestClan", &mut out);
        let created_html = npc_html_for(&out, 1);
        assert!(created_html.contains("MyTestClan"), "missing clan name in html: {created_html}");
        assert!(created_html.contains("has been created"), "missing success text: {created_html}");
        let clan_id = {
            let mut st = runtime.store.lock().unwrap();
            let clan = st.clan_by_name("MyTestClan").expect("clan MyTestClan persisted");
            assert_eq!(clan.leader_id, leader);
            assert_eq!(st.character_by_id(leader).unwrap().clan_id, clan.id);
            assert_eq!(clan.dissolving_expiry_time, 0);
            assert!(st.add_clan_member(member, clan.id, 0).unwrap());
            clan.id
        };
        assert_eq!(state.sessions[&1].actor.as_ref().unwrap().clan_id, clan_id);
        let _ = refresh_actor_equipment_and_stats(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            2,
            false,
            false,
            false,
            &mut Vec::new(),
        );

        // Matching multi-word rejection on ally-create (no silent truncation to "Dark").
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan ally-create Dark Ally", &mut out);
        assert!(npc_html_for(&out, 1).contains("Invalid alliance name."));
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().ally_id, 0);

        // Dissolve confirm notes cooldowns and renders both dissolve and cancel links.
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan dissolve-confirm", &mut out);
        let dissolve_confirm_html = npc_html_for(&out, 1);
        assert!(dissolve_confirm_html.contains("7 days"), "missing 7-day note: {dissolve_confirm_html}");
        assert!(dissolve_confirm_html.contains("10-day"), "missing 10-day note: {dissolve_confirm_html}");
        assert!(
            dissolve_confirm_html.contains(r#"<a action="bypass -h clan dissolve">Dissolve</a>"#),
            "dissolve-confirm missing dissolve link: {dissolve_confirm_html}"
        );
        assert!(
            dissolve_confirm_html.contains(r#"<a action="bypass -h clan menu">Cancel</a>"#),
            "dissolve-confirm missing cancel link: {dissolve_confirm_html}"
        );

        // Negative control: non-leader cannot dissolve clan.
        out.clear();
        runtime.on_html_link(&mut state, 2, "clan dissolve", &mut out);
        assert!(pkts_for(&out, 2).iter().any(|p| p.first() == Some(&0x25)));
        assert!(npc_html_for(&out, 2).contains("Only the clan leader"));
        assert_eq!(
            runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().dissolving_expiry_time,
            0
        );

        // Positive control: leader schedules dissolution via on_html_link.
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan dissolve", &mut out);
        let dissolved_html = npc_html_for(&out, 1);
        assert!(dissolved_html.contains("will dissolve in 7 days"), "unexpected html: {dissolved_html}");
        assert!(
            runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().dissolving_expiry_time > 0
        );
    }

    #[test]
    fn clan_members_view_and_ally_forms_and_multiword_bypass_alignment() {
        let (_temp, runtime) = setup_clan_runtime("members_and_bypass_align");
        let mut state = runtime.state.lock().unwrap();
        let leader = spawn_clan_player(&runtime, &mut state, 1, "headless-account-1", "HeadlessClanLead", 40);
        let dark_member = spawn_clan_player(&runtime, &mut state, 2, "headless-account-2", "Dark", 40);
        let _clanless = spawn_clan_player(&runtime, &mut state, 3, "headless-account-3", "HeadlessSolo", 40);
        let other_leader = spawn_clan_player(&runtime, &mut state, 4, "headless-account-4", "HeadlessOther", 40);
        // Offline member row persisted directly in DB (not in state.char_to_conn).
        let offline_mate = {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account("headless-account-off", "test").unwrap();
            st.create_character(NewCharacterSpec {
                username: "headless-account-off".to_string(),
                name: "HeadlessOffMate".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 20,
                hp: 200.0,
                max_hp: 200.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap()
            .id
        };

        let (clan_id, other_clan_id) = {
            let mut st = runtime.store.lock().unwrap();
            let c1 = st.create_clan("AlphaClan", leader).unwrap();
            st.set_clan_level(c1.id, 5).unwrap();
            assert!(st.add_clan_member(dark_member, c1.id, 0).unwrap());
            assert!(st.add_clan_member(offline_mate, c1.id, 0).unwrap());
            let c2 = st.create_clan("Dark", other_leader).unwrap();
            st.set_clan_level(c2.id, 5).unwrap();
            (c1.id, c2.id)
        };
        for cid in [1u64, 2, 3, 4] {
            let _ = refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                cid,
                false,
                false,
                false,
                &mut Vec::new(),
            );
        }

        let npc_html_for = |outbound: &[OutboundCmd], cid: u64| -> String {
            let pkt = pkts_for(outbound, cid)
                .into_iter()
                .find(|p| p.first() == Some(&0x0f))
                .expect("expected NpcHtmlMessage (0x0f)");
            let mut r = l2_c4_protocol::PacketReader::new(&pkt);
            let _ = r.read_d().unwrap();
            r.read_s().unwrap()
        };

        // Negative control: clanless player sees "No clan." and does not see AlphaClan members.
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 3, "clan members", &mut out);
        let solo_html = npc_html_for(&out, 3);
        assert!(solo_html.contains("No clan."), "unexpected clanless members html: {solo_html}");
        assert!(!solo_html.contains("AlphaClan"));
        assert!(!solo_html.contains("HeadlessClanLead"));

        // Negative control: player in another clan only sees their own clan's roster.
        out.clear();
        runtime.on_html_link(&mut state, 4, "clan members", &mut out);
        let other_html = npc_html_for(&out, 4);
        assert!(other_html.contains("Dark"), "other clan name missing: {other_html}");
        assert!(other_html.contains("HeadlessOther [Leader]"), "other leader missing: {other_html}");
        assert!(!other_html.contains("AlphaClan"));
        assert!(!other_html.contains("HeadlessOffMate"));

        // Positive control: AlphaClan member sees roster, level, cap, online/offline counts, and leader tag.
        out.clear();
        runtime.on_html_link(&mut state, 2, "clan members", &mut out);
        let members_html = npc_html_for(&out, 2);
        assert!(members_html.contains("AlphaClan"), "missing clan name: {members_html}");
        assert!(members_html.contains("Lv5, 3/40 members, 2 online"), "missing counts: {members_html}");
        let leader_line = members_html
            .split("<br1>")
            .find(|line| line.contains("HeadlessClanLead"))
            .expect("missing leader row");
        assert!(leader_line.contains("[Leader]"), "missing leader tag: {leader_line}");
        assert!(leader_line.contains("Online"), "leader should be online: {leader_line}");
        assert!(!leader_line.contains("Offline"), "leader must not be offline: {leader_line}");
        let offline_line = members_html
            .split("<br1>")
            .find(|line| line.contains("HeadlessOffMate"))
            .expect("missing offline member row");
        assert!(!offline_line.contains("[Leader]"), "non-leader tagged as leader: {offline_line}");
        assert!(offline_line.contains("Offline"), "offline member missing Offline: {offline_line}");
        assert!(!offline_line.contains("Online"), "offline member must not be Online: {offline_line}");
        assert!(members_html.contains(r#"<a action="bypass -h clan menu">Back</a>"#));

        // Alliance menu exposes existing ally handlers and forms use canonical C4 <button> markup.
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan ally-menu", &mut out);
        let ally_menu_html = npc_html_for(&out, 1);
        for expected in [
            r#"<a action="bypass -h clan ally-create-form">Create Alliance</a>"#,
            r#"<a action="bypass -h clan ally-info">Alliance Info</a>"#,
            r#"<a action="bypass -h clan ally-invite-form">Invite Clan to Alliance</a>"#,
            r#"<a action="bypass -h clan ally-oust-form">Oust Clan from Alliance</a>"#,
            r#"<a action="bypass -h clan ally-leave">Leave Alliance</a>"#,
            r#"<a action="bypass -h clan ally-crest clear">Remove Alliance Crest</a>"#,
            r#"<a action="bypass -h clan ally-dismiss">Dismiss Alliance</a>"#,
        ] {
            assert!(ally_menu_html.contains(expected), "ally-menu missing {expected}: {ally_menu_html}");
        }

        out.clear();
        runtime.on_html_link(&mut state, 1, "clan ally-invite-form", &mut out);
        let ally_invite_form_html = npc_html_for(&out, 1);
        assert!(ally_invite_form_html.contains(r#"<edit var="allytarget" width=160 height=16 length=16>"#));
        assert!(ally_invite_form_html.contains(
            r#"<button value="Invite" action="bypass -h clan ally-invite $allytarget" width=75 height=21 back="L2UI_ch3.Btn1_normalOn" fore="L2UI_ch3.Btn1_normal">"#
        ));
        assert!(!ally_invite_form_html.contains(r#"<a action="bypass -h clan ally-invite $allytarget">"#));

        out.clear();
        runtime.on_html_link(&mut state, 1, "clan ally-oust-form", &mut out);
        let ally_oust_form_html = npc_html_for(&out, 1);
        assert!(ally_oust_form_html.contains(r#"<edit var="allyclan" width=160 height=16 length=16>"#));
        assert!(ally_oust_form_html.contains(
            r#"<button value="Oust" action="bypass -h clan ally-oust $allyclan" width=75 height=21 back="L2UI_ch3.Btn1_normalOn" fore="L2UI_ch3.Btn1_normal">"#
        ));
        assert!(!ally_oust_form_html.contains(r#"<a action="bypass -h clan ally-oust $allyclan">"#));

        // Attach a nearby talked NPC for transfer-leader checks.
        let vm_id = state.npc_world.allocate_id();
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: vm_id,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 10.0,
            y: 10.0,
            z: 0.0,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let vm_tmpl = Arc::clone(runtime.world_data.npc_templates.get(&7070).expect("npc 7070"));
        state.npc_world.npcs.insert(
            vm_id,
            NpcInstance {
                id: vm_id,
                template: vm_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 10,
                home_y: 10,
                home_z: 0,
            },
        );
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            object_id: vm_id,
            self_id: 7070,
            name: "Village Master".to_string(),
            title: String::new(),
        });

        // transfer-leader: multi-word name must NOT silently truncate to member "Dark".
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan transfer-leader Dark Knight", &mut out);
        assert!(npc_html_for(&out, 1).contains("not a member"));
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().leader_id, leader);

        // transfer-leader: leading spaces from split(' ') must align and trim cleanly.
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan transfer-leader   Dark", &mut out);
        assert!(npc_html_for(&out, 1).contains("transferred to"));
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().leader_id, dark_member);

        // Move leadership back to leader for alliance tests (via conn 2).
        state.sessions.get_mut(&2).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            object_id: vm_id,
            self_id: 7070,
            name: "Village Master".to_string(),
            title: String::new(),
        });
        out.clear();
        runtime.on_html_link(&mut state, 2, "clan transfer-leader HeadlessClanLead", &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().leader_id, leader);

        // Create alliance and also give conn 4 a clan leader named "Short" for ally-invite truncation check.
        let short_leader = spawn_clan_player(&runtime, &mut state, 5, "headless-account-5", "Short", 40);
        let short_clan_id = {
            let mut st = runtime.store.lock().unwrap();
            let c = st.create_clan("ShortClan", short_leader).unwrap();
            st.set_clan_level(c.id, 5).unwrap();
            c.id
        };
        let _ = refresh_actor_equipment_and_stats(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            5,
            false,
            false,
            false,
            &mut Vec::new(),
        );
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan ally-create AlignAlly", &mut out);
        let ally_id = runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().ally_id;
        assert!(ally_id > 0);

        // ally-invite: whitespace-only and multi-word names must NOT match empty or truncate to "Short".
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan ally-invite   ", &mut out);
        assert!(npc_html_for(&out, 1).contains("not online"));
        assert!(state.sessions[&5].pending_ally_invite.is_none());

        out.clear();
        runtime.on_html_link(&mut state, 1, "clan ally-invite Short Name", &mut out);
        assert!(npc_html_for(&out, 1).contains("not online"));
        assert!(state.sessions[&5].pending_ally_invite.is_none());

        // ally-invite: leading spaces from split(' ') align cleanly and invite "HeadlessOther".
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan ally-invite   HeadlessOther", &mut out);
        assert!(state.sessions[&4].pending_ally_invite.is_some());
        out.clear();
        runtime.on_html_link(&mut state, 4, "clan ally-accept", &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(other_clan_id).unwrap().ally_id, ally_id);

        // ally-oust: multi-word name must NOT silently truncate to member clan "Dark".
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan ally-oust Dark Knights", &mut out);
        assert!(npc_html_for(&out, 1).contains("Clan not found."));
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(other_clan_id).unwrap().ally_id, ally_id);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(short_clan_id).unwrap().ally_id, 0);

        // ally-oust: leading spaces align cleanly and oust "Dark".
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan ally-oust   Dark", &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(other_clan_id).unwrap().ally_id, 0);

        // ally-crest: leading spaces must set the crest rather than accidentally clearing it.
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan ally-crest   banner9", &mut out);
        let crest_id = runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().ally_crest_id;
        assert!(crest_id > 0, "leading-space crest payload must not clear crest");
        assert_eq!(
            runtime.store.lock().unwrap().fetch_clan_crest(crest_id).map(|c| c.data),
            Some(b"banner9".to_vec())
        );

        // ally-crest clear removes the crest.
        out.clear();
        runtime.on_html_link(&mut state, 1, "clan ally-crest clear", &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_by_id(clan_id).unwrap().ally_crest_id, 0);
    }
}
