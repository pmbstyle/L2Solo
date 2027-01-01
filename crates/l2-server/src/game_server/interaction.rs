//! Chat, friend list, block list, target selection, restart and logout handlers.

use l2_c4_protocol::game_requests::BlockRequest;
use l2_c4_protocol::game_responses::{encode_console_text, ConsoleParam};
use l2_c4_protocol::s2c_world_responses::encode_friend_say;
use l2_c4_protocol::social_responses::{
    encode_etc_status_update, encode_friend_list, encode_friend_recv_request,
};

use super::*;

use l2_siege_core::olympiad::HERO_VOICE_COOLDOWN_MS;

const CHAT_FLOOD_WINDOW_MS: u64 = 2_000;
const CHAT_FLOOD_MAX_MSGS: usize = 6;
const FRIEND_INVITE_TIMEOUT_MS: u64 = 30_000;

// Canonical C4 SystemMessage IDs for friend list and block/ignore list feedback.
const SYSMSG_FRIEND_ADDED: i32 = 132;
const SYSMSG_FRIEND_REMOVED: i32 = 133;
const SYSMSG_FRIEND_SELF: i32 = 165;
const SYSMSG_FRIEND_ALREADY: i32 = 167;
const SYSMSG_FRIEND_REQ_SENT: i32 = 168;
const SYSMSG_FRIEND_NOT_FOUND: i32 = 170;
const SYSMSG_FRIEND_NOT_ON_LIST: i32 = 171;
const SYSMSG_MSG_REFUSAL_TARGET: i32 = 176;
const SYSMSG_MSG_REFUSAL_ON: i32 = 177;
const SYSMSG_MSG_REFUSAL_OFF: i32 = 178;
const SYSMSG_FRIEND_DELETED: i32 = 481;
const SYSMSG_FRIENDS_LIST_HEADER: i32 = 487;
const SYSMSG_FRIEND_ONLINE: i32 = 488;
const SYSMSG_FRIEND_OFFLINE: i32 = 489;
const SYSMSG_LIST_FOOTER: i32 = 490;
const SYSMSG_FRIEND_LOGGED_IN: i32 = 503;
const SYSMSG_FRIEND_ADD_FAILED: i32 = 526;
const SYSMSG_IGNORE_LIST_HEADER: i32 = 613;
const SYSMSG_S1_S2: i32 = 614;
const SYSMSG_IGNORE_ADD_FAILED: i32 = 615;
const SYSMSG_IGNORE_DEL_FAILED: i32 = 616;
const SYSMSG_IGNORE_ADDED: i32 = 617;
const SYSMSG_IGNORE_REMOVED: i32 = 618;
const SYSMSG_IGNORED_BY_TARGET: i32 = 619;

/// Returns `true` when `target_session` blocks messages or invites from `sender_char_id`.
pub(super) fn is_blocked_from(target_session: &ConnSession, sender_char_id: i64) -> bool {
    target_session.all_block || target_session.blocked_ids.contains(&sender_char_id)
}

fn block_reject_sysmsg(target_session: &ConnSession, target_name: &str) -> Vec<u8> {
    if target_session.all_block {
        encode_console_text(SYSMSG_MSG_REFUSAL_TARGET, &[])
    } else {
        encode_console_text(SYSMSG_IGNORED_BY_TARGET, &[ConsoleParam::Text(target_name)])
    }
}

/// Notifies online friends of login (`online = true`) or logout (`online = false`)
/// using C4 `SystemMessage (0x64)` + refreshed `FriendList (0xfa)`.
pub(super) fn notify_online_friends_presence(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    self_conn_id: u64,
    self_name: &str,
    online: bool,
    friend_ids: impl IntoIterator<Item = i64>,
    outbound: &mut Vec<OutboundCmd>,
) {
    let targets: Vec<(i64, u64)> = friend_ids
        .into_iter()
        .filter_map(|fid| {
            let &f_conn = state.char_to_conn.get(&fid)?;
            (f_conn != self_conn_id).then_some((fid, f_conn))
        })
        .collect();
    if targets.is_empty() {
        return;
    }
    let msg_id = if online {
        SYSMSG_FRIEND_LOGGED_IN
    } else {
        SYSMSG_FRIEND_OFFLINE
    };
    let msg_pkt = encode_console_text(msg_id, &[ConsoleParam::Text(self_name)]);
    let list_pkts: Vec<(u64, Vec<u8>)> = {
        let Ok(st) = store.lock() else {
            return;
        };
        targets
            .iter()
            .map(|&(fid, f_conn)| {
                let rows = st.list_friends(fid).unwrap_or_default();
                let entries: Vec<(i32, &str, bool, i32)> = rows
                    .iter()
                    .map(|(other_id, other_name)| {
                        let is_online = state.char_to_conn.contains_key(other_id);
                        (
                            *other_id as i32,
                            other_name.as_str(),
                            is_online,
                            if is_online { *other_id as i32 } else { 0 },
                        )
                    })
                    .collect();
                (f_conn, encode_friend_list(&entries))
            })
            .collect()
    };
    for (f_conn, list_pkt) in list_pkts {
        queue_send(&mut state.sessions, f_conn, &msg_pkt, outbound);
        queue_send(&mut state.sessions, f_conn, &list_pkt, outbound);
    }
}

fn check_and_record_chat_flood(session: &mut ConnSession, now_ms: u64) -> bool {
    session
        .recent_chat_ms
        .retain(|&ts| now_ms.saturating_sub(ts) < CHAT_FLOOD_WINDOW_MS);
    if session.recent_chat_ms.len() >= CHAT_FLOOD_MAX_MSGS {
        return false;
    }
    session.recent_chat_ms.push(now_ms);
    true
}

impl GameRuntime {
    pub(super) fn on_speak(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        kind: i32,
        raw_text: String,
        target: Option<String>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, speaker_name, neighbors, clan_id, clan_ally_id)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                s.actor.as_ref().map(|a| {
                    (
                        a.char_id,
                        a.name.clone(),
                        s.known_actors.iter().copied().collect::<Vec<_>>(),
                        a.clan_id,
                        a.clan_ally_id,
                    )
                })
            })
        else {
            return;
        };

        if !matches!(
            kind,
            CHAT_ALL
                | CHAT_SHOUT
                | CHAT_TELL
                | CHAT_CLAN
                | CHAT_TRADE
                | CHAT_ALLY
                | CHAT_HERO_VOICE
                | super::party::CHAT_PARTY
                | super::party::CHAT_COMMAND_CHANNEL
        ) {
            return;
        }

        let text: String = raw_text.chars().take(MAX_SPEAK_CHARS).collect();
        // Route typed whispers through the normal block, flood and delivery
        // checks. A malformed private message must never escape to local chat.
        #[cfg(feature = "bots")]
        let (kind, text, target) = if kind == CHAT_ALL
            && let Some((op, args)) = text.trim().split_once(char::is_whitespace)
            && matches!(op.to_ascii_lowercase().as_str(), "/tell" | ".tell" | "/w" | ".w")
        {
            let (who, message) = args.trim().split_once(char::is_whitespace).unwrap_or(("", ""));
            (CHAT_TELL, message.trim().to_owned(), Some(who.to_owned()))
        } else {
            (kind, text, target)
        };
        let actor_id = char_id as i32;

        if kind == CHAT_ALL && text == ".admin" {
            super::admin::open_admin_panel(&self.world_data, state, conn_id, outbound);
            return;
        }
        if kind == CHAT_ALL
            && text == ".class"
            && state.sim.config.general.auto_class_master
        {
            super::admin::send_auto_class_master_dialog(&self.world_data, state, conn_id, outbound);
            return;
        }
        if kind == CHAT_ALL {
            if text.trim() == ".cc" {
                self.on_command_channel_command(state, conn_id, "", outbound);
                return;
            }
            if let Some(rest) = text.strip_prefix(".cc ") {
                self.on_command_channel_command(state, conn_id, rest, outbound);
                return;
            }
        }

        // Per-session sliding-window flood guard for non-command chat.
        let now_ms = state.wall_clock.now_ms();
        let flood_ok = state
            .sessions
            .get_mut(&conn_id)
            .is_some_and(|s| check_and_record_chat_flood(s, now_ms));
        if !flood_ok {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        if kind == CHAT_CLAN {
            if clan_id == 0 {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let pkt = encode_speak(actor_id, CHAT_CLAN, &speaker_name, &text);
            let clan_conns: Vec<u64> = state
                .sessions
                .iter()
                .filter_map(|(&cid, s)| {
                    let a = s.actor.as_ref()?;
                    (s.phase == ConnPhase::InWorld && a.clan_id == clan_id).then_some(cid)
                })
                .collect();
            for dst_conn in clan_conns {
                queue_send(&mut state.sessions, dst_conn, &pkt, outbound);
            }
            #[cfg(feature = "bots")]
            super::bots::companions::speech::clan_chat(self, state, conn_id, clan_id, &text, outbound);
            return;
        }

        if kind == CHAT_ALLY {
            if clan_ally_id == 0 {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let pkt = encode_speak(actor_id, CHAT_ALLY, &speaker_name, &text);
            let ally_conns: Vec<u64> = state
                .sessions
                .iter()
                .filter_map(|(&cid, s)| {
                    let a = s.actor.as_ref()?;
                    (s.phase == ConnPhase::InWorld && a.clan_ally_id == clan_ally_id).then_some(cid)
                })
                .collect();
            for dst_conn in ally_conns {
                queue_send(&mut state.sessions, dst_conn, &pkt, outbound);
            }
            return;
        }

        #[cfg(feature = "bots")]
        if kind == CHAT_ALL && text.trim_start().starts_with(['.', '/'])
            && super::party::command::chat(self, state, conn_id, &text, outbound) {
            return;
        }

        #[cfg(feature = "bots")]
        if kind == CHAT_ALL && text.trim().eq_ignore_ascii_case(".buff") {
            super::bots::buff_service::request(self, state, conn_id, outbound);
            return;
        }

        #[cfg(feature = "bots")]
        if kind == CHAT_ALL && matches!(text.trim(), ".companions" | ".companion-control") {
            super::bots::companions::panel::handle(self, state, conn_id, &["companion-control"], outbound);
            return;
        }

        if kind == CHAT_HERO_VOICE {
            if !super::olympiad::is_active_hero(state, char_id) {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let ready = state
                .sessions
                .get(&conn_id)
                .is_some_and(|s| now_ms >= s.hero_voice_next_ms);
            if !ready {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.hero_voice_next_ms = now_ms.saturating_add(HERO_VOICE_COOLDOWN_MS);
            }
            let pkt = encode_speak(actor_id, CHAT_HERO_VOICE, &speaker_name, &text);
            let all_conns: Vec<u64> = state
                .char_to_conn
                .values()
                .copied()
                .filter(|&dst_conn| {
                    dst_conn == conn_id
                        || !state
                            .sessions
                            .get(&dst_conn)
                            .is_some_and(|s| is_blocked_from(s, char_id))
                })
                .collect();
            for dst_conn in all_conns {
                queue_send(&mut state.sessions, dst_conn, &pkt, outbound);
            }
            return;
        }

        if kind == CHAT_TELL {
            let target_name = target.as_deref().map(str::trim).unwrap_or("");
            let trimmed_text = text.trim();
            if target_name.is_empty() || trimmed_text.is_empty() {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let target_conn = state.sessions.iter().find_map(|(&cid, s)| {
                if s.phase == ConnPhase::InWorld
                    && s.actor
                        .as_ref()
                        .is_some_and(|a| a.name.eq_ignore_ascii_case(target_name))
                {
                    Some(cid)
                } else {
                    None
                }
            });
            let Some(dst_conn) = target_conn else {
                #[cfg(feature = "bots")]
                if let Some(id) = state.sim.living.named(target_name) {
                    let name = &state.sim.living.bots[state.sim.living.by_id[&id]].name;
                    let echo = encode_speak(actor_id, CHAT_TELL, &format!("->{name}"), trimmed_text);
                    queue_send(&mut state.sessions, conn_id, &echo, outbound);
                    super::bots::companions::speech::direct_message(
                        self, state, conn_id, id, trimmed_text, outbound,
                    );
                    return;
                }
                if super::bots::whisper_to_visible_bot(
                    state,
                    conn_id,
                    actor_id,
                    target_name,
                    trimmed_text,
                    outbound,
                ) {
                    return;
                }
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            if dst_conn != conn_id {
                let reject_msg = state
                    .sessions
                    .get(&dst_conn)
                    .filter(|s| is_blocked_from(s, char_id))
                    .map(|s| {
                        let dst_name = s
                            .actor
                            .as_ref()
                            .map(|a| a.name.as_str())
                            .unwrap_or(target_name);
                        block_reject_sysmsg(s, dst_name)
                    });
                if let Some(msg) = reject_msg {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    queue_send(&mut state.sessions, conn_id, &msg, outbound);
                    return;
                }
            }
            let dst_name = state
                .sessions
                .get(&dst_conn)
                .and_then(|s| s.actor.as_ref().map(|a| a.name.clone()))
                .unwrap_or_else(|| target_name.to_string());
            let pkt = encode_speak(actor_id, CHAT_TELL, &speaker_name, trimmed_text);
            queue_send(&mut state.sessions, dst_conn, &pkt, outbound);
            if dst_conn != conn_id {
                let echo = encode_speak(actor_id, CHAT_TELL, &format!("->{dst_name}"), trimmed_text);
                queue_send(&mut state.sessions, conn_id, &echo, outbound);
            }
            return;
        }

        // Party chat (`Say2` type 3): relay to every member of the speaker's
        // party, including the speaker (no party -> ActionFailed).
        if kind == super::party::CHAT_PARTY {
            if !super::party::relay_party_speak(self, state, conn_id, &speaker_name, &text, outbound) {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
            return;
        }

        // Command-channel chat (`Say2` type 15).
        if kind == super::party::CHAT_COMMAND_CHANNEL {
            if !super::party::relay_command_channel_speak(state, conn_id, &speaker_name, &text, outbound) {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
            return;
        }

        let pkt = encode_speak(actor_id, kind, &speaker_name, &text);
        if kind == CHAT_SHOUT || kind == CHAT_TRADE {
            let all_conns: Vec<u64> = state
                .char_to_conn
                .values()
                .copied()
                .filter(|&dst_conn| {
                    dst_conn == conn_id
                        || !state
                            .sessions
                            .get(&dst_conn)
                            .is_some_and(|s| is_blocked_from(s, char_id))
                })
                .collect();
            for dst_conn in all_conns {
                queue_send(&mut state.sessions, dst_conn, &pkt, outbound);
            }
        } else {
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            #[cfg(feature = "bots")]
            if kind == CHAT_ALL {
                super::bots::companions::speech::local(self, state, conn_id, &text, outbound);
            }
            for other_id in neighbors {
                if let Some(&other_conn) = state.char_to_conn.get(&other_id)
                    && other_conn != conn_id
                    && !state
                        .sessions
                        .get(&other_conn)
                        .is_some_and(|s| is_blocked_from(s, char_id))
                {
                    queue_send(&mut state.sessions, other_conn, &pkt, outbound);
                }
            }
        }
    }

    fn send_friend_list_for(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        emit_text: bool,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let rows = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            st.list_friends(char_id).unwrap_or_default()
        };
        if emit_text {
            let header = encode_console_text(SYSMSG_FRIENDS_LIST_HEADER, &[]);
            queue_send(&mut state.sessions, conn_id, &header, outbound);
            for (fid, fname) in &rows {
                let msg_id = if state.char_to_conn.contains_key(fid) {
                    SYSMSG_FRIEND_ONLINE
                } else {
                    SYSMSG_FRIEND_OFFLINE
                };
                let line = encode_console_text(msg_id, &[ConsoleParam::Text(fname)]);
                queue_send(&mut state.sessions, conn_id, &line, outbound);
            }
            let footer = encode_console_text(SYSMSG_LIST_FOOTER, &[]);
            queue_send(&mut state.sessions, conn_id, &footer, outbound);
        }
        let entries: Vec<(i32, &str, bool, i32)> = rows
            .iter()
            .map(|(fid, fname)| {
                let is_online = state.char_to_conn.contains_key(fid);
                (
                    *fid as i32,
                    fname.as_str(),
                    is_online,
                    if is_online { *fid as i32 } else { 0 },
                )
            })
            .collect();
        let pkt = encode_friend_list(&entries);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    fn send_block_list_for(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let rows = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            st.load_blocks(char_id).map(|(b, _)| b).unwrap_or_default()
        };
        let header = encode_console_text(SYSMSG_IGNORE_LIST_HEADER, &[]);
        queue_send(&mut state.sessions, conn_id, &header, outbound);
        for (_, name) in &rows {
            let line = encode_console_text(
                SYSMSG_S1_S2,
                &[ConsoleParam::Text(name), ConsoleParam::Text("")],
            );
            queue_send(&mut state.sessions, conn_id, &line, outbound);
        }
        let footer = encode_console_text(SYSMSG_LIST_FOOTER, &[]);
        queue_send(&mut state.sessions, conn_id, &footer, outbound);
    }

    /// Handles `RequestFriendInvite` (`0x5e`).
    pub(super) fn on_friend_invite(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        raw_name: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, name)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| (a.char_id, a.name.clone())))
        else {
            return;
        };
        let target_name = raw_name.trim();
        if target_name.is_empty() {
            let fail = encode_action_failed();
            let msg = encode_console_text(SYSMSG_FRIEND_NOT_FOUND, &[]);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            return;
        }
        if target_name.eq_ignore_ascii_case(&name) {
            let fail = encode_action_failed();
            let msg = encode_console_text(SYSMSG_FRIEND_SELF, &[]);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            return;
        }
        let target = state.sessions.iter().find_map(|(&cid, s)| {
            let a = s.actor.as_ref()?;
            (cid != conn_id
                && s.phase == ConnPhase::InWorld
                && a.name.eq_ignore_ascii_case(target_name))
            .then_some((cid, a.char_id, a.name.clone()))
        });
        let Some((target_conn, target_char_id, canonical_target_name)) = target else {
            let fail = encode_action_failed();
            let msg = encode_console_text(SYSMSG_FRIEND_NOT_FOUND, &[]);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            return;
        };
        let now_ms = state.wall_clock.now_ms();
        let already_friend = state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.friend_ids.contains(&target_char_id));
        if already_friend {
            let fail = encode_action_failed();
            let msg = encode_console_text(
                SYSMSG_FRIEND_ALREADY,
                &[ConsoleParam::Text(&canonical_target_name)],
            );
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            return;
        }
        let block_msg = state
            .sessions
            .get(&target_conn)
            .filter(|s| is_blocked_from(s, char_id))
            .map(|s| block_reject_sysmsg(s, &canonical_target_name));
        if let Some(msg) = block_msg {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            return;
        }
        let busy = state.sessions.get(&target_conn).is_some_and(|s| {
            s.pending_friend_invite
                .as_ref()
                .is_some_and(|inv| inv.expires_ms > now_ms)
        });
        if busy {
            let fail = encode_action_failed();
            let msg = encode_console_text(SYSMSG_FRIEND_ADD_FAILED, &[]);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            return;
        }
        if let Some(target_session) = state.sessions.get_mut(&target_conn) {
            target_session.pending_friend_invite = Some(PendingFriendInvite {
                requestor_char_id: char_id,
                requestor_name: name.clone(),
                expires_ms: now_ms.saturating_add(FRIEND_INVITE_TIMEOUT_MS),
            });
        }
        let pkt = encode_friend_recv_request(&name);
        let msg = encode_console_text(SYSMSG_FRIEND_REQ_SENT, &[ConsoleParam::Text(&name)]);
        queue_send(&mut state.sessions, target_conn, &pkt, outbound);
        queue_send(&mut state.sessions, target_conn, &msg, outbound);
    }

    /// Handles `RequestAnswerFriendInvite` (`0x5f`).
    pub(super) fn on_answer_friend_invite(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        response: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, char_name)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| (a.char_id, a.name.clone())))
        else {
            return;
        };
        let invite = state
            .sessions
            .get_mut(&conn_id)
            .and_then(|s| s.pending_friend_invite.take());
        let Some(invite) = invite else {
            let fail = encode_action_failed();
            let msg = encode_console_text(SYSMSG_FRIEND_NOT_FOUND, &[]);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            return;
        };
        let now_ms = state.wall_clock.now_ms();
        let req_conn_opt = state.char_to_conn.get(&invite.requestor_char_id).copied();
        let Some(req_conn) = req_conn_opt.filter(|_| invite.expires_ms > now_ms) else {
            if let Some(rc) = req_conn_opt {
                let res = encode_console_text(SYSMSG_FRIEND_ADD_FAILED, &[]);
                queue_send(&mut state.sessions, rc, &res, outbound);
            }
            let fail = encode_action_failed();
            let msg = encode_console_text(SYSMSG_FRIEND_NOT_FOUND, &[]);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            return;
        };
        if response != 1 {
            let res = encode_console_text(SYSMSG_FRIEND_ADD_FAILED, &[]);
            queue_send(&mut state.sessions, req_conn, &res, outbound);
            return;
        }
        let added = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            st.add_friend_pair(invite.requestor_char_id, char_id)
        };
        match added {
            Ok(true) => {
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.friend_ids.insert(invite.requestor_char_id);
                }
                if let Some(s) = state.sessions.get_mut(&req_conn) {
                    s.friend_ids.insert(char_id);
                }
                let msg_to_req = encode_console_text(
                    SYSMSG_FRIEND_ADDED,
                    &[ConsoleParam::Text(&char_name)],
                );
                let msg_to_tgt = encode_console_text(
                    SYSMSG_FRIEND_ADDED,
                    &[ConsoleParam::Text(&invite.requestor_name)],
                );
                queue_send(&mut state.sessions, req_conn, &msg_to_req, outbound);
                queue_send(&mut state.sessions, conn_id, &msg_to_tgt, outbound);
                self.send_friend_list_for(
                    state,
                    req_conn,
                    invite.requestor_char_id,
                    false,
                    outbound,
                );
                self.send_friend_list_for(state, conn_id, char_id, false, outbound);
            }
            _ => {
                let fail_msg = encode_console_text(SYSMSG_FRIEND_ADD_FAILED, &[]);
                queue_send(&mut state.sessions, req_conn, &fail_msg, outbound);
                let af = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &af, outbound);
                queue_send(&mut state.sessions, conn_id, &fail_msg, outbound);
            }
        }
    }

    /// Handles `RequestFriendList` (`0x60`).
    pub(super) fn on_friend_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(char_id) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
        else {
            return;
        };
        self.send_friend_list_for(state, conn_id, char_id, true, outbound);
    }

    /// Handles `RequestFriendDel` (`0x61`).
    pub(super) fn on_friend_del(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        raw_name: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, self_name)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| (a.char_id, a.name.clone())))
        else {
            return;
        };
        let target_name = raw_name.trim();
        let removed = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            let target_friend = st.list_friends(char_id).ok().and_then(|rows| {
                rows.into_iter()
                    .find(|(_, fname)| fname.eq_ignore_ascii_case(target_name))
            });
            match target_friend {
                Some((fid, fname)) if st.remove_friend_pair(char_id, fid).unwrap_or(false) => {
                    Some((fid, fname))
                }
                _ => None,
            }
        };
        let Some((fid, fname)) = removed else {
            let fail = encode_action_failed();
            let msg = encode_console_text(
                SYSMSG_FRIEND_NOT_ON_LIST,
                &[ConsoleParam::Text(target_name)],
            );
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            return;
        };
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.friend_ids.remove(&fid);
        }
        let msg_self =
            encode_console_text(SYSMSG_FRIEND_REMOVED, &[ConsoleParam::Text(&fname)]);
        queue_send(&mut state.sessions, conn_id, &msg_self, outbound);
        self.send_friend_list_for(state, conn_id, char_id, false, outbound);
        if let Some(&f_conn) = state.char_to_conn.get(&fid) {
            if let Some(s) = state.sessions.get_mut(&f_conn) {
                s.friend_ids.remove(&char_id);
            }
            let msg_peer =
                encode_console_text(SYSMSG_FRIEND_DELETED, &[ConsoleParam::Text(&self_name)]);
            queue_send(&mut state.sessions, f_conn, &msg_peer, outbound);
            self.send_friend_list_for(state, f_conn, fid, false, outbound);
        }
    }

    /// Handles `L2FriendSay` (`0xcc`): delivers private friend messenger text via `FriendSay` (`0xfd`).
    pub(super) fn on_l2_friend_say(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        raw_message: &str,
        raw_target: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let now_ms = state.wall_clock.now_ms();
        let Some((char_id, self_name)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| (a.char_id, a.name.clone())))
        else {
            return;
        };
        let target_name = raw_target.trim();
        let message: String = raw_message
            .trim_matches('\0')
            .chars()
            .take(MAX_SPEAK_CHARS)
            .collect();
        if target_name.is_empty()
            || message.is_empty()
            || target_name.eq_ignore_ascii_case(&self_name)
        {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        let (allowed, sender_friends) = match state.sessions.get_mut(&conn_id) {
            Some(s) => (check_and_record_chat_flood(s, now_ms), s.friend_ids.clone()),
            None => return,
        };
        if !allowed {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        let target = state.sessions.iter().find_map(|(&cid, s)| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            actor
                .name
                .eq_ignore_ascii_case(target_name)
                .then(|| {
                    (
                        cid,
                        actor.char_id,
                        actor.name.clone(),
                        is_blocked_from(s, char_id),
                    )
                })
        });
        let Some((target_conn, target_char_id, canonical_target, blocked)) = target else {
            let err_pkt = encode_friend_say(0x91, target_name, &self_name, &message);
            queue_send(&mut state.sessions, conn_id, &err_pkt, outbound);
            return;
        };
        if !sender_friends.contains(&target_char_id) {
            let err_pkt = encode_friend_say(0x91, &canonical_target, &self_name, &message);
            queue_send(&mut state.sessions, conn_id, &err_pkt, outbound);
            return;
        }
        if blocked {
            let err_pkt = encode_friend_say(0x26c, &canonical_target, &self_name, &message);
            queue_send(&mut state.sessions, conn_id, &err_pkt, outbound);
            return;
        }
        let pkt = encode_friend_say(0, &canonical_target, &self_name, &message);
        queue_send(&mut state.sessions, target_conn, &pkt, outbound);
    }

    /// Handles `RequestBlock` (`0xa0`): block, unblock, list, all-block, all-unblock.
    pub(super) fn on_request_block(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        action: Option<BlockRequest>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, self_name)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| (a.char_id, a.name.clone())))
        else {
            return;
        };
        let Some(action) = action else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        match action {
            BlockRequest::Block { name } => {
                let target_name = name.trim();
                if target_name.is_empty() || target_name.eq_ignore_ascii_case(&self_name) {
                    let fail = encode_action_failed();
                    let msg = encode_console_text(SYSMSG_IGNORE_ADD_FAILED, &[]);
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    queue_send(&mut state.sessions, conn_id, &msg, outbound);
                    return;
                }
                let blocked = {
                    let Ok(mut st) = self.store.lock() else {
                        return;
                    };
                    let Some(target) = st.character_by_name(target_name) else {
                        drop(st);
                        let fail = encode_action_failed();
                        let msg = encode_console_text(SYSMSG_IGNORE_ADD_FAILED, &[]);
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                        queue_send(&mut state.sessions, conn_id, &msg, outbound);
                        return;
                    };
                    match st.add_block(char_id, target.id) {
                        Ok(true) => Some((target.id, target.name)),
                        _ => None,
                    }
                };
                let Some((bid, bname)) = blocked else {
                    let fail = encode_action_failed();
                    let msg = encode_console_text(SYSMSG_IGNORE_ADD_FAILED, &[]);
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    queue_send(&mut state.sessions, conn_id, &msg, outbound);
                    return;
                };
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.blocked_ids.insert(bid);
                }
                let msg = encode_console_text(SYSMSG_IGNORE_ADDED, &[ConsoleParam::Text(&bname)]);
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
            }
            BlockRequest::Unblock { name } => {
                let target_name = name.trim();
                let removed = {
                    let Ok(mut st) = self.store.lock() else {
                        return;
                    };
                    let Some(target) = st.character_by_name(target_name) else {
                        drop(st);
                        let fail = encode_action_failed();
                        let msg = encode_console_text(SYSMSG_IGNORE_DEL_FAILED, &[]);
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                        queue_send(&mut state.sessions, conn_id, &msg, outbound);
                        return;
                    };
                    match st.remove_block(char_id, target.id) {
                        Ok(true) => Some((target.id, target.name)),
                        _ => None,
                    }
                };
                let Some((bid, bname)) = removed else {
                    let fail = encode_action_failed();
                    let msg = encode_console_text(SYSMSG_IGNORE_DEL_FAILED, &[]);
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    queue_send(&mut state.sessions, conn_id, &msg, outbound);
                    return;
                };
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.blocked_ids.remove(&bid);
                }
                let msg =
                    encode_console_text(SYSMSG_IGNORE_REMOVED, &[ConsoleParam::Text(&bname)]);
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
            }
            BlockRequest::BlockList => {
                self.send_block_list_for(state, conn_id, char_id, outbound);
            }
            BlockRequest::AllBlock | BlockRequest::AllUnblock => {
                let enabled = matches!(action, BlockRequest::AllBlock);
                let ok = {
                    let Ok(mut st) = self.store.lock() else {
                        return;
                    };
                    st.set_all_block(char_id, enabled).is_ok()
                };
                if !ok {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                let (charges, weight_penalty, expertise_penalty) =
                    match state.sessions.get_mut(&conn_id) {
                        Some(s) => {
                            s.all_block = enabled;
                            (
                                s.charges.max(0),
                                s.weight_penalty,
                                i32::from(s.expertise_penalty > 0),
                            )
                        }
                        None => return,
                    };
                let msg_id = if enabled {
                    SYSMSG_MSG_REFUSAL_ON
                } else {
                    SYSMSG_MSG_REFUSAL_OFF
                };
                let msg = encode_console_text(msg_id, &[]);
                let pkt = encode_etc_status_update(
                    charges,
                    weight_penalty,
                    i32::from(enabled),
                    0,
                    expertise_penalty,
                );
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            }
        }
    }

    pub(super) fn on_action(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        target_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((
            self_char_id,
            self_level,
            prev_target,
            knows_actor,
            knows_bot,
            knows_npc,
            knows_ground,
        )) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                s.actor.as_ref().map(|a| {
                    let target_i64 = i64::from(target_id);
                    let knows_actor =
                        target_i64 == a.char_id || s.known_actors.contains(&target_i64);
                    let knows_bot = s.known_bots.contains(&target_i64);
                    let target_u32 = u32::try_from(target_id).ok();
                    let knows_npc = target_u32.is_some_and(|tid| s.known_npcs.contains(&tid));
                    let knows_ground =
                        target_u32.is_some_and(|gid| s.known_ground_items.contains(&gid));
                    (
                        a.char_id,
                        a.level,
                        s.target_id,
                        knows_actor,
                        knows_bot,
                        knows_npc,
                        knows_ground,
                    )
                })
            })
        else {
            return;
        };

        // Select.js store interaction / BasicAction gate: control-impaired and
        // fake-dead actors cannot select, interact or pick up (ActionFailed).
        let now_ms = state.wall_clock.now_ms();
        if state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| super::effects::basic_action_blocked(s, now_ms))
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        // Any Action click closes an open merchant trade window; a second click
        // on a bot merchant re-opens it through handle_bot_click.
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.active_merchant_trade = None;
        }

        if knows_ground {
            if let Ok(ground_u32) = u32::try_from(target_id) {
                self.on_pickup_request(state, conn_id, ground_u32, outbound);
                return;
            }
        }

        // Ephemeral Giran Arena duel opponent: first click selects, second attacks.
        if let Ok(target_u32) = u32::try_from(target_id) {
            if super::siege::is_castle_door_id(state, target_u32) {
                let knows_door = state
                    .sessions
                    .get(&conn_id)
                    .is_some_and(|s| s.known_doors.contains(&target_u32));
                if !knows_door {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                if prev_target != Some(target_id) {
                    if let Some(session) = state.sessions.get_mut(&conn_id) {
                        session.target_id = Some(target_id);
                    }
                    if let Some(door) = state.npc_world.siege_runtime.doors.get(&target_u32) {
                        let sel_pkt = encode_dest_selected(target_id, 0);
                        let status_pkt = build_vitals_status_update(
                            target_id,
                            door.hp as f64,
                            door.max_hp as f64,
                            0.0,
                            0.0,
                            0.0,
                            0.0,
                        );
                        queue_send(&mut state.sessions, conn_id, &sel_pkt, outbound);
                        queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
                        if let Some(psnap) = state.hot_world.get_entity(self_char_id as u32) {
                            let ts_pkt = encode_target_selected(
                                self_char_id as i32,
                                target_id,
                                f64_to_i32(f64::from(psnap.x)),
                                f64_to_i32(f64::from(psnap.y)),
                                f64_to_i32(f64::from(psnap.z)),
                            );
                            super::aoi::broadcast_to_viewers(state, conn_id, &ts_pkt, outbound);
                        }
                    }
                } else {
                    self.on_attack_request(state, conn_id, target_id, false, outbound);
                }
                return;
            }
            // Non-castle clan hall & world doors (object IDs 600_000..=799_999,
            // including Zaken Devil_006, Four Sepulchers, ToI 11F, Hot Springs agit):
            // first click selects and shows HP status; second click fails closed
            // because these doors are not siege-attackable.
            if state.npc_world.clan_hall_doors.contains_key(&target_u32) {
                let knows_ch_door = state
                    .sessions
                    .get(&conn_id)
                    .is_some_and(|s| s.known_ch_doors.contains(&target_u32));
                if !knows_ch_door {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                if prev_target != Some(target_id) {
                    if let Some(session) = state.sessions.get_mut(&conn_id) {
                        session.target_id = Some(target_id);
                    }
                    if let Some(door) = state.npc_world.clan_hall_doors.get(&target_u32) {
                        let max_hp = door.max_hp.max(0) as f64;
                        let sel_pkt = encode_dest_selected(target_id, 0);
                        let status_pkt =
                            build_vitals_status_update(target_id, max_hp, max_hp, 0.0, 0.0, 0.0, 0.0);
                        queue_send(&mut state.sessions, conn_id, &sel_pkt, outbound);
                        queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
                        if let Some(psnap) = state.hot_world.get_entity(self_char_id as u32) {
                            let ts_pkt = encode_target_selected(
                                self_char_id as i32,
                                target_id,
                                f64_to_i32(f64::from(psnap.x)),
                                f64_to_i32(f64::from(psnap.y)),
                                f64_to_i32(f64::from(psnap.z)),
                            );
                            super::aoi::broadcast_to_viewers(state, conn_id, &ts_pkt, outbound);
                        }
                    }
                } else {
                    let allowed = state
                        .npc_world
                        .clan_hall_doors
                        .get(&target_u32)
                        .is_some_and(super::clan_hall::can_actor_attack_non_castle_door);
                    if !allowed {
                        let fail = encode_action_failed();
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    }
                }
                return;
            }
            if super::arena::is_arena_opponent(state, target_u32) {
                if !super::arena::handle_opponent_click(
                    state,
                    conn_id,
                    target_u32,
                    prev_target,
                    outbound,
                ) {
                    self.on_attack_request(state, conn_id, target_id, false, outbound);
                }
                return;
            }
        }

        // Visible hot living-world bot: first click selects, second click opens
        // a merchant store or attacks (reference Select.js flow).
        if knows_bot {
            let outcome = super::bots::handle_bot_click(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                target_id,
                prev_target,
                outbound,
            );
            if outcome == super::bots::BotClick::Attack {
                self.on_attack_request(state, conn_id, target_id, false, outbound);
            }
            return;
        }

        let target_i64 = i64::from(target_id);
        if knows_npc {
            let Ok(npc_u32) = u32::try_from(target_id) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let Some((npc_level, npc_hp, npc_max_hp, npc_mp, npc_max_mp)) = state
                .npc_world
                .npcs
                .get(&npc_u32)
                .and_then(|npc| {
                    let snap = state.hot_world.get_entity(npc_u32)?;
                    Some((
                        npc.template.level,
                        f64::from(snap.hp),
                        f64::from(snap.max_hp),
                        f64::from(snap.mp),
                        f64::from(snap.max_mp),
                    ))
                })
            else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };

            let same_target = prev_target == Some(target_id);
            let click_action = l2_hot_world_core::evaluate_player_click(
                if same_target { 2 } else { 1 },
                l2_hot_world_core::PlayerClickTarget::Npc,
                same_target,
                None,
            );
            if click_action == l2_hot_world_core::PlayerClickAction::Select {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.target_id = Some(target_id);
                    session.player_approach = None;
                    session.skill_approach = None;
                }
                let lvl_diff = (i64::from(self_level) - i64::from(npc_level))
                    .clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
                let sel_pkt = encode_dest_selected(target_id, lvl_diff);
                let status_pkt = build_vitals_status_update(
                    target_id,
                    npc_hp,
                    npc_max_hp,
                    npc_mp,
                    npc_max_mp,
                    0.0,
                    0.0,
                );
                queue_send(&mut state.sessions, conn_id, &sel_pkt, outbound);
                queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
                if let Some(psnap) = state.hot_world.get_entity(self_char_id as u32) {
                    let ts_pkt = encode_target_selected(
                        self_char_id as i32,
                        target_id,
                        f64_to_i32(f64::from(psnap.x)),
                        f64_to_i32(f64::from(psnap.y)),
                        f64_to_i32(f64::from(psnap.z)),
                    );
                    super::aoi::broadcast_to_viewers(state, conn_id, &ts_pkt, outbound);
                }
            } else if state.npc_world.is_owned_summon(npc_u32, self_char_id) {
                super::summon::show_status_window(&self.world_data, state, conn_id, npc_u32, outbound);
            } else if click_action == l2_hot_world_core::PlayerClickAction::AttackRequest {
                self.on_attack_request(state, conn_id, target_id, false, outbound);
            }
            return;
        }

        let target_conn = state.char_to_conn.get(&target_i64).copied();
        let target_info = if knows_actor {
            target_conn.and_then(|tc| {
                let target_actor = state.sessions.get(&tc)?.actor.as_ref()?;
                let snap = state.hot_world.get_entity(target_i64 as u32)?;
                Some((
                    target_actor.level,
                    target_actor.karma,
                    target_actor.pvp_flag,
                    target_actor.private_store_type,
                    target_actor.clan_id,
                    f64::from(snap.hp),
                    f64::from(snap.max_hp),
                ))
            })
        } else {
            None
        };

        let Some((
            target_level,
            target_karma,
            target_pvp_flag,
            target_store_type,
            target_clan_id,
            target_hp,
            target_max_hp,
        )) = target_info
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        if prev_target == Some(target_id)
            && target_i64 != self_char_id
            && target_store_type != 0
        {
            if let Some(tc) = target_conn {
                self.on_interact_with_private_store(state, conn_id, tc, outbound);
                return;
            }
        }

        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.target_id = Some(target_id);
        }

        let lvl_diff = (i64::from(self_level) - i64::from(target_level))
            .clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
        let sel_pkt = encode_dest_selected(target_id, lvl_diff);
        let status_pkt = encode_status_update(target_id, &[9, 10], &[target_hp, target_max_hp]);

        queue_send(&mut state.sessions, conn_id, &sel_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
        if let Some(psnap) = state.hot_world.get_entity(self_char_id as u32) {
            let ts_pkt = encode_target_selected(
                self_char_id as i32,
                target_id,
                f64_to_i32(f64::from(psnap.x)),
                f64_to_i32(f64::from(psnap.y)),
                f64_to_i32(f64::from(psnap.z)),
            );
            super::aoi::broadcast_to_viewers(state, conn_id, &ts_pkt, outbound);
        }
        if target_i64 != self_char_id {
            let base_relation = if target_clan_id != 0 {
                let Ok(store) = self.store.lock() else {
                    return;
                };
                store
                    .clan_by_id(target_clan_id)
                    .map(|clan| {
                        super::clan::relation_mask_for_target(
                            target_clan_id,
                            target_i64,
                            clan.leader_id,
                        )
                    })
                    .unwrap_or(0)
            } else {
                0
            };
            let (self_clan_id, self_x, self_y, self_z, target_x, target_y, target_z) = {
                let Some(actor) = state
                    .sessions
                    .get(&conn_id)
                    .and_then(|s| s.actor.as_ref())
                else {
                    return;
                };
                let Some(psnap) = state.hot_world.get_entity(actor.char_id as u32) else {
                    return;
                };
                let Some(tsnap) = state.hot_world.get_entity(target_i64 as u32) else {
                    return;
                };
                (
                    actor.clan_id,
                    f64::from(psnap.x),
                    f64::from(psnap.y),
                    f64::from(psnap.z),
                    f64::from(tsnap.x),
                    f64::from(tsnap.y),
                    f64::from(tsnap.z),
                )
            };
            // C4 RelationChanged is viewer-dependent: add active-siege
            // participant/attacker/ally/enemy bits and the siege-enemy
            // auto-attackable flag (JS Siege/Runtime.relation).
            let (war_bits, war_attackable) =
                super::clan::clan_war_relation_for_viewer(state, self_clan_id, target_clan_id);
            let relation = base_relation
                | super::siege::relation_bits(
                    state,
                    target_clan_id,
                    target_x,
                    target_y,
                    target_z,
                    Some((self_clan_id, self_x, self_y, self_z)),
                )
                | war_bits;
            let siege_enemy = super::siege::siege_enemies(
                state,
                target_clan_id,
                target_x,
                target_y,
                target_z,
                self_clan_id,
                self_x,
                self_y,
                self_z,
            );
            let auto_attackable =
                i32::from(target_karma > 0 || target_pvp_flag > 0 || siege_enemy || war_attackable);
            let rel_pkt = encode_relation_changed(
                target_id,
                relation,
                auto_attackable,
                target_karma,
                target_pvp_flag,
            );
            queue_send(&mut state.sessions, conn_id, &rel_pkt, outbound);
        }
    }

    pub(super) fn on_dest_cancel(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(char_id) = state
            .sessions
            .get_mut(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                s.target_id = None;
                s.actor.as_ref().map(|a| a.char_id)
            })
        else {
            return;
        };

        let (x, y, z) = state
            .hot_world
            .get_entity(char_id as u32)
            .map(|snap| {
                (
                    f64_to_i32(f64::from(snap.x)),
                    f64_to_i32(f64::from(snap.y)),
                    f64_to_i32(f64::from(snap.z)),
                )
            })
            .unwrap_or((0, 0, 0));

        let pkt = encode_dest_deselected(char_id as i32, x, y, z);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    pub(super) fn on_items_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(char_id) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
        else {
            return;
        };

        let Some(items) = state.sim.inventory_reader.as_ref()
            .and_then(|reader| reader.load_items(char_id).ok())
            .or_else(|| self.store.lock().ok()?.load_items(char_id).ok())
        else {
            return;
        };
        let pkt = build_items_list_sorted_packet(true, &items);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    pub(super) fn on_restart_point(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        location: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, clan_id, karma, head)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                s.actor
                    .as_ref()
                    .map(|a| (a.char_id, a.clan_id, a.karma, a.head))
            })
        else {
            return;
        };

        let entity_id = char_id as u32;
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            return;
        };
        if (snap.flags & FLAG_ALIVE) != 0 {
            return;
        }

        // Delegate siege restart eligibility to l2_siege_core::rules::select_siege_restart_destination
        // and location availability to l2_world_data::restart.
        let (can_restart_castle, active_siege, castle_id_opt) = super::siege::can_restart_at_castle(
            state,
            clan_id,
            f64::from(snap.x),
            f64::from(snap.y),
            f64::from(snap.z),
        );
        let clan_hall_coords = if clan_id > 0 {
            self.store
                .lock()
                .ok()
                .and_then(|st| super::clan_hall::clan_hall_restart_coords(&self.world_data, &st, clan_id))
        } else {
            None
        };
        let hq_coords = super::siege::can_restart_at_hq(
            state,
            clan_id,
            f64::from(snap.x),
            f64::from(snap.y),
            f64::from(snap.z),
        );
        let has_clan_hall = clan_hall_coords.is_some();
        let arena_death = super::arena::is_arena_death(state, entity_id);
        let duel_active = super::arena::is_duel_active_for_player(state, entity_id)
            || super::olympiad::is_in_active_olympiad_match(state, i64::from(entity_id))
            || super::olympiad::is_spectating(state, i64::from(entity_id));
        let restart_decision = l2_world_data::restart::resolve_restart_location(
            location,
            active_siege,
            has_clan_hall,
            can_restart_castle,
            hq_coords.is_some(),
            arena_death,
            duel_active,
            false,
        );
        if !restart_decision.accepted {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let (dest_x, dest_y, dest_z) = if restart_decision.release_arena {
            super::arena::release_on_restart(state, entity_id, outbound);
            l2_world_data::restart::GIRAN_ARENA_RESTART
        } else if location == 1 {
            if let Some(coords) = clan_hall_coords {
                coords
            } else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
        } else if location == 2 {
            if let Some((loc_x, loc_y, loc_z)) =
                castle_id_opt.and_then(super::siege::castle_defender_restart_coords)
            {
                (loc_x, loc_y, loc_z)
            } else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
        } else if location == 3 {
            if let Some(coords) = hq_coords {
                coords
            } else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
        } else {
            // `TownRespawn.restartCoords(actor)` (`RestartPoint` location 0): a
            // positive-karma character restarts at its region group's C4 chaotic PK
            // point (one RNG draw only when that group has a chaotic table);
            // otherwise the regional town gatekeeper (dungeon override, respawn-zone
            // polygon, region-cell group, nearest-town fallback, Floran -> Dion,
            // gatekeeper offset (50, 0)). The old class starter spawn is no longer a
            // town restart destination. The hot snapshot stores f32 positions and is
            // rounded (`restart_lookup_coord`, half away from zero) before the map
            // cell lookup; JS actor positions are integer movement positions, so a
            // fractional snapshot within 0.5 of a cell boundary can round into the
            // adjacent cell (documented caveat, unit-tested in l2-world-data).
            let death_x = l2_world_data::restart::restart_lookup_coord(f64::from(snap.x));
            let death_y = l2_world_data::restart::restart_lookup_coord(f64::from(snap.y));
            let death_z = l2_world_data::restart::restart_lookup_coord(f64::from(snap.z));
            let rng_roll = if l2_world_data::restart::restart_needs_roll(
                death_x,
                death_y,
                Some(death_z),
                karma,
            ) {
                state.npc_world.rng.next_f64()
            } else {
                0.0
            };
            let destination = l2_world_data::restart::restart_coords(
                death_x,
                death_y,
                Some(death_z),
                karma,
                rng_roll,
            );
            (destination.loc_x, destination.loc_y, destination.loc_z)
        };

        // Non-resurrection restart scopes EXP restoration strictly by destination:
        // `To Clan Hall` (`location == 1`) applies only `chExpRestorePct`;
        // `To Castle` (`location == 2`) applies only `castleExpRestorePct` (never
        // stacking with Clan Hall EXP_RESTORE or Resurrection). `To Village`
        // (`location == 0`), `To Siege HQ` (`location == 3`), fixed restart, and
        // arena releases restore 0%. Run restoration only after destination
        // validation, without sending a premature hp=0 UserInfo at death coordinates.
        let effective_exp_restore_pct = if !restart_decision.release_arena {
            let now_sec = state.epoch_now_ms() / 1000;
            match self.store.lock() {
                Ok(st) => match location {
                    1 if clan_id > 0 => {
                        super::clan_hall::clan_hall_exp_restore_pct(&st, clan_id, now_sec)
                    }
                    2 => st
                        .fetch_character_death_experience(char_id)
                        .ok()
                        .flatten()
                        .filter(|row| row.pending_restoration)
                        .and_then(|row| {
                            serde_json::from_str::<serde_json::Value>(&row.death_context)
                                .ok()
                                .and_then(|v| {
                                    v.get("castleExpRestorePct")
                                        .and_then(serde_json::Value::as_i64)
                                })
                        })
                        .unwrap_or(0)
                        .clamp(0, 100),
                    _ => 0,
                },
                Err(_) => {
                    eprintln!(
                        "l2-server: store lock poisoned while resolving restart EXP restore for char {char_id}"
                    );
                    0
                }
            }
        } else {
            0
        };
        let restored_exp_outcome = if effective_exp_restore_pct > 0 {
            let resolved_at = state.epoch_now_ms();
            let max_level = state.sim.config.effective_max_level().max(1);
            match self.store.lock() {
                Ok(mut st) => st
                    .restore_character_death_experience(
                        char_id,
                        effective_exp_restore_pct as f64,
                        resolved_at,
                        max_level,
                    )
                    .ok()
                    .flatten(),
                Err(_) => {
                    eprintln!(
                        "l2-server: store lock poisoned while applying restart EXP restore for char {char_id}"
                    );
                    None
                }
            }
        } else {
            super::death::clear_pending_restoration_on_restart(
                &self.store,
                state,
                char_id,
                restart_decision.reason.unwrap_or("restart_to_town"),
            );
            None
        };

        let _ = state
            .hot_world
            .set_position(entity_id, dest_x as f32, dest_y as f32, dest_z as f32);
        state
            .aoi_grid
            .upsert(entity_id, f64::from(dest_x), f64::from(dest_y));

        // If CH or castle EXP recovery restored EXP/level, recompute max vitals and regen
        // rates from the updated character record so hot_world, SQLite, and the
        // single post-revive UserInfo never overwrite them with stale pre-restore caps.
        let now_ms = state.wall_clock.now_ms();
        let (snap_hp_r, snap_mp_r, snap_cp_r) = state
            .hot_world
            .get_regen(entity_id)
            .unwrap_or((0.0, 0.0, 0.0));
        let (eff_max_hp, eff_max_mp, eff_max_cp, eff_mp, eff_cp, base_hp_r, base_mp_r, base_cp_r) =
            if restored_exp_outcome.is_some() {
                if let Some(mut ch) = super::progression::load_actor_record_for_refresh(
                    &self.store,
                    state,
                    conn_id,
                    char_id,
                ) {
                    ch.loc_x = dest_x;
                    ch.loc_y = dest_y;
                    ch.loc_z = dest_z;
                    ch.head = head;
                    if let Some((_, view, new_max_hp, new_max_mp, new_max_cp)) =
                        super::progression::build_actor_user_info_with_effects(
                            state,
                            conn_id,
                            &self.world_data,
                            &ch,
                            now_ms,
                        )
                    {
                        let mx_hp = new_max_hp as f32;
                        let mx_mp = new_max_mp as f32;
                        let mx_cp = new_max_cp as f32;
                        (
                            mx_hp,
                            mx_mp,
                            mx_cp,
                            snap.mp.min(mx_mp),
                            snap.cp.min(mx_cp),
                            view.hp_regen_per_s,
                            view.mp_regen_per_s,
                            view.cp_regen_per_s,
                        )
                    } else {
                        (
                            snap.max_hp,
                            snap.max_mp,
                            snap.max_cp,
                            snap.mp,
                            snap.cp,
                            f64::from(snap_hp_r),
                            f64::from(snap_mp_r),
                            f64::from(snap_cp_r),
                        )
                    }
                } else {
                    (
                        snap.max_hp,
                        snap.max_mp,
                        snap.max_cp,
                        snap.mp,
                        snap.cp,
                        f64::from(snap_hp_r),
                        f64::from(snap_mp_r),
                        f64::from(snap_cp_r),
                    )
                }
            } else {
                let (hp_r, mp_r, cp_r) = state
                    .sessions
                    .get(&conn_id)
                    .and_then(|s| s.actor.as_ref())
                    .map(|a| (a.hp_regen_per_s, a.mp_regen_per_s, a.cp_regen_per_s))
                    .unwrap_or((
                        f64::from(snap_hp_r),
                        f64::from(snap_mp_r),
                        f64::from(snap_cp_r),
                    ));
                (snap.max_hp, snap.max_mp, snap.max_cp, snap.mp, snap.cp, hp_r, mp_r, cp_r)
            };

        // Runtime reuses the stacked M2-3 resurrection helper; the D4 pure helper
        // l2_world_data::restart::respawn_hp is oracle-tested for parity.
        let respawn_hp =
            l2_cold_world_core::resurrect::respawn_hp(f64::from(eff_max_hp)) as f32;

        let _ = state
            .hot_world
            .set_flags(entity_id, (snap.flags | FLAG_ALIVE) & !FLAG_COMBAT);
        let _ = state.hot_world.set_vitals(
            entity_id,
            respawn_hp,
            eff_max_hp,
            eff_mp,
            eff_max_mp,
            eff_cp,
            eff_max_cp,
        );
        super::clan_hall::sync_actor_clan_hall_regen_from_cache(
            state,
            char_id,
            clan_id,
            base_hp_r,
            base_mp_r,
            base_cp_r,
        );

        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.target_id = None;
            session.player_approach = None;
            session.skill_approach = None;
            session.pickup_approach = None;
            session.pending_resurrect = None;
            session.combat.reset();
            // `falling_until_ms` is deliberately not reset here: JS
            // `actor.fallingUntil` survives RestartPoint/Revive/TeleportTo and
            // the fall runtime is wired only after the hot-geodata decision.
        }

        if let Ok(mut st) = self.store.lock() {
            let _ = st.record_location(
                char_id,
                dest_x,
                dest_y,
                dest_z,
                head,
                false,
            );
            let _ = st.record_vitals(
                char_id,
                f64::from(respawn_hp),
                f64::from(eff_max_hp),
                f64::from(eff_mp),
                f64::from(eff_max_mp),
                f64::from(eff_cp),
                true,
            );
        }
        state.last_committed_pos.insert(
            char_id,
            (dest_x, dest_y, dest_z),
        );

        let status_pkt = build_vitals_status_update(
            char_id as i32,
            f64::from(respawn_hp),
            f64::from(eff_max_hp),
            f64::from(eff_mp),
            f64::from(eff_max_mp),
            f64::from(eff_cp),
            f64::from(eff_max_cp),
        );
        queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
        let _ = super::items::refresh_player_conditional_stats_after_hp_change_with_emit(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            super::items::HpRefreshChange {
                old_hp: f64::from(snap.hp),
                new_hp: f64::from(respawn_hp),
                send_status_update: false,
            },
            false,
            outbound,
        );

        let revive_pkt = encode_revive(char_id as i32);
        broadcast_to_player_and_viewers(state, conn_id, &revive_pkt, outbound);
        // JS `Revive` with delay 0 sends `SocialAction 9` (stand-up) immediately
        // after `Revive`; `RestartPoint` then sends UserInfo and TeleportTo.
        let social_pkt = encode_social_action(
            char_id as i32,
            l2_world_data::restart::REVIVE_SOCIAL_ACTION_ID,
        );
        broadcast_to_player_and_viewers(state, conn_id, &social_pkt, outbound);

        // Recompute the post-restart actor view and hot-world regen immediately,
        // but defer emitting `UserInfo` (0x04), bots, AOI, water, and zone sync
        // until the client acknowledges `TeleportToLocation` (0x28) with `Appearing` (0x30).
        if let Some(mut ch) =
            super::progression::load_actor_record_for_refresh(&self.store, state, conn_id, char_id)
        {
            ch.hp = f64::from(respawn_hp);
            ch.max_hp = f64::from(eff_max_hp);
            ch.mp = f64::from(eff_mp);
            ch.max_mp = f64::from(eff_max_mp);
            ch.cp = f64::from(eff_cp);
            ch.max_cp = f64::from(eff_max_cp);
            ch.loc_x = dest_x;
            ch.loc_y = dest_y;
            ch.loc_z = dest_z;
            ch.head = head;
            if let Some((_user_info_pkt, view, _, _, _)) =
                super::progression::build_actor_user_info_with_effects(
                    state,
                    conn_id,
                    &self.world_data,
                    &ch,
                    now_ms,
                )
            {
                let (ch_hp_regen, ch_mp_regen) = super::clan_hall::scaled_regen_with_clan_hall(
                    &self.world_data,
                    &self.store,
                    state,
                    char_id,
                    view.clan_id,
                    view.hp_regen_per_s,
                    view.mp_regen_per_s,
                );
                super::effects::set_player_regen_gated_at(
                    state,
                    entity_id,
                    now_ms,
                    ch_hp_regen,
                    ch_mp_regen,
                    view.cp_regen_per_s,
                );
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.actor = Some(view);
                }
            }
        }

        super::teleport::begin_outbound_teleport(
            state,
            conn_id,
            char_id,
            dest_x,
            dest_y,
            dest_z,
            head,
            false,
            outbound,
        );
    }

    fn is_in_active_no_restart(&self, state: &WorldState, conn_id: u64) -> bool {
        let Some(entity_id) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
        else {
            return false;
        };
        let Ok(eid) = u32::try_from(entity_id) else {
            return false;
        };
        state.hot_world.get_entity(eid).is_some_and(|snap| {
            self.world_data
                .special_zones
                .active_no_restart_at(f64::from(snap.x), f64::from(snap.y), f64::from(snap.z))
                .is_some()
        })
    }

    pub(super) fn on_restart(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let username = match state.sessions.get(&conn_id) {
            Some(s) if s.phase == ConnPhase::InWorld => match s.username.clone() {
                Some(u) => u,
                None => return,
            },
            _ => return,
        };
        if self.is_in_active_no_restart(state, conn_id) {
            let deny_pkt = l2_c4_protocol::game_responses::encode_restart_denied();
            queue_send(&mut state.sessions, conn_id, &deny_pkt, outbound);
            return;
        }

        despawn_session_actor(state, &self.store, conn_id, outbound);
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.selected_char_id = None;
            session.target_id = None;
            session.teleport_pending_until_ms = 0;
            session.phase = ConnPhase::Lobby;
        }

        let restart_pkt = encode_restart();
        queue_send(&mut state.sessions, conn_id, &restart_pkt, outbound);

        let select_pkt = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            build_char_select_packet(&username, &st)
        };
        queue_send(&mut state.sessions, conn_id, &select_pkt, outbound);
    }

    pub(super) fn on_logout(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !state.sessions.contains_key(&conn_id) {
            return;
        }
        if self.is_in_active_no_restart(state, conn_id) {
            let deny_pkt = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &deny_pkt, outbound);
            return;
        }
        despawn_session_actor(state, &self.store, conn_id, outbound);
        let pkt = encode_logout_success();
        queue_end(&mut state.sessions, conn_id, Some(&pkt), outbound);
        state.sessions.remove(&conn_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_server::party::CHAT_COMMAND_CHANNEL;

    fn insert_player(
        state: &mut WorldState,
        world_data: &LoadedWorldData,
        conn_id: u64,
        char_id: i64,
        name: &str,
        clan_id: i64,
        ally_id: i64,
    ) {
        let ch = CharacterRecord {
            id: char_id,
            username: format!("headless_{char_id}"),
            name: name.to_string(),
            title: String::new(),
            class_id: 0,
            race: 0,
            sex: 0,
            face: 0,
            hair: 0,
            hair_color: 0,
            level: 40,
            exp: 0,
            sp: 0,
            hp: 500.0,
            max_hp: 500.0,
            mp: 200.0,
            max_mp: 200.0,
            cp: 100.0,
            max_cp: 100.0,
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            head: 0,
            pvp: 0,
            pk: 0,
            karma: 0,
            eval_score: 0,
            rec_remain: 0,
            clan_id,
            clan_privileges: 0,
            clan_crest_id: 0,
            clan_large_crest_id: 0,
            clan_ally_id: ally_id,
            clan_ally_crest_id: 0,
            clan_leader_id: 0,
            clan_join_expiry_time: 0,
            clan_create_expiry_time: 0,
            items: Vec::new(),
            passive_skills: Vec::new(),
        };
        let (_, view) = build_user_info_and_view_with_stats(&ch, world_data, 0, true);
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(view);
        state.sessions.insert(conn_id, session);
        state.char_to_conn.insert(char_id, conn_id);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: char_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 500.0,
            max_hp: 500.0,
            mp: 200.0,
            max_mp: 200.0,
            cp: 100.0,
            max_cp: 100.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
    }

    fn opcodes_for(out: &[OutboundCmd], conn_id: u64) -> Vec<u8> {
        out.iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(cid, framed) if *cid == conn_id && framed.len() >= 3 => {
                    Some(framed[2])
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn ally_hero_command_channel_and_flood_guard_route_cleanly() {
        let (_dir, runtime) = super::super::clan::tests::setup_clan_runtime("d9_chat");
        let mut state = runtime.state.lock().unwrap();
        insert_player(&mut state, &runtime.world_data, 1, 101, "HeroAlpha", 10, 50);
        insert_player(&mut state, &runtime.world_data, 2, 102, "AllyBeta", 11, 50);
        insert_player(&mut state, &runtime.world_data, 3, 103, "OtherGamma", 12, 99);
        insert_player(&mut state, &runtime.world_data, 4, 104, "NoAllyDelta", 0, 0);
        insert_player(&mut state, &runtime.world_data, 5, 105, "MateOne", 10, 50);
        insert_player(&mut state, &runtime.world_data, 6, 106, "MateTwo", 11, 50);

        // Ally (9): only same ally_id (1, 2, 5, 6) receives it; ally_id==0 gets ActionFailed (0x25).
        let mut out = Vec::new();
        runtime.on_speak(&mut state, 1, CHAT_ALLY, "ally msg".to_string(), None, &mut out);
        assert_eq!(opcodes_for(&out, 1), vec![0x4a]);
        assert_eq!(opcodes_for(&out, 2), vec![0x4a]);
        assert!(opcodes_for(&out, 3).is_empty());
        assert!(opcodes_for(&out, 4).is_empty());
        out.clear();
        runtime.on_speak(&mut state, 4, CHAT_ALLY, "no ally".to_string(), None, &mut out);
        assert_eq!(opcodes_for(&out, 4), vec![0x25]);

        // Hero Voice (17): non-hero rejected; active hero broadcasts globally with 10s cooldown.
        out.clear();
        runtime.on_speak(&mut state, 2, CHAT_HERO_VOICE, "fake hero".to_string(), None, &mut out);
        assert_eq!(opcodes_for(&out, 2), vec![0x25]);
        assert!(opcodes_for(&out, 1).is_empty());

        state.sim.olympiad.active_heroes.insert(101);
        out.clear();
        runtime.on_speak(&mut state, 1, CHAT_HERO_VOICE, "hero shout".to_string(), None, &mut out);
        for cid in [1, 2, 3, 4] {
            assert_eq!(opcodes_for(&out, cid), vec![0x4a]);
        }
        out.clear();
        runtime.on_speak(&mut state, 1, CHAT_HERO_VOICE, "hero spam".to_string(), None, &mut out);
        assert_eq!(opcodes_for(&out, 1), vec![0x25]);

        // Command Channel (15): two real parties joined into one CC receive it; outsider does not.
        out.clear();
        runtime.on_ask_for_team_up(&mut state, 1, "MateOne", 0, &mut out);
        runtime.on_answer_for_team_up(&mut state, 5, 1, &mut out);
        runtime.on_ask_for_team_up(&mut state, 2, "MateTwo", 0, &mut out);
        runtime.on_answer_for_team_up(&mut state, 6, 1, &mut out);
        state.sim.parties.create_command_channel(101, true, 5).unwrap();
        state.sim.parties.add_party_to_command_channel(101, 102).unwrap();
        out.clear();
        runtime.on_speak(
            &mut state,
            1,
            CHAT_COMMAND_CHANNEL,
            "cc move".to_string(),
            None,
            &mut out,
        );
        assert_eq!(opcodes_for(&out, 1), vec![0x4a]);
        assert_eq!(opcodes_for(&out, 2), vec![0x4a]);
        assert_eq!(opcodes_for(&out, 5), vec![0x4a]);
        assert_eq!(opcodes_for(&out, 6), vec![0x4a]);
        assert!(opcodes_for(&out, 3).is_empty());

        // Flood guard: 6 rapid messages allowed, 7th rejected with ActionFailed (0x25).
        if let Some(s) = state.sessions.get_mut(&3) {
            s.recent_chat_ms.clear();
        }
        for i in 0..CHAT_FLOOD_MAX_MSGS {
            out.clear();
            runtime.on_speak(&mut state, 3, CHAT_ALL, format!("ok {i}"), None, &mut out);
            assert_eq!(opcodes_for(&out, 3), vec![0x4a], "msg {i} should pass");
        }
        out.clear();
        runtime.on_speak(&mut state, 3, CHAT_ALL, "burst".to_string(), None, &mut out);
        assert_eq!(opcodes_for(&out, 3), vec![0x25], "burst msg should fail");

        // Block list & all_block filter non-self recipients on public chat (All/Shout/Trade/Hero)
        // while keeping the speaker's own echo.
        if let Some(s) = state.sessions.get_mut(&1) {
            s.known_actors.insert(102);
            s.known_actors.insert(103);
            s.recent_chat_ms.clear();
            s.hero_voice_next_ms = 0;
        }
        if let Some(s) = state.sessions.get_mut(&2) {
            s.blocked_ids.insert(101);
        }
        if let Some(s) = state.sessions.get_mut(&3) {
            s.all_block = true;
        }
        for kind in [CHAT_ALL, CHAT_SHOUT, CHAT_TRADE, CHAT_HERO_VOICE] {
            if let Some(s) = state.sessions.get_mut(&1) {
                s.hero_voice_next_ms = 0;
            }
            out.clear();
            runtime.on_speak(&mut state, 1, kind, format!("pub {kind}"), None, &mut out);
            assert_eq!(opcodes_for(&out, 1), vec![0x4a], "speaker sees own kind {kind}");
            assert!(opcodes_for(&out, 2).is_empty(), "individual block must suppress kind {kind}");
            assert!(opcodes_for(&out, 3).is_empty(), "all_block must suppress kind {kind}");
            if kind != CHAT_ALL {
                assert_eq!(opcodes_for(&out, 4), vec![0x4a], "unblocked recipient sees kind {kind}");
            }
        }
    }

    #[test]
    fn active_no_restart_blocks_restart_and_logout_with_controls() {
        use l2_world_data::zones::{NoRestartZoneDef, PolygonZone, ZonePoint};

        let sq = |min_x, max_x, min_y, max_y| {
            vec![
                ZonePoint { x: min_x, y: min_y },
                ZonePoint { x: max_x, y: min_y },
                ZonePoint { x: max_x, y: max_y },
                ZonePoint { x: min_x, y: max_y },
            ]
        };
        let (_dir, mut runtime) = super::super::clan::tests::setup_clan_runtime("no_restart");
        let mut wd = LoadedWorldData::minimal_builtin();
        wd.special_zones.no_restart = vec![
            NoRestartZoneDef {
                id: 1,
                name: "active_rift".to_string(),
                shape: PolygonZone::new(-100, 100, sq(0, 100, 0, 100)),
                restart_time_sec: 0,
                restart_allowed_time_sec: 0,
                default_enabled: true,
            },
            NoRestartZoneDef {
                id: 2,
                name: "disabled_lair".to_string(),
                shape: PolygonZone::new(-100, 100, sq(200, 300, 0, 100)),
                restart_time_sec: 1800,
                restart_allowed_time_sec: 1800,
                default_enabled: false,
            },
        ];
        runtime.world_data = Arc::new(wd);
        let mut state = runtime.state.lock().unwrap();
        insert_player(&mut state, &runtime.world_data, 1, 201, "RiftPlayer", 0, 0);
        insert_player(&mut state, &runtime.world_data, 2, 202, "LairPlayer", 0, 0);
        insert_player(&mut state, &runtime.world_data, 3, 203, "FieldPlayer", 0, 0);
        for (conn_id, cid) in [(1u64, 201), (2, 202), (3, 203)] {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.username = Some(format!("headless_{cid}"));
            }
        }
        let _ = state.hot_world.set_position(201, 50.0, 50.0, 0.0);
        let _ = state.hot_world.set_position(202, 250.0, 50.0, 0.0);
        let _ = state.hot_world.set_position(203, 500.0, 50.0, 0.0);
        let mut out = Vec::new();

        // Active no_restart: both on_restart (0x5f ok=0) and on_logout (0x25) denied, stays InWorld.
        runtime.on_restart(&mut state, 1, &mut out);
        let restart_pkt = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(1, packet) => Some(packet.as_slice()),
                _ => None,
            })
            .expect("restart deny packet");
        assert_eq!(&restart_pkt[2..7], &[0x5f, 0, 0, 0, 0]);
        assert_eq!(state.sessions[&1].phase, ConnPhase::InWorld);

        out.clear();
        runtime.on_logout(&mut state, 1, &mut out);
        assert_eq!(opcodes_for(&out, 1), vec![0x25]);
        assert_eq!(state.sessions[&1].phase, ConnPhase::InWorld);

        // Disabled boss lair: both restart (0x5f ok=1 -> Lobby) and logout (0x7e -> removed) allowed.
        out.clear();
        runtime.on_restart(&mut state, 2, &mut out);
        let lair_pkt = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(2, packet) => Some(packet.as_slice()),
                _ => None,
            })
            .expect("lair restart packet");
        assert_eq!(&lair_pkt[2..7], &[0x5f, 1, 0, 0, 0]);
        assert_eq!(state.sessions[&2].phase, ConnPhase::Lobby);
        out.clear();
        runtime.on_logout(&mut state, 2, &mut out);
        assert!(!state.sessions.contains_key(&2));

        // Outside all no_restart zones: restart and logout succeed.
        out.clear();
        runtime.on_restart(&mut state, 3, &mut out);
        let field_pkt = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(3, packet) => Some(packet.as_slice()),
                _ => None,
            })
            .expect("field restart packet");
        assert_eq!(&field_pkt[2..7], &[0x5f, 1, 0, 0, 0]);
        assert_eq!(state.sessions[&3].phase, ConnPhase::Lobby);
        out.clear();
        runtime.on_logout(&mut state, 3, &mut out);
        assert!(!state.sessions.contains_key(&3));
    }

    #[test]
    fn l2_friend_say_delivers_offline_and_block_codes() {
        let (_dir, runtime) = super::super::clan::tests::setup_clan_runtime("friend_say");
        let mut state = runtime.state.lock().unwrap();
        insert_player(&mut state, &runtime.world_data, 1, 301, "Alice", 0, 0);
        insert_player(&mut state, &runtime.world_data, 2, 302, "Bob", 0, 0);

        let fd_packets = |cmds: &[OutboundCmd], cid: u64| -> Vec<(i32, String, String, String)> {
            cmds.iter()
                .filter_map(|c| match c {
                    OutboundCmd::Send(id, f) if *id == cid => {
                        let body = l2_c4_protocol::unframe_body(f).ok()?;
                        if body.first() != Some(&0xfd) {
                            return None;
                        }
                        let mut r = l2_c4_protocol::PacketReader::new(body);
                        Some((
                            r.read_d().unwrap(),
                            r.read_s().unwrap(),
                            r.read_s().unwrap(),
                            r.read_s().unwrap(),
                        ))
                    }
                    _ => None,
                })
                .collect()
        };

        // Non-friend stranger cannot receive FriendSay (0xfd): returns code=0x91 to sender.
        let mut out = Vec::new();
        runtime.on_l2_friend_say(&mut state, 1, "stranger", "bob", &mut out);
        assert!(fd_packets(&out, 2).is_empty());
        assert_eq!(
            fd_packets(&out, 1),
            vec![(0x91, "Bob".into(), "Alice".into(), "stranger".into())]
        );

        // Positive control: once friends, delivers code=0 (and caps at MAX_SPEAK_CHARS).
        state.sessions.get_mut(&1).unwrap().friend_ids.insert(302);
        state.sessions.get_mut(&2).unwrap().friend_ids.insert(301);
        out.clear();
        let long_msg = "a".repeat(MAX_SPEAK_CHARS + 40);
        runtime.on_l2_friend_say(&mut state, 1, &long_msg, "bob", &mut out);
        assert_eq!(
            fd_packets(&out, 2),
            vec![(0, "Bob".into(), "Alice".into(), "a".repeat(MAX_SPEAK_CHARS))]
        );

        // Offline target: returns code=0x91 to sender.
        out.clear();
        runtime.on_l2_friend_say(&mut state, 1, "hi", "Ghost", &mut out);
        assert_eq!(
            fd_packets(&out, 1),
            vec![(0x91, "Ghost".into(), "Alice".into(), "hi".into())]
        );

        // Blocked sender: returns code=0x26c to sender, nothing to target.
        state.sessions.get_mut(&2).unwrap().blocked_ids.insert(301);
        out.clear();
        runtime.on_l2_friend_say(&mut state, 1, "ping", "Bob", &mut out);
        assert!(fd_packets(&out, 2).is_empty());
        assert_eq!(
            fd_packets(&out, 1),
            vec![(0x26c, "Bob".into(), "Alice".into(), "ping".into())]
        );

        // Self-say / empty message rejected with ActionFailed (0x25).
        out.clear();
        runtime.on_l2_friend_say(&mut state, 1, "self", "Alice", &mut out);
        assert_eq!(opcodes_for(&out, 1), vec![0x25]);
    }

    #[test]
    fn on_action_selects_known_ch_and_world_door_without_attacking() {
        let (_dir, runtime) = super::super::clan::tests::setup_clan_runtime("ch_door_action");
        let mut state = runtime.state.lock().unwrap();
        insert_player(&mut state, &runtime.world_data, 1, 401, "DoorWatcher", 0, 0);
        let door_oid = 700_006u32;
        state.npc_world.clan_hall_doors.insert(
            door_oid,
            super::super::clan_hall::ClanHallDoorState {
                object_id: door_oid,
                door_id: super::super::clan_hall::ZAKEN_DOOR_ID,
                hall_id: None,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                max_hp: 150_000,
                open: false,
            },
        );

        // Negative: unknown door fails closed with ActionFailed (0x25) and leaves target unset.
        let mut out = Vec::new();
        runtime.on_action(&mut state, 1, door_oid as i32, &mut out);
        assert_eq!(opcodes_for(&out, 1), vec![0x25]);
        assert_eq!(state.sessions[&1].target_id, None);

        // Positive: first click on known world door selects it and sends MyTargetSelected (0xa6) + StatusUpdate (0x0e).
        state.sessions.get_mut(&1).unwrap().known_ch_doors.insert(door_oid);
        out.clear();
        runtime.on_action(&mut state, 1, door_oid as i32, &mut out);
        assert_eq!(opcodes_for(&out, 1), vec![0xa6, 0x0e]);
        assert_eq!(state.sessions[&1].target_id, Some(door_oid as i32));

        // Second click fails closed with ActionFailed (0x25) rather than attacking a non-siege door.
        out.clear();
        runtime.on_action(&mut state, 1, door_oid as i32, &mut out);
        assert_eq!(opcodes_for(&out, 1), vec![0x25]);

        // Verify protected ToI 11F, Hot Springs agit, and contestable CH doors also fail closed on attack.
        for (idx, (did, hall_id, max_hp)) in [
            (23_180_005u32, None, 150_000i64),
            (23_180_006, None, 150_000),
            (24_140_003, None, 126_600),
            (24_140_004, None, 126_600),
            (21_210_001, Some(21), 126_600),
        ]
        .into_iter()
        .enumerate()
        {
            let oid = 700_100 + idx as u32;
            state.npc_world.clan_hall_doors.insert(
                oid,
                super::super::clan_hall::ClanHallDoorState {
                    object_id: oid,
                    door_id: did,
                    hall_id,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    max_hp,
                    open: false,
                },
            );
            state.sessions.get_mut(&1).unwrap().known_ch_doors.insert(oid);
            out.clear();
            runtime.on_action(&mut state, 1, oid as i32, &mut out);
            assert_eq!(opcodes_for(&out, 1), vec![0xa6, 0x0e], "door {did} first click selects");
            out.clear();
            runtime.on_action(&mut state, 1, oid as i32, &mut out);
            assert_eq!(opcodes_for(&out, 1), vec![0x25], "door {did} second click denied");
        }
    }

    #[test]
    fn restart_exp_restore_scopes_castle_and_ch_by_location_without_stacking() {
        use l2_siege_core::rules::CASTLE_FUNC_EXP_RESTORE;
        let (_dir, runtime) = super::super::clan::tests::setup_clan_runtime("exp_restore_max");
        let mut state = runtime.state.lock().unwrap();
        state.sim.epoch_origin_ms = 1_700_000_000_000;
        state.sim.manual_now_ms = Some(1_000);
        let epoch_ms = state.epoch_now_ms();
        let epoch_sec = epoch_ms / 1000;
        let start_exp = 55_000_i64;
        let char_id = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            1,
            "headless_e1",
            "ExpHero",
            10,
        );
        let hall_id = runtime.world_data.clan_halls[0].id;
        let clan_id = {
            let mut st = runtime.store.lock().unwrap();
            let clan = st.create_clan("ExpClan", char_id).unwrap();
            st.record_experience(char_id, 10, start_exp, 0, true).unwrap();
            st.upsert_castle_function(&crate::persistence::CastleFunctionRow {
                castle_id: 1,
                func_type: CASTLE_FUNC_EXP_RESTORE,
                level: 4,
                lease: 30_000,
                rate: 50,
                end_time: epoch_ms + 86_400_000,
            })
            .unwrap();
            st.upsert_clan_hall(&crate::persistence::ClanHallRow {
                hall_id,
                owner_clan_id: clan.id,
                state: 1,
                exp_level: 50,
                service_due_at: epoch_sec + 86_400,
                ..Default::default()
            })
            .unwrap();
            clan.id
        };
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .actor
            .as_mut()
            .unwrap()
            .clan_id = clan_id;
        state.sim.sieges.push(super::super::siege::CastleState {
            id: 1,
            name: "Gludio".to_string(),
            starts_at: 0,
            ends_at: 0,
            active: false,
            owner_clan_id: Some(clan_id),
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

        let thresholds = &runtime.world_data.static_world.experience().levels;
        let raw_loss = l2_cold_world_core::death::c4_death_penalty(
            start_exp,
            10,
            state.sim.config.general.max_level,
            thresholds,
            l2_cold_world_core::death::DeathPenaltyContext::default(),
        )
        .exp_lost;
        assert!(raw_loss > 0);

        let kill_and_restart = |state: &mut WorldState, x: i32, y: i32, z: i32, location: i32| {
            {
                let mut st = runtime.store.lock().unwrap();
                st.record_experience(char_id, 10, start_exp, 0, true).unwrap();
            }
            let _ = state
                .hot_world
                .set_position(char_id as u32, x as f32, y as f32, z as f32);
            let f = state.hot_world.get_entity(char_id as u32).unwrap().flags;
            let _ = state.hot_world.set_flags(char_id as u32, f | FLAG_ALIVE);
            let mut out = Vec::new();
            let death = super::super::death::on_player_died(
                &runtime.world_data,
                &runtime.store,
                state,
                1,
                char_id as u32,
                0,
                1_010,
                &mut out,
            )
            .expect("death outcome");
            assert_eq!(death.exp_lost, raw_loss);
            let f2 = state.hot_world.get_entity(char_id as u32).unwrap().flags;
            let _ = state.hot_world.set_flags(char_id as u32, f2 & !FLAG_ALIVE);
            runtime.on_restart_point(state, 1, location, &mut out);
            let ch = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
            let row = runtime
                .store
                .lock()
                .unwrap()
                .fetch_character_death_experience(char_id)
                .unwrap()
                .unwrap();
            (ch.exp, row.pending_restoration, row.death_context)
        };

        let set_ch_exp_level = |exp_level: i64| {
            let mut st = runtime.store.lock().unwrap();
            st.upsert_clan_hall(&crate::persistence::ClanHallRow {
                hall_id,
                owner_clan_id: clan_id,
                state: 1,
                exp_level,
                service_due_at: epoch_sec + 86_400,
                ..Default::default()
            })
            .unwrap();
        };

        let (gludio_x, gludio_y, gludio_z) = (-18_408, 113_250, -3_000);
        assert_eq!(l2_siege_core::rules::territory_castle_id(gludio_x, gludio_y), Some(1));
        let expected_50 = l2_cold_world_core::resurrect::death_restoration(
            raw_loss,
            start_exp,
            start_exp - raw_loss,
            50.0,
        )
        .total_exp;
        let expected_15 = l2_cold_world_core::resurrect::death_restoration(
            raw_loss,
            start_exp,
            start_exp - raw_loss,
            15.0,
        )
        .total_exp;

        // (a) To Village (location=0) inside owning castle territory with castle 50% + CH 50% -> 0%.
        let (exp_vil, pending_vil, ctx_vil) =
            kill_and_restart(&mut state, gludio_x, gludio_y, gludio_z, 0);
        assert_eq!(exp_vil, start_exp - raw_loss, "To Village must not apply castle EXP_RESTORE");
        assert!(!pending_vil);
        assert!(ctx_vil.contains("\"castleExpRestorePct\":50"), "{ctx_vil}");

        // (b) To Clan Hall (location=1) with CH 0% vs castle 50% -> 0% (CH rate only).
        set_ch_exp_level(0);
        let (exp_ch_0, pending_ch_0, ctx_ch_0) =
            kill_and_restart(&mut state, gludio_x, gludio_y, gludio_z, 1);
        assert_eq!(exp_ch_0, start_exp - raw_loss, "To Clan Hall with 0% CH must not apply castle EXP_RESTORE");
        assert!(!pending_ch_0);
        assert!(ctx_ch_0.contains("\"castleExpRestorePct\":50"), "{ctx_ch_0}");

        // (c) To Clan Hall (location=1) with CH 15% vs castle 50% -> 15% (CH rate only).
        set_ch_exp_level(15);
        let (exp_ch_15, pending_ch_15, ctx_ch_15) =
            kill_and_restart(&mut state, gludio_x, gludio_y, gludio_z, 1);
        assert_eq!(exp_ch_15, expected_15, "To Clan Hall with 15% CH must restore 15%, never castle 50%");
        assert!(!pending_ch_15);
        assert!(ctx_ch_15.contains("\"castleExpRestorePct\":50"), "{ctx_ch_15}");

        // (d) To Castle (location=2) inside owning castle territory with castle 50% + CH 50% -> 50% (NOT 75%).
        set_ch_exp_level(50);
        let (exp_castle, pending_castle, ctx_castle) =
            kill_and_restart(&mut state, gludio_x, gludio_y, gludio_z, 2);
        assert_eq!(exp_castle, expected_50, "To Castle with castle 50% + CH 50% must restore 50%, not 75%");
        assert!(!pending_castle);
        assert!(ctx_castle.contains("\"castleExpRestorePct\":50"), "{ctx_castle}");

        // Repeat restart must not double-restore EXP after pending restoration is cleared.
        let mut out2 = Vec::new();
        let f = state.hot_world.get_entity(char_id as u32).unwrap().flags;
        let _ = state.hot_world.set_flags(char_id as u32, f & !FLAG_ALIVE);
        runtime.on_restart_point(&mut state, 1, 1, &mut out2);
        let exp_castle_repeat = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .exp;
        assert_eq!(exp_castle_repeat, expected_50, "repeat restart must not double-restore EXP");

        // (e) To Castle (location=2) outside owning castle territory -> 0% castle restore.
        let (exp_out, pending_out, ctx_out) =
            kill_and_restart(&mut state, -200_000, -200_000, 0, 2);
        assert_eq!(exp_out, start_exp - raw_loss, "To Castle outside owning territory must restore 0%");
        assert!(!pending_out);
        assert!(ctx_out.contains("\"castleExpRestorePct\":0"), "{ctx_out}");
    }
}
