//! Player clan lifecycle (create / invite / join / leave / dissolve) and party invites.

use l2_c4_protocol::game_requests::SetPledgeCrestOutcome;
use l2_c4_protocol::game_responses::{encode_action_failed, encode_ask_for_team_up, encode_ask_join_pledge, encode_join_pledge, encode_manage_pledge_power, encode_pledge_crest, encode_pledge_info, encode_pledge_show_member_list_delete, encode_pledge_show_member_list_delete_all};
use l2_c4_protocol::social_responses::{
    encode_pledge_show_info_update, encode_pledge_show_member_list_add,
    encode_pledge_show_member_list_all, encode_pledge_show_member_list_update,
    PLEDGE_ALL_HEADER_INTS,
};

use crate::persistence::{ClanRecord, WorldStore};

use super::*;
use super::items::refresh_actor_equipment_and_stats;

/// `ClanRules.CP_CL_JOIN_CLAN`.
pub(super) const CLAN_PRIV_JOIN: i32 = 1;
/// `ClanRules.CP_CL_GIVE_TITLE`.
const CLAN_PRIV_GIVE_TITLE: i32 = 2;
/// `ClanRules.CP_CL_MANAGE_CREST`.
const CLAN_PRIV_MANAGE_CREST: i32 = 8;
/// `ClanRules.CP_ALL`.
const CLAN_PRIV_ALL: i32 = 2047;
const CLAN_CREATE_MIN_LEVEL: i32 = 10;
const CLAN_TITLE_MIN_LEVEL: i32 = 3;
const CLAN_CREST_MIN_LEVEL: i32 = 3;
const MAX_CLAN_TITLE_UTF16: usize = 32;
const MAX_CLAN_CREST_BYTES: usize = 256;
/// `RelationChanged` relation bits (C4 client: clan member / clan leader).
pub(super) const CLAN_RELATION_MEMBER: i32 = 0x40;
pub(super) const CLAN_RELATION_LEADER: i32 = 0x80;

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

fn speak_to(state: &mut WorldState, conn_id: u64, actor_id: i64, name: &str, text: &str, outbound: &mut Vec<OutboundCmd>) {
    let pkt = encode_speak(actor_id as i32, CHAT_ALL, name, text);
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

pub(super) fn build_pledge_info_packet(store: &WorldStore, state: &WorldState, clan: &ClanRecord, now_ms: u64) -> Vec<u8> {
    let leader_level = store
        .character_by_id(clan.leader_id)
        .map(|c| c.level)
        .unwrap_or(0);
    let dissolving = if clan.dissolving_expiry_time > now_ms as i64 {
        3
    } else {
        0
    };
    encode_pledge_show_info_update(
        clan.id as i32,
        clan.crest_id,
        clan.level,
        super::siege::castle_owner_id_for_clan(state, clan.id),
        0,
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
        0,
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

/// C4 `RelationChanged` relation bitmask for a target actor: `0` when clanless,
/// otherwise `0x40` (clan member) plus `0x80` when the target leads the clan.
/// Clan-war relation bits are not modelled while no native clan-war state exists.
pub(super) fn relation_mask_for_target(
    target_clan_id: i64,
    target_char_id: i64,
    clan_leader_id: i64,
) -> i32 {
    if target_clan_id == 0 {
        return 0;
    }
    let mut relation = CLAN_RELATION_MEMBER;
    if clan_leader_id == target_char_id {
        relation |= CLAN_RELATION_LEADER;
    }
    relation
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
            let name = parts.get(2).copied().unwrap_or("");
            create_clan(runtime, state, conn_id, name, outbound);
        }
        "dissolve" => dissolve_clan(runtime, state, conn_id, outbound),
        "menu" => clan_html(state, conn_id, "menu", outbound),
        "create-form" => clan_html(
            state,
            conn_id,
            "Create Clan:<br>Enter Clan Name:<br><a action=\"bypass -h clan create $name\">Create</a>",
            outbound,
        ),
        "dissolve-confirm" => clan_html(state, conn_id, "Dissolve this clan?", outbound),
        "members" => clan_html(state, conn_id, "Clan Members", outbound),
        "level-info" => clan_html(state, conn_id, "Clan Levels", outbound),
        _ => {}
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
    if current_clan != 0 || level < CLAN_CREATE_MIN_LEVEL {
        clan_html(state, conn_id, "You cannot create a clan yet.", outbound);
        return;
    }
    let Ok(name) = l2_clan_core::rules::validate_clan_name(raw_name) else {
        clan_html(state, conn_id, "Invalid clan name.", outbound);
        return;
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
        return;
    }
    let (clan, member_ids) = {
        let Ok(mut store) = runtime.store.lock() else {
            return;
        };
        let Some(clan) = store.clan_by_id(clan_id) else {
            return;
        };
        if clan.leader_id != char_id {
            drop(store);
            clan_html(state, conn_id, "Only the clan leader may dissolve the clan.", outbound);
            return;
        }
        match store.dissolve_clan(clan_id, char_id) {
            Ok(Some(ids)) => (clan, ids),
            _ => {
                drop(store);
                clan_html(state, conn_id, "Failed to dissolve clan.", outbound);
                return;
            }
        }
    };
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
    let del_all = encode_pledge_show_member_list_delete_all();
    for cid in &conns {
        if let Some(session) = state.sessions.get_mut(cid) {
            if let Some(actor) = session.actor.as_mut() {
                actor.clan_id = 0;
                actor.clan_privileges = 0;
            }
        }
        queue_send(&mut state.sessions, *cid, &del_all, outbound);
        let _ = refresh_actor_equipment_and_stats(
            &runtime.world_data,
            &runtime.store,
            state,
            *cid,
            true,
            true,
            false,
            outbound,
        );
    }
    speak_to(
        state,
        conn_id,
        char_id,
        &char_name,
        &format!("Clan {} has been dissolved.", clan.name),
        outbound,
    );
    clan_html(
        state,
        conn_id,
        &format!("Clan <font color=\"LEVEL\">{}</font> has been dissolved.", clan.name),
        outbound,
    );
}

impl GameRuntime {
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
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let Some((target_char_id, _tname, _tlvl, target_clan, _)) = actor_info(state, target_conn) else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let can_invite = clan_id != 0
            && (privileges & CLAN_PRIV_JOIN) == CLAN_PRIV_JOIN
            && target_char_id != requestor_id
            && target_clan == 0;
        let clan = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            if can_invite {
                store.clan_by_id(clan_id)
            } else {
                None
            }
        };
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
        let requestor_ok = actor_info(state, invite.requestor_conn).is_some_and(|(_, _, _, c, p)| {
            c == invite.clan_id && (p & CLAN_PRIV_JOIN) == CLAN_PRIV_JOIN
        });
        if !requestor_ok {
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
        }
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
        if is_leader {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let removed = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            store.remove_clan_member(char_id).unwrap_or(false)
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

    pub(super) fn on_ask_for_team_up(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        name: &str,
        distribution: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let fail = encode_action_failed();
        let Some((_, speaker_name, _, _, _)) = actor_info(state, conn_id) else {
            return;
        };
        let target = name.trim();
        if target.is_empty() {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let target_conn = state.sessions.iter().find_map(|(&cid, s)| {
            if cid != conn_id
                && s.phase == ConnPhase::InWorld
                && s.actor
                    .as_ref()
                    .is_some_and(|a| a.name.eq_ignore_ascii_case(target))
            {
                Some(cid)
            } else {
                None
            }
        });
        let Some(target_conn) = target_conn else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let pkt = encode_ask_for_team_up(&speaker_name, distribution);
        queue_send(&mut state.sessions, target_conn, &pkt, outbound);
    }

    pub(super) fn on_answer_for_team_up(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _answer: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        // Human-to-human party invites have no pending companion invite in the JS
        // server, so an answer without one is rejected the same way.
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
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
    /// (`PledgeCrest` `0x6c`), or `ActionFailed` when the crest does not exist.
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
            store.fetch_clan_crest(crest_id).filter(|crest| {
                crest.kind == "pledge" && !crest.data.is_empty() && crest.data.len() <= MAX_CLAN_CREST_BYTES
            })
        } else {
            None
        };
        match crest {
            Some(crest) => {
                let pkt = encode_pledge_crest(crest.id, &crest.data);
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            }
            None => {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
        }
    }

    /// Handles `RequestSetPledgeCrest` (`0x53`): validates the upload (privilege,
    /// dissolving state, level `>= 3`, `<= 256` bytes), stores the crest and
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
        if clan_id == 0
            || (privileges & CLAN_PRIV_MANAGE_CREST) != CLAN_PRIV_MANAGE_CREST
            || data.len() > MAX_CLAN_CREST_BYTES
        {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let now_ms = state.epoch_now_ms();
        let clan_ok = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            store.clan_by_id(clan_id).is_some_and(|clan| {
                clan.dissolving_expiry_time <= now_ms
                    && (data.is_empty() || clan.level >= CLAN_CREST_MIN_LEVEL)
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

        // The native UserInfo/CharInfo wire builders do not yet carry crest ids,
        // so online members receive PledgeShowInfoUpdate (0x88) with the new crest.
        let (info_pkt, clan_conns) = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            let Some(clan) = store.clan_by_id(clan_id) else {
                return;
            };
            (
                build_pledge_info_packet(&store, state, &clan, now_ms.max(0) as u64),
                online_clan_conns(state, clan_id),
            )
        };
        for cid in clan_conns {
            queue_send(&mut state.sessions, cid, &info_pkt, outbound);
        }
    }

    /// Handles `RequestGiveNickName` (`0x55`): clan members with `CP_CL_GIVE_TITLE`
    /// in a level `>= 3` clan set an online member's title.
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
        if clan_id == 0
            || (privileges & CLAN_PRIV_GIVE_TITLE) != CLAN_PRIV_GIVE_TITLE
            || title.encode_utf16().count() > MAX_CLAN_TITLE_UTF16
        {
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
            if clan.level < CLAN_TITLE_MIN_LEVEL {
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

        // UserInfo to the target, CharInfo to the target's viewers.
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
                let value = privileges_arg & CLAN_PRIV_ALL;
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
                let info_pkt = {
                    let Ok(store) = self.store.lock() else {
                        return;
                    };
                    let Some(clan) = store.clan_by_id(clan_id) else {
                        return;
                    };
                    build_pledge_info_packet(&store, state, &clan, state.epoch_now_ms().max(0) as u64)
                };
                queue_send(&mut state.sessions, target_conn, &info_pkt, outbound);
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
        if clan.leader_id != char_id {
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
        if member.id == char_id {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let removed = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            store.remove_clan_member(member.id).unwrap_or(false)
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
            broadcast_relation_changed_for(state, target_conn, 0, None, outbound);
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
    let Some((char_id, karma, neighbors)) = state.sessions.get(&conn_id).and_then(|s| {
        let actor = s.actor.as_ref()?;
        Some((
            actor.char_id,
            actor.karma,
            s.known_actors.iter().copied().collect::<Vec<_>>(),
        ))
    }) else {
        return;
    };
    let relation = match clan_leader {
        Some(leader_id) => relation_mask_for_target(target_clan_id, char_id, leader_id),
        None => 0,
    };
    let auto_attackable = i32::from(karma > 0);
    let pkt = encode_relation_changed(char_id as i32, relation, auto_attackable, karma, 0);
    for other_id in neighbors {
        if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
            queue_send(&mut state.sessions, other_conn, &pkt, outbound);
        }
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
