//! Player party state, C4 party HUD packets and party chat.
//!
//! The pure membership and reward math lives in `l2-party-core`; this module
//! owns the runtime side: the session party registry, invite/answer/leave/oust/
//! dismiss handlers, C4 `PartySmallWindow*`/`PartyMemberPosition` packets, the
//! periodic HUD/vitals update sweep and party chat relay.
//!
//! C4 party membership is runtime-only (no database persistence): logging out or
//! disconnecting removes the character from its party, promoting the next member
//! when the leader leaves while at least two members remain.

use std::collections::HashMap;

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_ask_for_team_up, encode_console_text, encode_join_party,
    encode_party_member_position, encode_party_small_window_delete_all, encode_speak,
    ConsoleParam,
};
use l2_c4_protocol::social_responses::{
    encode_party_small_window_add, encode_party_small_window_all,
    encode_party_small_window_delete, encode_party_small_window_update, encode_party_spelled,
};
use l2_hot_combat_core::PARTY_PACKET_LIMIT;
use l2_party_core::command_channel::{
    can_create_command_channel, cc_leader_propagates, cc_same_channel_non_hostile,
    evaluate_cc_activation, remove_party_from_cc, try_add_party_to_cc, try_oust_party_from_cc,
    CC_MIN_ACTIVATION_PARTIES,
};
use l2_party_core::{
    allocate_party_loot, evaluate_party_decline, DismissOutcome, LeaveOutcome, PartyRoster,
    PARTY_REWARD_RADIUS,
};

use super::*;

/// C4 party chat channel (`Say2` type 3).
pub(super) const CHAT_PARTY: i32 = 3;
/// C4 command-channel chat (`Say2` type 15).
pub(super) const CHAT_COMMAND_CHANNEL: i32 = 15;
/// C4 `REQUEST_TIMEOUT` (15 s) for pending party invitations.
use l2_party_core::roster::{
    evaluate_party_accept, evaluate_party_invite, is_party_invite_expired, party_chat_delivery,
    PARTY_INVITE_TIMEOUT_MS,
};
/// Maximum rate for `PartySmallWindowUpdate` packets per member (500 ms).
const PARTY_HUD_UPDATE_INTERVAL_MS: u64 = 500;
/// `PartyCompanionService.PARTY_POSITION_UPDATE_DISTANCE` (150 units).
const PARTY_POSITION_UPDATE_DISTANCE: f64 = 150.0;
/// Send `PartyMemberPosition` at least this often even when nobody moved (12.5 s C4 cadence).
const PARTY_POSITION_FORCED_INTERVAL_MS: u64 = 12_500;
/// C4 `SystemMessageId`: `$c1 has joined the party.`
const SYSMSG_JOINED_PARTY: i32 = 107;
/// C4 `SystemMessageId`: `$c1 has left the party.`
const SYSMSG_LEFT_PARTY: i32 = 108;
/// C4 `SystemMessageId`: `$c1 was expelled from the party.`
const SYSMSG_EXPELLED_FROM_PARTY: i32 = 201;
/// C4 `SystemMessageId`: `$c1 has become the party leader.`
const SYSMSG_BECAME_PARTY_LEADER: i32 = 1384;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PartyRemovalReason {
    Left,
    Expelled,
}

/// One pending party invitation. The target session stores it in
/// `pending_party_invite`; the requestor stores the matching outgoing record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PendingPartyInvite {
    pub requestor_char_id: i64,
    pub target_char_id: i64,
    pub distribution: i32,
    pub expires_ms: u64,
}

/// One pending command-channel invitation requiring explicit target consent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PendingCcInvite {
    pub cc_id: u64,
    pub requestor_char_id: i64,
    pub target_char_id: i64,
    pub expires_ms: u64,
}

/// Runtime command channel (MPCC) grouping multiple player parties.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CommandChannel {
    pub id: u64,
    pub leader_party_id: u64,
    pub leader_char_id: i64,
    pub party_ids: Vec<u64>,
    pub min_activation_parties: usize,
    pub active: bool,
}

/// Runtime party and command-channel registry stored on [`WorldState`].
#[derive(Default)]
pub(super) struct PartyRegistry {
    next_id: u64,
    groups: HashMap<u64, PartyGroup>,
    next_cc_id: u64,
    command_channels: HashMap<u64, CommandChannel>,
    party_to_cc: HashMap<u64, u64>,
}

#[derive(Clone, Debug)]
pub(super) struct PartyGroup {
    pub roster: PartyRoster,
    pub names: HashMap<i64, String>,
    pub loot_cursor: usize,
    last_hud: HashMap<i64, HudSnapshot>,
    last_hud_ms: HashMap<i64, u64>,
    last_pos: HashMap<i64, (f32, f32, f32)>,
    last_pos_ms: u64,
    last_companion_tick_ms: u64,
}

impl PartyRegistry {
    /// Finds the live party containing `char_id`.
    pub(super) fn group_for_char(&self, char_id: i64) -> Option<(u64, &PartyGroup)> {
        self.groups
            .iter()
            .find_map(|(&id, group)| group.roster.contains(char_id).then_some((id, group)))
    }

    /// Returns the member character IDs for `party_id`, if present.
    pub(super) fn members_of(&self, party_id: u64) -> Option<&[i64]> {
        self.groups
            .get(&party_id)
            .map(|group| group.roster.members())
    }

    /// Current loot turn cursor for `party_id`.
    pub(super) fn party_loot_cursor(&self, party_id: u64) -> usize {
        self.groups.get(&party_id).map_or(0, |g| g.loot_cursor)
    }

    /// Previews `(recipient_char_id, next_cursor)` for a party loot pickup
    /// starting at `cursor` without mutating `loot_cursor`, so capacity checks
    /// can skip full members or abort cleanly.
    pub(super) fn preview_party_loot(
        &self,
        party_id: u64,
        is_spoil: bool,
        eligible: &[i64],
        cursor: usize,
        roll: usize,
        fallback: i64,
    ) -> (i64, usize) {
        let Some(group) = self.groups.get(&party_id) else {
            return (fallback, cursor);
        };
        allocate_party_loot(
            group.roster.distribution(),
            is_spoil,
            eligible,
            cursor,
            roll,
            fallback,
        )
    }

    /// Commits the advanced `loot_cursor` after a party pickup succeeds.
    pub(super) fn commit_party_loot_cursor(&mut self, party_id: u64, next_cursor: usize) {
        if let Some(group) = self.groups.get_mut(&party_id) {
            group.loot_cursor = next_cursor;
        }
    }

    pub(super) fn command_channel_for_party(&self, party_id: u64) -> Option<&CommandChannel> {
        let cc_id = self.party_to_cc.get(&party_id)?;
        self.command_channels.get(cc_id)
    }

    pub(super) fn command_channel_for_char(&self, char_id: i64) -> Option<&CommandChannel> {
        let (party_id, _) = self.group_for_char(char_id)?;
        self.command_channel_for_party(party_id)
    }

    /// Returns `true` when both characters belong to the same command channel,
    /// evaluating non-hostility via `cc_same_channel_non_hostile`.
    pub(super) fn in_same_command_channel(&self, char_a: i64, char_b: i64) -> bool {
        let same = match (
            self.command_channel_for_char(char_a),
            self.command_channel_for_char(char_b),
        ) {
            (Some(a), Some(b)) => a.id == b.id,
            _ => false,
        };
        cc_same_channel_non_hostile(same)
    }

    pub(super) fn create_command_channel(
        &mut self,
        leader_char_id: i64,
        is_clan_leader: bool,
        clan_level: i32,
    ) -> Result<u64, &'static str> {
        let Some((party_id, group)) = self.group_for_char(leader_char_id) else {
            return Err("not_in_party");
        };
        if !group.roster.is_leader(leader_char_id) {
            return Err("not_party_leader");
        }
        let in_channel = self.party_to_cc.contains_key(&party_id);
        if !can_create_command_channel(is_clan_leader, clan_level, in_channel) {
            return Err("cannot_create_cc");
        }
        self.next_cc_id = self.next_cc_id.saturating_add(1);
        let cc_id = self.next_cc_id;
        let (_eff, active) = evaluate_cc_activation(CC_MIN_ACTIVATION_PARTIES, 1);
        self.command_channels.insert(
            cc_id,
            CommandChannel {
                id: cc_id,
                leader_party_id: party_id,
                leader_char_id,
                party_ids: vec![party_id],
                min_activation_parties: CC_MIN_ACTIVATION_PARTIES,
                active,
            },
        );
        self.party_to_cc.insert(party_id, cc_id);
        Ok(cc_id)
    }

    pub(super) fn add_party_to_command_channel(
        &mut self,
        requester_char_id: i64,
        target_leader_char_id: i64,
    ) -> Result<(u64, usize, bool), &'static str> {
        let Some((req_party_id, _)) = self.group_for_char(requester_char_id) else {
            return Err("not_in_party");
        };
        let Some(&cc_id) = self.party_to_cc.get(&req_party_id) else {
            return Err("no_command_channel");
        };
        let target_info = self.group_for_char(target_leader_char_id).map(|(pid, g)| {
            (pid, g.roster.is_leader(target_leader_char_id))
        });
        let (target_party_id, target_is_leader, target_in_party) = match target_info {
            Some((pid, is_leader)) => (pid, is_leader, true),
            None => (0, false, false),
        };
        let target_in_channel = target_in_party && self.party_to_cc.contains_key(&target_party_id);
        let same_party = target_in_party && target_party_id == req_party_id;
        let Some(cc) = self.command_channels.get_mut(&cc_id) else {
            return Err("no_command_channel");
        };
        let requester_leader = cc.leader_char_id == requester_char_id;
        let (allowed, _after) = try_add_party_to_cc(
            cc.party_ids.len(),
            requester_leader,
            target_is_leader,
            target_in_party,
            target_in_channel,
            same_party,
        );
        if !allowed {
            return Err("add_party_refused");
        }
        cc.party_ids.push(target_party_id);
        let (_eff, active) = evaluate_cc_activation(cc.min_activation_parties, cc.party_ids.len());
        cc.active = active;
        let count = cc.party_ids.len();
        self.party_to_cc.insert(target_party_id, cc_id);
        Ok((cc_id, count, active))
    }

    pub(super) fn remove_party_from_command_channel(&mut self, party_id: u64) -> Option<(u64, &'static str, Vec<u64>)> {
        let cc_id = self.party_to_cc.remove(&party_id)?;
        let (outcome, parties_after, all_parties) = {
            let cc = self.command_channels.get(&cc_id)?;
            let removed_held_leader = cc.leader_party_id == party_id;
            let (outcome, after) = remove_party_from_cc(cc.party_ids.len(), removed_held_leader);
            (outcome, after, cc.party_ids.clone())
        };
        if outcome == "disband_channel" {
            self.command_channels.remove(&cc_id);
            for pid in &all_parties {
                self.party_to_cc.remove(pid);
            }
            Some((cc_id, outcome, all_parties))
        } else {
            if let Some(cc) = self.command_channels.get_mut(&cc_id) {
                cc.party_ids.retain(|&pid| pid != party_id);
                let (_eff, active) = evaluate_cc_activation(cc.min_activation_parties, parties_after);
                cc.active = active;
            }
            Some((cc_id, outcome, vec![party_id]))
        }
    }

    pub(super) fn oust_party_from_command_channel(
        &mut self,
        requester_char_id: i64,
        target_party_id: u64,
    ) -> Result<(u64, bool, Vec<u64>), &'static str> {
        let Some((req_party_id, _)) = self.group_for_char(requester_char_id) else {
            return Err("not_in_party");
        };
        let Some(&cc_id) = self.party_to_cc.get(&req_party_id) else {
            return Err("no_command_channel");
        };
        let (allowed, parties_after, disbanded, all_parties) = {
            let Some(cc) = self.command_channels.get(&cc_id) else {
                return Err("no_command_channel");
            };
            if !cc.party_ids.contains(&target_party_id) {
                return Err("target_not_in_channel");
            }
            let (allowed, after, disbanded) =
                try_oust_party_from_cc(cc.leader_char_id == requester_char_id, cc.party_ids.len());
            (allowed, after, disbanded, cc.party_ids.clone())
        };
        if !allowed {
            return Err("not_channel_leader");
        }
        if disbanded {
            self.command_channels.remove(&cc_id);
            for pid in &all_parties {
                self.party_to_cc.remove(pid);
            }
            Ok((cc_id, true, all_parties))
        } else {
            self.party_to_cc.remove(&target_party_id);
            if let Some(cc) = self.command_channels.get_mut(&cc_id) {
                cc.party_ids.retain(|&pid| pid != target_party_id);
                let (_eff, active) = evaluate_cc_activation(cc.min_activation_parties, parties_after);
                cc.active = active;
            }
            Ok((cc_id, false, vec![target_party_id]))
        }
    }

    fn propagate_party_leader_to_cc(&mut self, party_id: u64, new_leader_char_id: i64) -> Option<u64> {
        let cc_id = *self.party_to_cc.get(&party_id)?;
        let cc = self.command_channels.get_mut(&cc_id)?;
        if cc_leader_propagates(cc.leader_party_id == party_id, cc.leader_char_id != new_leader_char_id) {
            cc.leader_char_id = new_leader_char_id;
            Some(cc_id)
        } else {
            None
        }
    }
}

#[cfg(test)]
impl PartyRegistry {
    /// Test-only: registers a party with a leader and `(char_id, name)` members.
    /// The leader is added first; all members must be distinct positive ids.
    pub(super) fn insert_test_party(
        &mut self,
        leader_char_id: i64,
        distribution: i32,
        members: &[(i64, &str)],
    ) -> u64 {
        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        let mut roster = PartyRoster::new(leader_char_id, distribution).expect("valid test leader");
        let mut names = HashMap::new();
        for &(char_id, name) in members {
            names.insert(char_id, name.to_string());
            if char_id != leader_char_id {
                roster.add_member(char_id).expect("valid test member");
            }
        }
        self.groups.insert(
            id,
            PartyGroup {
                roster,
                names,
                loot_cursor: 0,
                last_hud: HashMap::new(),
                last_hud_ms: HashMap::new(),
                last_pos: HashMap::new(),
                last_pos_ms: 0,
                last_companion_tick_ms: 0,
            },
        );
        id
    }

    /// Test-only: updates a party's loot distribution and cursor.
    pub(super) fn groups_mut_for_test(&mut self, party_id: u64, distribution: i32, cursor: usize) {
        if let Some(group) = self.groups.get_mut(&party_id) {
            group.roster.set_distribution(distribution);
            group.loot_cursor = cursor;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HudSnapshot {
    level: i32,
    class_id: i32,
    hp: i32,
    max_hp: i32,
    mp: i32,
    max_mp: i32,
    cp: i32,
    max_cp: i32,
}

#[derive(Clone, Debug)]
struct MemberInfo {
    conn_id: u64,
    char_id: i64,
    name: String,
    level: i32,
    class_id: i32,
}

#[inline]
fn now_ms(state: &WorldState) -> u64 {
    state.wall_clock.now_ms()
}

fn in_world_member(state: &WorldState, char_id: i64) -> Option<MemberInfo> {
    if let Some(&conn_id) = state.char_to_conn.get(&char_id) {
        let session = state.sessions.get(&conn_id)?;
        if session.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = session.actor.as_ref()?;
        return Some(MemberInfo {
            conn_id,
            char_id,
            name: actor.name.clone(),
            level: actor.level.max(1),
            class_id: actor.class_id,
        });
    }
    let info = super::bots::bot_party_member_info(&state.sim.living, char_id)?;
    if !info.is_party_companion {
        let entity = u32::try_from(char_id).ok()?;
        state.hot_world.get_entity(entity)?;
    }
    Some(MemberInfo {
        conn_id: 0,
        char_id,
        name: info.name,
        level: info.level,
        class_id: info.class_id,
    })
}

fn send_to_char(
    state: &mut WorldState,
    char_id: i64,
    payload: &[u8],
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some(&conn_id) = state.char_to_conn.get(&char_id) {
        queue_send(&mut state.sessions, conn_id, payload, outbound);
    }
}

/// Builds the `[id, cp, max_cp, hp, max_hp, mp, max_mp, lvl, class_id]` row and
/// name for one live party member, matching `PartySmallWindowAll` rows.
fn member_row(state: &WorldState, info: &MemberInfo) -> (String, [i32; 9]) {
    let (cp, max_cp, hp, max_hp, mp, max_mp) = state
        .hot_world
        .get_entity(info.char_id as u32)
        .map(|snap| {
            (
                f64_to_i32(f64::from(snap.cp)),
                f64_to_i32(f64::from(snap.max_cp)),
                f64_to_i32(f64::from(snap.hp)),
                f64_to_i32(f64::from(snap.max_hp)),
                f64_to_i32(f64::from(snap.mp)),
                f64_to_i32(f64::from(snap.max_mp)),
            )
        })
        .unwrap_or((0, 0, 0, 0, 0, 0));
    (
        info.name.clone(),
        [
            info.char_id as i32,
            cp,
            max_cp,
            hp,
            max_hp,
            mp,
            max_mp,
            info.level,
            info.class_id,
        ],
    )
}

fn hud_snapshot(row: &[i32; 9]) -> HudSnapshot {
    HudSnapshot {
        level: row[7],
        class_id: row[8],
        hp: row[3],
        max_hp: row[4],
        mp: row[5],
        max_mp: row[6],
        cp: row[1],
        max_cp: row[2],
    }
}

fn encode_all_for(state: &WorldState, group: &PartyGroup, exclude: i64) -> Option<Vec<u8>> {
    let mut rows = Vec::with_capacity(group.roster.len());
    for &char_id in group.roster.members() {
        if char_id == exclude {
            continue;
        }
        let info = in_world_member(state, char_id)?;
        rows.push(member_row(state, &info));
    }
    let names: Vec<&str> = rows.iter().map(|(name, _)| name.as_str()).collect();
    let mut ints = Vec::with_capacity(rows.len() * 9);
    for (_, row) in &rows {
        ints.extend_from_slice(row);
    }
    Some(encode_party_small_window_all(
        group.roster.leader() as i32,
        group.roster.distribution(),
        &names,
        &ints,
    ))
}

fn send_positions(state: &mut WorldState, group_id: u64, outbound: &mut Vec<OutboundCmd>) {
    let (entries, members): (Vec<i32>, Vec<i64>) = {
        let Some(group) = state.sim.parties.groups.get(&group_id) else {
            return;
        };
        let mut entries = Vec::new();
        let mut members = Vec::new();
        for &char_id in group.roster.members() {
            let Some(info) = in_world_member(state, char_id) else {
                continue;
            };
            let Some(snap) = state.hot_world.get_entity(info.char_id as u32) else {
                continue;
            };
            entries.push(info.char_id as i32);
            entries.push(f64_to_i32(f64::from(snap.x)));
            entries.push(f64_to_i32(f64::from(snap.y)));
            entries.push(f64_to_i32(f64::from(snap.z)));
            members.push(char_id);
        }
        (entries, members)
    };
    if entries.is_empty() {
        return;
    }
    let pkt = encode_party_member_position(&entries);
    let ts = now_ms(state);
    for char_id in members {
        send_to_char(state, char_id, &pkt, outbound);
    }
    if let Some(group) = state.sim.parties.groups.get_mut(&group_id) {
        group.last_pos_ms = ts;
        for &char_id in group.roster.members() {
            if let Some(snap) = state.hot_world.get_entity(char_id as u32) {
                group.last_pos.insert(char_id, (snap.x, snap.y, snap.z));
            }
        }
    }
}

fn sync_hud_cache(state: &mut WorldState, group_id: u64) {
    let ts = now_ms(state);
    let member_rows: Vec<(i64, [i32; 9])> = {
        let Some(group) = state.sim.parties.groups.get(&group_id) else {
            return;
        };
        group
            .roster
            .members()
            .iter()
            .filter_map(|&char_id| {
                let info = in_world_member(state, char_id)?;
                let (_, row) = member_row(state, &info);
                Some((char_id, row))
            })
            .collect()
    };
    if let Some(group) = state.sim.parties.groups.get_mut(&group_id) {
        for (char_id, row) in member_rows {
            group.last_hud.insert(char_id, hud_snapshot(&row));
            group.last_hud_ms.insert(char_id, ts);
        }
    }
}

/// Rebuilds every member's party window: `PartySmallWindowDeleteAll` followed by
/// `PartySmallWindowAll` excluding the receiver (the C4 layout used by the
/// reference `broadcastToPartyMembersNewLeader`), then a fresh position snapshot.
fn refresh_all_windows(state: &mut WorldState, group_id: u64, outbound: &mut Vec<OutboundCmd>) {
    let members: Vec<i64> = {
        let Some(group) = state.sim.parties.groups.get(&group_id) else {
            return;
        };
        group.roster.members().to_vec()
    };
    for char_id in members {
        let Some(info) = in_world_member(state, char_id) else {
            continue;
        };
        if info.conn_id == 0 {
            continue;
        }
        let Some(all_pkt) = state.sim.parties.groups.get(&group_id).and_then(|group| encode_all_for(state, group, char_id)) else {
            continue;
        };
        let del_all = encode_party_small_window_delete_all();
        queue_send(&mut state.sessions, info.conn_id, &del_all, outbound);
        queue_send(&mut state.sessions, info.conn_id, &all_pkt, outbound);
    }
    sync_hud_cache(state, group_id);
    send_positions(state, group_id, outbound);
}

/// Living online party members strictly within 3D `PARTY_REWARD_RADIUS` of
/// `(x, y, z)`. Returns `None` when `char_id` is solo or not in a multi-member party.
pub(super) fn eligible_party_loot_members(
    state: &WorldState,
    char_id: i64,
    x: f32,
    y: f32,
    z: f32,
) -> Option<(u64, i32, Vec<i64>)> {
    let (pid, group) = state.sim.parties.group_for_char(char_id)?;
    if group.roster.len() <= 1 {
        return None;
    }
    let dist = group.roster.distribution();
    let mut eligible = Vec::with_capacity(group.roster.len());
    for &member_id in group.roster.members() {
        let Some(&mconn) = state.char_to_conn.get(&member_id) else {
            continue;
        };
        let online = state
            .sessions
            .get(&mconn)
            .is_some_and(|s| s.phase == ConnPhase::InWorld && s.actor.is_some());
        if !online {
            continue;
        }
        let Some(msnap) = state.hot_world.get_entity(member_id as u32) else {
            continue;
        };
        if (msnap.flags & FLAG_ALIVE) == 0 {
            continue;
        }
        let dx = f64::from(msnap.x) - f64::from(x);
        let dy = f64::from(msnap.y) - f64::from(y);
        let dz = f64::from(msnap.z) - f64::from(z);
        let dist_sq = dx * dx + dy * dy + dz * dz;
        if dist_sq.is_finite() && dist_sq < PARTY_REWARD_RADIUS * PARTY_REWARD_RADIUS {
            eligible.push(member_id);
        }
    }
    Some((pid, dist, eligible))
}

/// Sends the C4 join sequence: new member `PartySmallWindowAll` (existing members),
/// existing members `PartySmallWindowAdd` for the new member, `SystemMessage 107`
/// (`$c1 has joined the party.`), then a position snapshot to everyone.
fn send_join_packets(
    state: &mut WorldState,
    group_id: u64,
    new_member: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let existing: Vec<i64> = {
        let Some(group) = state.sim.parties.groups.get(&group_id) else {
            return;
        };
        group
            .roster
            .members()
            .iter()
            .copied()
            .filter(|&id| id != new_member)
            .collect()
    };
    // New member window: all other members, receiver excluded (skip bot companions).
    if let Some(all_pkt) = state.sim.parties.groups.get(&group_id).and_then(|group| encode_all_for(state, group, new_member)) {
        if let Some(info) = in_world_member(state, new_member) {
            if info.conn_id != 0 {
                queue_send(&mut state.sessions, info.conn_id, &all_pkt, outbound);
            }
        }
    }
    // Existing members: one PartySmallWindowAdd row for the new member + SysMsg 107.
    let (add_pkt, join_msg) = {
        let Some(group) = state.sim.parties.groups.get(&group_id) else {
            return;
        };
        let Some(info) = in_world_member(state, new_member) else {
            return;
        };
        let (name, row) = member_row(state, &info);
        let add_pkt = encode_party_small_window_add(
            group.roster.leader() as i32,
            group.roster.distribution(),
            row[0],
            &name,
            row[1],
            row[2],
            row[3],
            row[4],
            row[5],
            row[6],
            row[7],
            row[8],
        );
        let join_msg = encode_console_text(SYSMSG_JOINED_PARTY, &[ConsoleParam::Text(&name)]);
        (add_pkt, join_msg)
    };
    for char_id in &existing {
        if let Some(info) = in_world_member(state, *char_id) {
            if info.conn_id != 0 {
                queue_send(&mut state.sessions, info.conn_id, &add_pkt, outbound);
                queue_send(&mut state.sessions, info.conn_id, &join_msg, outbound);
            }
        }
    }
    // Exchange active PartySpelled (0xee) packets between the joining member and existing members.
    let now = now_ms(state);
    if let Some(new_pkt) = build_party_spelled_packet_for_char(state, new_member, now, false) {
        for &char_id in &existing {
            send_to_char(state, char_id, &new_pkt, outbound);
        }
    }
    for &char_id in &existing {
        if let Some(pkt) = build_party_spelled_packet_for_char(state, char_id, now, false) {
            send_to_char(state, new_member, &pkt, outbound);
        }
    }
    sync_hud_cache(state, group_id);
    send_positions(state, group_id, outbound);
}

fn build_party_spelled_packet_for_char(
    state: &WorldState,
    char_id: i64,
    now_ms: u64,
    send_when_empty: bool,
) -> Option<Vec<u8>> {
    let conn_id = *state.char_to_conn.get(&char_id)?;
    let session = state.sessions.get(&conn_id)?;
    if session.phase != ConnPhase::InWorld || session.actor.is_none() {
        return None;
    }
    let triples = super::effects::collect_packet_effect_triples(
        &session.effects,
        now_ms,
        true,
        PARTY_PACKET_LIMIT,
    );
    if triples.is_empty() && !send_when_empty {
        return None;
    }
    let oid = i32::try_from(char_id).ok()?;
    Some(encode_party_spelled(0, oid, &triples))
}

/// Broadcasts `PartySpelled` (`0xee`, `summon=0`) for `char_id` to every other
/// online member of its party. Emits even when empty so dispels/expirations
/// clear stale buff icons on party members' HUDs.
pub(super) fn broadcast_party_spelled_for_char(
    state: &mut WorldState,
    char_id: i64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let recipients: Vec<i64> = match state.sim.parties.group_for_char(char_id) {
        Some((_, group)) => group
            .roster
            .members()
            .iter()
            .copied()
            .filter(|&member_id| member_id != char_id && state.char_to_conn.contains_key(&member_id))
            .collect(),
        None => return,
    };
    if recipients.is_empty() {
        return;
    }
    let Some(pkt) = build_party_spelled_packet_for_char(state, char_id, now_ms, true) else {
        return;
    };
    for member_id in recipients {
        send_to_char(state, member_id, &pkt, outbound);
    }
}

fn clear_session_party_state(state: &mut WorldState, conn_id: u64) {
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.party_id = None;
        session.pending_party_invite = None;
        session.outgoing_party_invite = None;
    }
}

/// Clears every pending invitation involving `char_id` (as requestor or target).
fn clear_pending_invites_for_char(state: &mut WorldState, char_id: i64) {
    let conns: Vec<u64> = state.sessions.keys().copied().collect();
    for conn_id in conns {
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if matches!(session.pending_party_invite, Some(inv) if inv.requestor_char_id == char_id || inv.target_char_id == char_id)
            {
                session.pending_party_invite = None;
            }
            if matches!(session.outgoing_party_invite, Some(inv) if inv.requestor_char_id == char_id || inv.target_char_id == char_id)
            {
                session.outgoing_party_invite = None;
            }
        }
    }
}

fn release_bot_companion(state: &mut WorldState, char_id: i64) {
    if state.char_to_conn.contains_key(&char_id) {
        return;
    }
    let now = state.epoch_now_ms();
    super::bots::release_party_companion(&mut state.sim.living, char_id, now);
}

/// Ends a party: every member receives `PartySmallWindowDeleteAll` and loses its
/// party pointer; the group is removed from the registry (and any command channel).
fn disband_party_members(
    state: &mut WorldState,
    group_id: u64,
    members: &[i64],
    outbound: &mut Vec<OutboundCmd>,
) {
    let _ = state.sim.parties.remove_party_from_command_channel(group_id);
    let del_all = encode_party_small_window_delete_all();
    for &char_id in members {
        release_bot_companion(state, char_id);
        send_to_char(state, char_id, &del_all, outbound);
        clear_pending_invites_for_char(state, char_id);
    }
    let conns: Vec<u64> = state.sessions.keys().copied().collect();
    for conn_id in conns {
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if session.party_id == Some(group_id) {
                session.party_id = None;
            }
        }
    }
}

/// Removes `member_char` from `group_id`, emits the C4 removal/leader-change
/// packets and system messages (`108` left, `201` expelled, `1384` new leader),
/// and drops the group when the party ends. Returns `true` when the group was removed.
pub(super) fn remove_member_from_party(
    state: &mut WorldState,
    group_id: u64,
    member_char: i64,
    reason: PartyRemovalReason,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let removal_msg_id = match reason {
        PartyRemovalReason::Left => SYSMSG_LEFT_PARTY,
        PartyRemovalReason::Expelled => SYSMSG_EXPELLED_FROM_PARTY,
    };
    let (outcome, removed_name, remaining) = {
        let Some(group) = state.sim.parties.groups.get_mut(&group_id) else {
            return true;
        };
        let name = group
            .names
            .get(&member_char)
            .cloned()
            .unwrap_or_default();
        let outcome = group.roster.remove_member(member_char);
        (outcome, name, group.roster.members().to_vec())
    };
    match outcome {
        LeaveOutcome::NotMember => {
            // Nothing to remove; make sure the session no longer points at a
            // stale group.
            if let Some(&conn_id) = state.char_to_conn.get(&member_char) {
                clear_session_party_state(state, conn_id);
            }
            false
        }
        LeaveOutcome::MemberRemoved { removed, .. } => {
            release_bot_companion(state, removed);
            super::seven_signs::on_festival_member_exit(state, removed, outbound);
            clear_pending_invites_for_char(state, removed);
            if let Some(&conn_id) = state.char_to_conn.get(&removed) {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    if session.party_id == Some(group_id) {
                        session.party_id = None;
                    }
                }
            }
            let del_all = encode_party_small_window_delete_all();
            send_to_char(state, removed, &del_all, outbound);
            let del = encode_party_small_window_delete(removed as i32, &removed_name);
            let msg = (!removed_name.is_empty())
                .then(|| encode_console_text(removal_msg_id, &[ConsoleParam::Text(&removed_name)]));
            for &member in &remaining {
                send_to_char(state, member, &del, outbound);
                if let Some(pkt) = msg.as_ref() {
                    send_to_char(state, member, pkt, outbound);
                }
            }
            if !remaining.iter().any(|id| state.char_to_conn.contains_key(id)) {
                for &member in &remaining {
                    release_bot_companion(state, member);
                }
                let _ = state.sim.parties.remove_party_from_command_channel(group_id);
                state.sim.parties.groups.remove(&group_id);
                super::rift::on_party_member_removed(state, group_id, removed, &remaining, true, outbound);
                return true;
            }
            if let Some(group) = state.sim.parties.groups.get_mut(&group_id) {
                group.names.remove(&removed);
                group.last_hud.remove(&removed);
                group.last_hud_ms.remove(&removed);
                group.last_pos.remove(&removed);
            }
            super::rift::on_party_member_removed(state, group_id, removed, &remaining, false, outbound);
            false
        }
        LeaveOutcome::LeaderChanged { removed, new_leader, .. } => {
            super::seven_signs::on_festival_member_exit(state, removed, outbound);
            clear_pending_invites_for_char(state, removed);
            if let Some(&conn_id) = state.char_to_conn.get(&removed) {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    if session.party_id == Some(group_id) {
                        session.party_id = None;
                    }
                }
            }
            let del_all = encode_party_small_window_delete_all();
            send_to_char(state, removed, &del_all, outbound);
            // If no human players remain (only bot companions), disband cleanly.
            if !remaining.iter().any(|id| state.char_to_conn.contains_key(id)) {
                release_bot_companion(state, removed);
                for &member in &remaining {
                    release_bot_companion(state, member);
                }
                let _ = state.sim.parties.remove_party_from_command_channel(group_id);
                state.sim.parties.groups.remove(&group_id);
                super::rift::on_party_member_removed(state, group_id, removed, &remaining, true, outbound);
                return true;
            }
            // Ensure a human player holds leadership if the next member was a bot.
            let new_leader = if !state.char_to_conn.contains_key(&new_leader) {
                if let Some(&first_human) = remaining
                    .iter()
                    .find(|id| state.char_to_conn.contains_key(id))
                {
                    let promoted = state
                        .sim
                        .parties
                        .groups
                        .get_mut(&group_id)
                        .is_some_and(|group| group.roster.change_leader(new_leader, first_human).is_ok());
                    if promoted {
                        first_human
                    } else {
                        new_leader
                    }
                } else {
                    new_leader
                }
            } else {
                new_leader
            };
            let new_leader_name = state
                .sim
                .parties
                .groups
                .get_mut(&group_id)
                .map(|group| {
                    group.names.remove(&removed);
                    group.last_hud.remove(&removed);
                    group.last_hud_ms.remove(&removed);
                    group.last_pos.remove(&removed);
                    group.names.get(&new_leader).cloned().unwrap_or_default()
                })
                .unwrap_or_default();
            let _ = state
                .sim
                .parties
                .propagate_party_leader_to_cc(group_id, new_leader);
            let del = encode_party_small_window_delete(removed as i32, &removed_name);
            let msg = (!removed_name.is_empty())
                .then(|| encode_console_text(removal_msg_id, &[ConsoleParam::Text(&removed_name)]));
            let leader_msg = (!new_leader_name.is_empty()).then(|| {
                encode_console_text(
                    SYSMSG_BECAME_PARTY_LEADER,
                    &[ConsoleParam::Text(&new_leader_name)],
                )
            });
            for &member in &remaining {
                send_to_char(state, member, &del, outbound);
                if let Some(pkt) = msg.as_ref() {
                    send_to_char(state, member, pkt, outbound);
                }
            }
            refresh_all_windows(state, group_id, outbound);
            if let Some(pkt) = leader_msg.as_ref() {
                for &member in &remaining {
                    send_to_char(state, member, pkt, outbound);
                }
            }
            super::rift::on_party_member_removed(state, group_id, removed, &remaining, false, outbound);
            false
        }
        LeaveOutcome::Disbanded { removed, remaining_members } => {
            release_bot_companion(state, removed);
            for &member in &remaining_members {
                release_bot_companion(state, member);
            }
            super::seven_signs::on_festival_member_exit(state, removed, outbound);
            for &member in &remaining_members {
                super::seven_signs::on_festival_member_exit(state, member, outbound);
            }
            clear_pending_invites_for_char(state, removed);
            let del_all = encode_party_small_window_delete_all();
            send_to_char(state, removed, &del_all, outbound);
            if !removed_name.is_empty() {
                let del = encode_party_small_window_delete(removed as i32, &removed_name);
                let msg = encode_console_text(removal_msg_id, &[ConsoleParam::Text(&removed_name)]);
                for &member in &remaining_members {
                    send_to_char(state, member, &del, outbound);
                    send_to_char(state, member, &msg, outbound);
                }
            }
            for &member in &remaining_members {
                send_to_char(state, member, &del_all, outbound);
                clear_pending_invites_for_char(state, member);
            }
            for member in std::iter::once(removed).chain(remaining_members.iter().copied()) {
                if let Some(&conn_id) = state.char_to_conn.get(&member) {
                    if let Some(session) = state.sessions.get_mut(&conn_id) {
                        if session.party_id == Some(group_id) {
                            session.party_id = None;
                        }
                    }
                }
            }
            let _ = state.sim.parties.remove_party_from_command_channel(group_id);
            state.sim.parties.groups.remove(&group_id);
            super::rift::on_party_member_removed(state, group_id, removed, &remaining_members, true, outbound);
            true
        }
    }
}

/// Relays command-channel chat (`Say2` type 15) to every member of every party in the
/// speaker's command channel.
pub(super) fn relay_command_channel_speak(
    state: &mut WorldState,
    conn_id: u64,
    speaker_name: &str,
    text: &str,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(speaker_char) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
    else {
        return false;
    };
    let members: Vec<i64> = {
        let Some(cc) = state.sim.parties.command_channel_for_char(speaker_char) else {
            return false;
        };
        if !cc.active {
            return false;
        }
        cc.party_ids
            .iter()
            .filter_map(|pid| state.sim.parties.members_of(*pid))
            .flat_map(|m| m.iter().copied())
            .collect()
    };
    let pkt = encode_speak(speaker_char as i32, CHAT_COMMAND_CHANNEL, speaker_name, text);
    for member in members {
        send_to_char(state, member, &pkt, outbound);
    }
    true
}

impl GameRuntime {
    /// Handles `.cc create|invite <name>|oust <name>|leave` command-channel actions.
    pub(super) fn on_command_channel_command(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        args: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, char_name, clan_id)) = state.sessions.get(&conn_id).and_then(|s| {
            (s.phase == ConnPhase::InWorld).then_some(())?;
            let a = s.actor.as_ref()?;
            Some((a.char_id, a.name.clone(), a.clan_id))
        }) else {
            return;
        };
        let parts: Vec<&str> = args.split_whitespace().collect();
        let sub = parts.first().copied().unwrap_or("");
        let msg = match sub {
            "create" => {
                let (is_clan_leader, clan_level) = if clan_id > 0 {
                    self.store
                        .lock()
                        .ok()
                        .and_then(|st| st.clan_by_id(clan_id))
                        .map(|c| (c.leader_id == char_id, c.level))
                        .unwrap_or((false, 0))
                } else {
                    (false, 0)
                };
                match state
                    .sim
                    .parties
                    .create_command_channel(char_id, is_clan_leader, clan_level)
                {
                    Ok(cc_id) => format!("Command channel #{cc_id} opened."),
                    Err(_) => {
                        send_action_failed(state, conn_id, outbound);
                        "Cannot create command channel (requires clan leader level 5+ in a party).".to_string()
                    }
                }
            }
            "invite" => {
                let now_ms = state.wall_clock.now_ms();
                let target_name = parts.get(1).copied().unwrap_or("");
                let target = state.sessions.iter().find_map(|(&cid, s)| {
                    let a = s.actor.as_ref()?;
                    (s.phase == ConnPhase::InWorld && a.name.eq_ignore_ascii_case(target_name))
                        .then_some((cid, a.char_id, a.name.clone()))
                });
                let Some((target_conn_id, target_char_id, target_disp)) = target else {
                    send_action_failed(state, conn_id, outbound);
                    let pkt = encode_speak(char_id as i32, 10, &char_name, "Target party leader is not online.");
                    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                    return;
                };
                let target_busy = state.sessions.get(&target_conn_id).is_some_and(|s| {
                    let dead = state
                        .hot_world
                        .get_entity(target_char_id as u32)
                        .is_none_or(|snap| (snap.flags & l2_hot_world_core::FLAG_ALIVE) == 0);
                    dead
                        || s.active_trade.is_some()
                        || s.active_merchant_trade.is_some()
                        || s.active_enchant_item.is_some()
                        || s.actor.as_ref().is_some_and(|a| a.private_store_type != 0)
                });
                let cc_opt = state
                    .sim
                    .parties
                    .command_channel_for_char(char_id)
                    .filter(|cc| cc.leader_char_id == char_id)
                    .map(|cc| (cc.id, cc.party_ids.len()));
                let req_party_id = state.sim.parties.group_for_char(char_id).map(|(pid, _)| pid);
                let target_party = state
                    .sim
                    .parties
                    .group_for_char(target_char_id)
                    .map(|(pid, g)| (pid, g.roster.is_leader(target_char_id)));
                let can_invite = if let (Some((cc_id, cc_len)), Some(req_pid), Some((t_pid, t_leader))) =
                    (cc_opt, req_party_id, target_party)
                {
                    let t_in_cc = state.sim.parties.party_to_cc.contains_key(&t_pid);
                    let (allowed, _) = try_add_party_to_cc(
                        cc_len,
                        true,
                        t_leader,
                        true,
                        t_in_cc,
                        t_pid == req_pid,
                    );
                    (allowed && !target_busy).then_some(cc_id)
                } else {
                    None
                };
                match can_invite {
                    Some(cc_id) => {
                        if let Some(target_sess) = state.sessions.get_mut(&target_conn_id) {
                            target_sess.pending_cc_invite = Some(PendingCcInvite {
                                cc_id,
                                requestor_char_id: char_id,
                                target_char_id,
                                expires_ms: now_ms.saturating_add(PARTY_INVITE_TIMEOUT_MS),
                            });
                        }
                        let notify = encode_speak(
                            target_char_id as i32,
                            10,
                            &target_disp,
                            &format!(
                                "{char_name} invites your party to command channel #{cc_id}. Type .cc accept or .cc decline."
                            ),
                        );
                        queue_send(&mut state.sessions, target_conn_id, &notify, outbound);
                        format!("Command channel invitation sent to {target_disp}.")
                    }
                    None => {
                        send_action_failed(state, conn_id, outbound);
                        "Cannot invite target party to command channel.".to_string()
                    }
                }
            }
            "accept" => {
                let now_ms = state.wall_clock.now_ms();
                let invite = state
                    .sessions
                    .get_mut(&conn_id)
                    .and_then(|s| s.pending_cc_invite.take());
                let Some(invite) = invite else {
                    send_action_failed(state, conn_id, outbound);
                    let pkt = encode_speak(char_id as i32, 10, &char_name, "No pending command channel invitation.");
                    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                    return;
                };
                let alive = state
                    .hot_world
                    .get_entity(char_id as u32)
                    .is_some_and(|snap| (snap.flags & l2_hot_world_core::FLAG_ALIVE) != 0);
                let busy = state.sessions.get(&conn_id).is_some_and(|s| {
                    s.active_trade.is_some()
                        || s.active_merchant_trade.is_some()
                        || s.active_enchant_item.is_some()
                        || s.actor.as_ref().is_some_and(|a| a.private_store_type != 0)
                });
                let cc_matches = state
                    .sim
                    .parties
                    .command_channel_for_char(invite.requestor_char_id)
                    .is_some_and(|cc| cc.id == invite.cc_id);
                if !alive || busy || now_ms > invite.expires_ms || !cc_matches {
                    send_action_failed(state, conn_id, outbound);
                    "Command channel invitation expired or cannot be accepted right now.".to_string()
                } else {
                    match state
                        .sim
                        .parties
                        .add_party_to_command_channel(invite.requestor_char_id, char_id)
                    {
                        Ok((cc_id, count, active)) => format!(
                            "Your party joined command channel #{cc_id} ({count} parties, active={active})."
                        ),
                        Err(_) => {
                            send_action_failed(state, conn_id, outbound);
                            "Cannot join command channel.".to_string()
                        }
                    }
                }
            }
            "decline" => {
                let dropped = state
                    .sessions
                    .get_mut(&conn_id)
                    .and_then(|s| s.pending_cc_invite.take());
                if dropped.is_some() {
                    "Command channel invitation declined.".to_string()
                } else {
                    send_action_failed(state, conn_id, outbound);
                    "No pending command channel invitation.".to_string()
                }
            }
            "oust" => {
                let target_name = parts.get(1).copied().unwrap_or("");
                let target_party_id = state.sessions.values().find_map(|s| {
                    let a = s.actor.as_ref()?;
                    if s.phase == ConnPhase::InWorld && a.name.eq_ignore_ascii_case(target_name) {
                        state.sim.parties.group_for_char(a.char_id).map(|(pid, _)| pid)
                    } else {
                        None
                    }
                });
                match target_party_id
                    .map(|pid| state.sim.parties.oust_party_from_command_channel(char_id, pid))
                {
                    Some(Ok((cc_id, disbanded, _))) => {
                        if disbanded {
                            format!("Command channel #{cc_id} disbanded.")
                        } else {
                            format!("Party ousted from command channel #{cc_id}.")
                        }
                    }
                    _ => {
                        send_action_failed(state, conn_id, outbound);
                        "Cannot oust party from command channel.".to_string()
                    }
                }
            }
            "leave" => {
                let party_id = state.sim.parties.group_for_char(char_id).map(|(pid, _)| pid);
                match party_id.and_then(|pid| state.sim.parties.remove_party_from_command_channel(pid)) {
                    Some((cc_id, outcome, _)) => format!("Command channel #{cc_id}: {outcome}."),
                    None => {
                        send_action_failed(state, conn_id, outbound);
                        "Your party is not in a command channel.".to_string()
                    }
                }
            }
            _ => "Usage: .cc create | invite <name> | accept | decline | oust <name> | leave".to_string(),
        };
        let pkt = encode_speak(char_id as i32, 10, &char_name, &msg);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
}

/// Removes a session from its party on logout/disconnect and drops pending
/// invitations. Called from `despawn_session_actor` before the actor is taken.
pub(super) fn on_session_removed(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let (char_id, party_id) = match state.sessions.get(&conn_id) {
        Some(session) => (
            session.actor.as_ref().map(|a| a.char_id).or_else(|| {
                state
                    .char_to_conn
                    .iter()
                    .find_map(|(&char_id, &c)| (c == conn_id).then_some(char_id))
            }),
            session.party_id,
        ),
        None => return,
    };
    if let Some(char_id) = char_id {
        clear_pending_invites_for_char(state, char_id);
    }
    if let Some(party_id) = party_id {
        if let Some(char_id) = char_id {
            remove_member_from_party(
                state,
                party_id,
                char_id,
                PartyRemovalReason::Left,
                outbound,
            );
        }
    }
    clear_session_party_state(state, conn_id);
}

/// Relays party chat (`Speak` type 3) to every member of the speaker's party,
/// including the speaker (C4 `L2Party.broadcastToPartyMembers`). Returns `false`
/// when the speaker is not in a live party.
pub(super) fn relay_party_speak(
    state: &mut WorldState,
    conn_id: u64,
    speaker_name: &str,
    text: &str,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let (char_id, party_id) = match state.sessions.get(&conn_id) {
        Some(session) => match session.actor.as_ref() {
            Some(actor) => (actor.char_id, session.party_id),
            None => return false,
        },
        None => return false,
    };
    let Some(party_id) = party_id else {
        return false;
    };
    let Some(group) = state.sim.parties.groups.get(&party_id) else {
        return false;
    };
    let (delivered, _) = party_chat_delivery(group.roster.contains(char_id));
    if !delivered {
        return false;
    }
    let members: Vec<i64> = group.roster.members().to_vec();
    let pkt = encode_speak(char_id as i32, CHAT_PARTY, speaker_name, text);
    for member in members {
        send_to_char(state, member, &pkt, outbound);
    }
    true
}

fn send_action_failed(state: &mut WorldState, conn_id: u64, outbound: &mut Vec<OutboundCmd>) {
    let fail = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
}

/// True when the session has a live pending party/trade request or an open
/// trade. C4's shared transaction state blocks a second invitation or trade.
pub(super) fn has_pending_transaction(session: &ConnSession, now: u64) -> bool {
    let invite_live = |inv: PendingPartyInvite| {
        let age = PARTY_INVITE_TIMEOUT_MS.saturating_sub(inv.expires_ms.saturating_sub(now));
        !is_party_invite_expired(age)
    };
    session.pending_party_invite.is_some_and(invite_live)
        || session.outgoing_party_invite.is_some_and(invite_live)
        || session
            .pending_trade_request
            .is_some_and(|req| req.expires_ms > now)
        || session
            .outgoing_trade_request
            .is_some_and(|req| req.expires_ms > now)
        || session.active_trade.is_some()
}

/// Periodic party sweep: expire invitations, drop stale members, emit
/// `PartySmallWindowUpdate` for changed vitals and `PartyMemberPosition` when
/// the group moved.
pub(super) fn tick_party(state: &mut WorldState, now: u64, outbound: &mut Vec<OutboundCmd>) {
    // Expire pending invitations.
    let conns: Vec<u64> = state.sessions.keys().copied().collect();
    for conn_id in conns {
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if session.pending_party_invite.is_some_and(|inv| inv.expires_ms <= now) {
                session.pending_party_invite = None;
            }
            if session.outgoing_party_invite.is_some_and(|inv| inv.expires_ms <= now) {
                session.outgoing_party_invite = None;
            }
        }
    }
    // Drop members whose session disappeared (defensive; disconnect handles this).
    let group_ids: Vec<u64> = state.sim.parties.groups.keys().copied().collect();
    for group_id in &group_ids {
        let stale: Vec<i64> = match state.sim.parties.groups.get(group_id) {
            Some(group) => group
                .roster
                .members()
                .iter()
                .copied()
                .filter(|&char_id| in_world_member(state, char_id).is_none())
                .collect(),
            None => continue,
        };
        for char_id in stale {
            remove_member_from_party(
                state,
                *group_id,
                char_id,
                PartyRemovalReason::Left,
                outbound,
            );
        }
    }
    // HUD and position updates.
    let group_ids: Vec<u64> = state.sim.parties.groups.keys().copied().collect();
    for group_id in group_ids {
        if !state.sim.parties.groups.contains_key(&group_id) {
            continue;
        }
        let members: Vec<i64> = match state.sim.parties.groups.get(&group_id) {
            Some(group) => group.roster.members().to_vec(),
            None => continue,
        };
        for &char_id in &members {
            let Some(info) = in_world_member(state, char_id) else {
                continue;
            };
            let (name, row) = member_row(state, &info);
            let snapshot = hud_snapshot(&row);
            let should_send = match state.sim.parties.groups.get(&group_id) {
                Some(group) => {
                    let changed = group.last_hud.get(&char_id) != Some(&snapshot);
                    let last_ms = group.last_hud_ms.get(&char_id).copied().unwrap_or(0);
                    changed && now.saturating_sub(last_ms) >= PARTY_HUD_UPDATE_INTERVAL_MS
                }
                None => false,
            };
            if !should_send {
                continue;
            }
            let pkt = encode_party_small_window_update(
                row[0], &name, row[1], row[2], row[3], row[4], row[5], row[6], row[7], row[8],
            );
            if let Some(group) = state.sim.parties.groups.get_mut(&group_id) {
                group.last_hud.insert(char_id, snapshot);
                group.last_hud_ms.insert(char_id, now);
            }
            for &other in &members {
                if other != char_id {
                    send_to_char(state, other, &pkt, outbound);
                }
            }
        }
        let (moved, force) = match state.sim.parties.groups.get(&group_id) {
            Some(group) => {
                let force = now.saturating_sub(group.last_pos_ms) >= PARTY_POSITION_FORCED_INTERVAL_MS;
                let moved = group.roster.members().iter().any(|&char_id| {
                    let Some(snap) = state.hot_world.get_entity(char_id as u32) else {
                        return false;
                    };
                    match group.last_pos.get(&char_id) {
                        Some(&(px, py, pz)) => {
                            let dx = f64::from(snap.x - px);
                            let dy = f64::from(snap.y - py);
                            let dz = f64::from(snap.z - pz);
                            (dx * dx + dy * dy + dz * dz)
                                >= PARTY_POSITION_UPDATE_DISTANCE * PARTY_POSITION_UPDATE_DISTANCE
                        }
                        None => true,
                    }
                });
                (moved, force)
            }
            None => (false, false),
        };
        if moved || force {
            send_positions(state, group_id, outbound);
        }
        // Keep hot bot companions following their human leader and ask the player
        // in party chat to handle town supply/unload runs (never abandoning the party).
        let (leader_id, leader_pos, dt_ms) = match state.sim.parties.groups.get_mut(&group_id) {
            Some(group) => {
                let lid = group.roster.leader();
                let pos = u32::try_from(lid)
                    .ok()
                    .and_then(|eid| state.hot_world.get_entity(eid))
                    .map(|s| (s.x, s.y, s.z));
                let prev = group.last_companion_tick_ms;
                let dt = if prev == 0 {
                    100
                } else {
                    now.saturating_sub(prev).min(1_000)
                };
                group.last_companion_tick_ms = now;
                (lid, pos, dt)
            }
            None => continue,
        };
        if let Some((lx, ly, lz)) = leader_pos {
            const COMPANION_RUN_SPEED_UPS: f64 = 160.0;
            let max_step = COMPANION_RUN_SPEED_UPS * (dt_ms as f64 / 1_000.0);
            let epoch_now = state.epoch_now_ms();
            let mut errand_prompts: Vec<(i64, String)> = Vec::new();
            for &char_id in &members {
                if char_id == leader_id || state.char_to_conn.contains_key(&char_id) {
                    continue;
                }
                let Some(outcome) = super::bots::tick_party_companion_follow(
                    &mut state.sim.living,
                    &mut state.geodata,
                    char_id,
                    epoch_now,
                    dt_ms,
                    lx,
                    ly,
                    lz,
                    max_step,
                ) else {
                    continue;
                };
                let (bot_name, prompt_errand, moved_to) =
                    (outcome.bot_name, outcome.prompt_errand, outcome.moved_to);
                if let (Some((bx, by, bz)), Ok(entity)) = (moved_to, u32::try_from(char_id)) {
                    let _ = state.hot_world.set_position(entity, bx as f32, by as f32, bz);
                    state.aoi_grid.upsert(entity, f64::from(bx), f64::from(by));
                }
                if prompt_errand {
                    errand_prompts.push((char_id, bot_name));
                }
            }
            for (bot_id, bot_name) in errand_prompts {
                let pkt = encode_speak(
                    bot_id as i32,
                    CHAT_PARTY,
                    &bot_name,
                    "Could you handle a town supply/unload run? I'll hold my spot in the party.",
                );
                for &other in &members {
                    if state.char_to_conn.contains_key(&other) {
                        send_to_char(state, other, &pkt, outbound);
                    }
                }
            }
        }
    }
}

impl GameRuntime {
    /// Handles `RequestJoinParty` (`0x29`): invite an online player or, when no
    /// player name matches, keep the C4 bot-refusal feedback (`JoinParty(0)` +
    /// whisper). Only a party leader may invite while in a party; a solo
    /// requestor starts a new party when the invite is accepted.
    pub(super) fn on_ask_for_team_up(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        name: &str,
        distribution: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((requester_char, requester_name, party_id)) = state.sessions.get(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            Some((actor.char_id, actor.name.clone(), s.party_id))
        }) else {
            return;
        };
        let now = now_ms(state);
        // Reject while another party/trade transaction is still pending
        // (C4 WAITING_FOR_REPLY).
        if state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| has_pending_transaction(s, now))
        {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        let target_name = name.trim();
        if target_name.is_empty() {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        // Resolve an online player target by name.
        let target_conn = state.sessions.iter().find_map(|(&cid, s)| {
            if cid != conn_id
                && s.phase == ConnPhase::InWorld
                && s.actor
                    .as_ref()
                    .is_some_and(|a| a.name.eq_ignore_ascii_case(target_name))
            {
                Some(cid)
            } else {
                None
            }
        });
        let Some(target_conn) = target_conn else {
            // Visible hot bot: accept when eligible, otherwise decline with C4 whisper feedback.
            if let Some(bot_id) = super::bots::find_known_bot_by_name(state, conn_id, target_name) {
                let (party_size, is_leader, stale_party, effective_distribution) = match party_id {
                    Some(pid) => match state.sim.parties.groups.get(&pid) {
                        Some(group) => (
                            group.roster.len(),
                            group.roster.is_leader(requester_char),
                            false,
                            group.roster.distribution(),
                        ),
                        None => (0, false, true, distribution.clamp(0, 4)),
                    },
                    None => (0, false, false, distribution.clamp(0, 4)),
                };
                if stale_party {
                    clear_session_party_state(state, conn_id);
                    send_action_failed(state, conn_id, outbound);
                    return;
                }
                let (invite_ok, _, _) = evaluate_party_invite(
                    party_size,
                    party_id.is_some(),
                    is_leader,
                    true,
                    false,
                    state.sim.parties.group_for_char(bot_id).is_some(),
                    false,
                );
                let eligible = if !invite_ok {
                    Err("I can't join a party right now.")
                } else {
                    super::bots::check_bot_party_eligible(state, conn_id, bot_id)
                };
                match eligible {
                    Ok((bot_name, _bot_level, _bot_class)) => {
                        let (group_id, created_new) = match party_id {
                            Some(pid) if state.sim.parties.groups.contains_key(&pid) => (pid, false),
                            _ => {
                                state.sim.parties.next_id =
                                    state.sim.parties.next_id.wrapping_add(1).max(1);
                                let pid = state.sim.parties.next_id;
                                let Ok(roster) =
                                    PartyRoster::new(requester_char, effective_distribution)
                                else {
                                    send_action_failed(state, conn_id, outbound);
                                    return;
                                };
                                let mut names = HashMap::new();
                                names.insert(requester_char, requester_name.clone());
                                state.sim.parties.groups.insert(
                                    pid,
                                    PartyGroup {
                                        roster,
                                        names,
                                        loot_cursor: 0,
                                        last_hud: HashMap::new(),
                                        last_hud_ms: HashMap::new(),
                                        last_pos: HashMap::new(),
                                        last_pos_ms: 0,
                                        last_companion_tick_ms: 0,
                                    },
                                );
                                if let Some(s) = state.sessions.get_mut(&conn_id) {
                                    s.party_id = Some(pid);
                                }
                                (pid, true)
                            }
                        };
                        let added = state
                            .sim
                            .parties
                            .groups
                            .get_mut(&group_id)
                            .is_some_and(|g| {
                                let ok = g.roster.add_member(bot_id).is_ok();
                                if ok {
                                    g.names.insert(bot_id, bot_name.clone());
                                }
                                ok
                            });
                        if !added && created_new {
                            state.sim.parties.groups.remove(&group_id);
                            clear_session_party_state(state, conn_id);
                        }
                        if added {
                            let epoch_now = state.epoch_now_ms();
                            super::bots::activate_party_companion(&mut state.sim.living, bot_id, epoch_now);
                            send_join_packets(state, group_id, bot_id, outbound);
                            let ok_pkt = encode_join_party(1);
                            queue_send(&mut state.sessions, conn_id, &ok_pkt, outbound);
                            let tell = encode_speak(
                                bot_id as i32,
                                CHAT_TELL,
                                &format!("->{requester_name}"),
                                "Ready when you are!",
                            );
                            queue_send(&mut state.sessions, conn_id, &tell, outbound);
                            return;
                        }
                    }
                    Err(reason) => {
                        let decline = encode_join_party(0);
                        queue_send(&mut state.sessions, conn_id, &decline, outbound);
                        let tell = encode_speak(
                            bot_id as i32,
                            CHAT_TELL,
                            &format!("->{requester_name}"),
                            reason,
                        );
                        queue_send(&mut state.sessions, conn_id, &tell, outbound);
                        return;
                    }
                }
            }
            if super::bots::on_bot_ask_for_team_up(state, conn_id, target_name, outbound) {
                return;
            }
            send_action_failed(state, conn_id, outbound);
            return;
        };
        let Some((target_char, _target_name, target_party, target_pending, target_blocked)) =
            state.sessions.get(&target_conn).and_then(|s| {
                let actor = s.actor.as_ref()?;
                let pending = has_pending_transaction(s, now);
                let blocked = super::interaction::is_blocked_from(s, requester_char);
                Some((actor.char_id, actor.name.clone(), s.party_id, pending, blocked))
            })
        else {
            send_action_failed(state, conn_id, outbound);
            return;
        };
        if target_blocked {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        let (party_size, is_leader, stale_party, effective_distribution) = match party_id {
            Some(pid) => match state.sim.parties.groups.get(&pid) {
                Some(group) => (
                    group.roster.len(),
                    group.roster.is_leader(requester_char),
                    false,
                    group.roster.distribution(),
                ),
                None => (0, false, true, distribution.clamp(0, 4)),
            },
            None => (0, false, false, distribution.clamp(0, 4)),
        };
        if stale_party {
            clear_session_party_state(state, conn_id);
            send_action_failed(state, conn_id, outbound);
            return;
        }
        let (invite_ok, _, _) = evaluate_party_invite(
            party_size,
            party_id.is_some(),
            is_leader,
            true,
            target_char == requester_char,
            target_party.is_some(),
            target_pending,
        );
        if !invite_ok {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        let invite = PendingPartyInvite {
            requestor_char_id: requester_char,
            target_char_id: target_char,
            distribution: effective_distribution,
            expires_ms: now.saturating_add(PARTY_INVITE_TIMEOUT_MS),
        };
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.outgoing_party_invite = Some(invite);
        }
        if let Some(session) = state.sessions.get_mut(&target_conn) {
            session.pending_party_invite = Some(invite);
        }
        let pkt = encode_ask_for_team_up(&requester_name, effective_distribution);
        queue_send(&mut state.sessions, target_conn, &pkt, outbound);
    }

    /// Handles `RequestAnswerJoinParty` (`0x2a`): accept creates/extends the
    /// party and sends `JoinParty(1)` plus the C4 window/position packets to the
    /// requestor; decline forwards `JoinParty(0)` so the inviter's client closes
    /// the waiting state.
    pub(super) fn on_answer_for_team_up(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        answer: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let now = now_ms(state);
        let (responder_char, responder_name, pending) = {
            let Some(session) = state.sessions.get(&conn_id) else {
                return;
            };
            if session.phase != ConnPhase::InWorld {
                return;
            }
            let Some(actor) = session.actor.as_ref() else {
                return;
            };
            (actor.char_id, actor.name.clone(), session.pending_party_invite)
        };
        let Some(pending) = pending else {
            send_action_failed(state, conn_id, outbound);
            return;
        };
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.pending_party_invite = None;
        }
        // Clear both sides' pending state.
        if let Some(requester_conn) = state.char_to_conn.get(&pending.requestor_char_id).copied() {
            if let Some(session) = state.sessions.get_mut(&requester_conn) {
                session.outgoing_party_invite = None;
            }
        }
        let requester_conn = state.char_to_conn.get(&pending.requestor_char_id).copied();
        let Some(requester_conn) = requester_conn else {
            send_action_failed(state, conn_id, outbound);
            return;
        };
        if pending.target_char_id != responder_char || pending.expires_ms <= now {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        let requester_online = state.sessions.get(&requester_conn).is_some_and(|s| {
            s.phase == ConnPhase::InWorld
                && s.actor.as_ref().is_some_and(|a| a.char_id == pending.requestor_char_id)
        });
        if answer != 1 {
            let outcome = evaluate_party_decline(answer);
            debug_assert!(!outcome.roster_changed);
            if requester_online {
                let pkt = encode_join_party(outcome.response_to_requester);
                queue_send(&mut state.sessions, requester_conn, &pkt, outbound);
            }
            return;
        }
        if !requester_online {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        // Re-validate both parties after the invite round-trip via pure core.
        let requester_party = state.sessions.get(&requester_conn).and_then(|s| s.party_id);
        let responder_in_party = state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.party_id.is_some());
        let requester_char = pending.requestor_char_id;
        let pending_age_ms =
            PARTY_INVITE_TIMEOUT_MS.saturating_sub(pending.expires_ms.saturating_sub(now));
        let (req_leader, req_size, group_id_opt) = match requester_party {
            Some(pid) => match state.sim.parties.groups.get(&pid) {
                Some(group) => (
                    group.roster.is_leader(requester_char),
                    group.roster.len(),
                    Some(pid),
                ),
                None => {
                    clear_session_party_state(state, requester_conn);
                    (false, 0, None)
                }
            },
            None => (true, 1, None),
        };
        let (accepted, resp_code, _, _) = evaluate_party_accept(
            requester_online,
            req_leader,
            req_size,
            responder_in_party,
            pending_age_ms,
        );
        if !accepted {
            if requester_online {
                let fail = encode_join_party(resp_code);
                queue_send(&mut state.sessions, requester_conn, &fail, outbound);
            }
            send_action_failed(state, conn_id, outbound);
            return;
        }
        let group_id = match group_id_opt {
            Some(pid) => {
                let valid = state
                    .sim
                    .parties
                    .groups
                    .get(&pid)
                    .is_some_and(|group| !group.roster.contains(responder_char));
                if !valid {
                    let fail = encode_join_party(0);
                    queue_send(&mut state.sessions, requester_conn, &fail, outbound);
                    send_action_failed(state, conn_id, outbound);
                    return;
                }
                pid
            }
            None => {
                // Create a new party led by the requestor with the invite's
                // distribution.
                let Some(requester_name) = state
                    .sessions
                    .get(&requester_conn)
                    .and_then(|s| s.actor.as_ref().map(|a| a.name.clone()))
                else {
                    send_action_failed(state, conn_id, outbound);
                    return;
                };
                state.sim.parties.next_id = state.sim.parties.next_id.wrapping_add(1).max(1);
                let pid = state.sim.parties.next_id;
                let Ok(roster) = PartyRoster::new(requester_char, pending.distribution) else {
                    send_action_failed(state, conn_id, outbound);
                    return;
                };
                let mut names = HashMap::new();
                names.insert(requester_char, requester_name);
                names.insert(responder_char, responder_name.clone());
                state.sim.parties.groups.insert(
                    pid,
                    PartyGroup {
                        roster,
                        names,
                        loot_cursor: 0,
                        last_hud: HashMap::new(),
                        last_hud_ms: HashMap::new(),
                        last_pos: HashMap::new(),
                        last_pos_ms: 0,
                        last_companion_tick_ms: 0,
                    },
                );
                if let Some(session) = state.sessions.get_mut(&requester_conn) {
                    session.party_id = Some(pid);
                }
                pid
            }
        };
        // Add the responder to the roster and record the display name.
        let added = state
            .sim
            .parties
            .groups
            .get_mut(&group_id)
            .is_some_and(|group| {
                let ok = group.roster.add_member(responder_char).is_ok();
                if ok {
                    group.names.insert(responder_char, responder_name.clone());
                }
                ok
            });
        if !added {
            // Newly-created groups cannot fail; existing full/duplicate groups do.
            if state.sim.parties.groups.get(&group_id).is_some_and(|g| g.roster.is_empty()) {
                state.sim.parties.groups.remove(&group_id);
            }
            let fail = encode_join_party(0);
            queue_send(&mut state.sessions, requester_conn, &fail, outbound);
            send_action_failed(state, conn_id, outbound);
            return;
        }
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.party_id = Some(group_id);
            session.pending_party_invite = None;
        }
        send_join_packets(state, group_id, responder_char, outbound);
        // C4 sends JoinParty(_response) to the requestor after the join.
        let ok = encode_join_party(1);
        queue_send(&mut state.sessions, requester_conn, &ok, outbound);
    }

    /// Handles `RequestWithDrawalParty` (`0x2b`): the requesting member leaves
    /// the party (leader leave transfers leadership or ends the party).
    pub(super) fn on_dismiss_party(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, party_id)) = state.sessions.get(&conn_id).and_then(|s| {
            (s.phase == ConnPhase::InWorld).then_some(())?;
            Some((s.actor.as_ref()?.char_id, s.party_id?))
        }) else {
            send_action_failed(state, conn_id, outbound);
            return;
        };
        if !state.sim.parties.groups.contains_key(&party_id) {
            clear_session_party_state(state, conn_id);
            send_action_failed(state, conn_id, outbound);
            return;
        }
        remove_member_from_party(
            state,
            party_id,
            char_id,
            PartyRemovalReason::Left,
            outbound,
        );
    }

    /// Handles `RequestDismissParty` (`0x2d`): the party leader disbands the
    /// whole party; every member's window closes.
    pub(super) fn on_request_dismiss_party(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, party_id)) = state.sessions.get(&conn_id).and_then(|s| {
            (s.phase == ConnPhase::InWorld).then_some(())?;
            Some((s.actor.as_ref()?.char_id, s.party_id?))
        }) else {
            send_action_failed(state, conn_id, outbound);
            return;
        };
        let dismissed_members = state
            .sim
            .parties
            .groups
            .get_mut(&party_id)
            .map(|group| group.roster.dismiss(char_id));
        match dismissed_members {
            Some(DismissOutcome::Disbanded { members }) => {
                state.sim.parties.groups.remove(&party_id);
                disband_party_members(state, party_id, &members, outbound);
            }
            _ => send_action_failed(state, conn_id, outbound),
        }
    }

    /// Handles `RequestOustPartyMember` (`0x2c`): only the leader may oust
    /// another member by name.
    pub(super) fn on_oust_party_member(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        name: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, party_id)) = state.sessions.get(&conn_id).and_then(|s| {
            (s.phase == ConnPhase::InWorld).then_some(())?;
            Some((s.actor.as_ref()?.char_id, s.party_id?))
        }) else {
            send_action_failed(state, conn_id, outbound);
            return;
        };
        let target_name = name.trim();
        let target = state.sim.parties.groups.get(&party_id).and_then(|group| {
            if !group.roster.is_leader(char_id) {
                return None;
            }
            if target_name.is_empty() {
                return None;
            }
            group.names.iter().find_map(|(&member, member_name)| {
                (member != char_id && member_name.eq_ignore_ascii_case(target_name)).then_some(member)
            })
        });
        let Some(target) = target else {
            send_action_failed(state, conn_id, outbound);
            return;
        };
        remove_member_from_party(
            state,
            party_id,
            target,
            PartyRemovalReason::Expelled,
            outbound,
        );
    }

    /// Handles `ChangePartyLeader` (`0xee`): only the current party leader may
    /// transfer leadership to another current member.
    pub(super) fn on_change_party_leader(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        name: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, party_id)) = state.sessions.get(&conn_id).and_then(|s| {
            (s.phase == ConnPhase::InWorld).then_some(())?;
            Some((s.actor.as_ref()?.char_id, s.party_id?))
        }) else {
            send_action_failed(state, conn_id, outbound);
            return;
        };
        let target_name = name.trim();
        let new_leader = state.sim.parties.groups.get_mut(&party_id).and_then(|group| {
            if target_name.is_empty() {
                return None;
            }
            let target = group.names.iter().find_map(|(&member, member_name)| {
                (member != char_id
                    && state.char_to_conn.contains_key(&member)
                    && member_name.eq_ignore_ascii_case(target_name))
                .then_some(member)
            })?;
            let new_id = group.roster.change_leader(char_id, target).ok()?;
            let new_name = group.names.get(&new_id).cloned().unwrap_or_default();
            let members = group.roster.members().to_vec();
            Some((new_id, new_name, members))
        });
        let Some((new_leader, new_leader_name, members)) = new_leader else {
            send_action_failed(state, conn_id, outbound);
            return;
        };
        clear_pending_invites_for_char(state, char_id);
        let _ = state
            .sim
            .parties
            .propagate_party_leader_to_cc(party_id, new_leader);
        refresh_all_windows(state, party_id, outbound);
        if !new_leader_name.is_empty() {
            let pkt = encode_console_text(
                SYSMSG_BECAME_PARTY_LEADER,
                &[ConsoleParam::Text(&new_leader_name)],
            );
            for member in members {
                send_to_char(state, member, &pkt, outbound);
            }
        }
    }
}

#[cfg(test)]
mod command_channel_tests {
    use super::*;

    fn mk_party(reg: &mut PartyRegistry, ids: &[i64]) -> u64 {
        let names: Vec<String> = ids.iter().map(|id| format!("headless-char-{id}")).collect();
        let members: Vec<(i64, &str)> = ids
            .iter()
            .zip(names.iter())
            .map(|(&id, name)| (id, name.as_str()))
            .collect();
        reg.insert_test_party(ids[0], 0, &members);
        reg.group_for_char(ids[0]).unwrap().0
    }

    #[test]
    fn command_channel_invariants_create_join_leader_prop_nonhostile_reward_and_oust() {
        let mut reg = PartyRegistry::default();
        let p1 = mk_party(&mut reg, &[1, 2, 3]);
        let p2 = mk_party(&mut reg, &[10, 11]);
        let p3 = mk_party(&mut reg, &[20, 21]);
        let _solo = 99;

        // Negative control: clan level 4 cannot create command channel.
        assert_eq!(reg.create_command_channel(1, true, 4), Err("cannot_create_cc"));
        // Negative control: non-clan-leader cannot create command channel.
        assert_eq!(reg.create_command_channel(1, false, 5), Err("cannot_create_cc"));

        // Positive control: clan leader level 5 party leader opens command channel.
        let cc_id = reg.create_command_channel(1, true, 5).expect("cc should open");
        assert!(!reg.command_channel_for_party(p1).unwrap().active);

        // Negative control: cannot add own party or non-leader.
        assert_eq!(reg.add_party_to_command_channel(1, 2), Err("add_party_refused"));
        assert_eq!(reg.add_party_to_command_channel(1, 11), Err("add_party_refused"));

        // Positive control: add p2 -> activates channel (2 parties).
        let (got_cc, count, active) = reg.add_party_to_command_channel(1, 10).unwrap();
        assert_eq!((got_cc, count, active), (cc_id, 2, true));
        assert!(reg.in_same_command_channel(1, 10));
        assert!(!reg.in_same_command_channel(1, 20));

        // Add p3 -> 3 parties.
        let (_, count3, active3) = reg.add_party_to_command_channel(1, 20).unwrap();
        assert_eq!((count3, active3), (3, true));

        // Leader propagation when leader of leader party changes.
        assert_eq!(reg.propagate_party_leader_to_cc(p1, 2), Some(cc_id));
        assert_eq!(reg.command_channel_for_party(p1).unwrap().leader_char_id, 2);

        // Non-channel-leader cannot oust.
        assert_eq!(reg.oust_party_from_command_channel(10, p3), Err("not_channel_leader"));

        // Channel leader ousts p3 (2 parties left -> remains active).
        assert_eq!(reg.oust_party_from_command_channel(2, p3), Ok((cc_id, false, vec![p3])));
        assert!(!reg.in_same_command_channel(2, 20));

        // Ousting p2 drops below minimum (2) -> disbands entire channel.
        assert_eq!(reg.oust_party_from_command_channel(2, p2), Ok((cc_id, true, vec![p1, p2])));
        assert!(reg.command_channel_for_party(p1).is_none());

        // Reward scope excludes other CC parties.
        let (scoped, cc_included, unchanged) =
            l2_party_core::command_channel::cc_reward_scope(reg.members_of(p1).unwrap());
        assert_eq!(scoped, vec![1, 2, 3]);
        assert!(!cc_included && unchanged);
    }

    #[test]
    fn command_channel_consent_chat_nonhostile_and_leader_removal_propagation() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("cc_consent");
        let mut state = runtime.state.lock().unwrap();
        let c1 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 1, "headless-account-1", "HeadlessCcA1", 50,
        );
        let c2 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 2, "headless-account-2", "HeadlessCcA2", 50,
        );
        let c3 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 3, "headless-account-3", "HeadlessCcA3", 50,
        );
        let c10 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 10, "headless-account-10", "HeadlessCcB1", 50,
        );
        let c11 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 11, "headless-account-11", "HeadlessCcB2", 50,
        );
        let clan_id = {
            let mut st = runtime.store.lock().unwrap();
            let c = st.create_clan("CcLeaderClan", c1).unwrap();
            st.set_clan_level(c.id, 5).unwrap();
            c.id
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = clan_id;

        state.sim.parties.insert_test_party(
            c1,
            0,
            &[(c1, "HeadlessCcA1"), (c2, "HeadlessCcA2"), (c3, "HeadlessCcA3")],
        );
        let p1 = state.sim.parties.group_for_char(c1).unwrap().0;
        state.sim.parties.insert_test_party(
            c10,
            0,
            &[(c10, "HeadlessCcB1"), (c11, "HeadlessCcB2")],
        );
        let p2 = state.sim.parties.group_for_char(c10).unwrap().0;
        for cid in [1u64, 2, 3] {
            state.sessions.get_mut(&cid).unwrap().party_id = Some(p1);
        }
        for cid in [10u64, 11] {
            state.sessions.get_mut(&cid).unwrap().party_id = Some(p2);
        }

        let mut out = Vec::new();
        runtime.on_command_channel_command(&mut state, 1, "create", &mut out);
        assert!(state.sim.parties.command_channel_for_char(c1).is_some());
        assert!(!state.sim.parties.command_channel_for_char(c1).unwrap().active);
        // Inactive 1-party command channel must reject CC chat until a 2nd party joins.
        out.clear();
        assert!(!relay_command_channel_speak(&mut state, 1, "HeadlessCcA1", "Too early", &mut out));
        assert!(out.is_empty());

        // Invite requires consent: target is NOT forced into CC before .cc accept.
        out.clear();
        runtime.on_command_channel_command(&mut state, 1, "invite HeadlessCcB1", &mut out);
        assert!(state.sessions[&10].pending_cc_invite.is_some());
        assert!(state.sim.parties.command_channel_for_char(c10).is_none());

        // Decline clears pending invite without joining.
        runtime.on_command_channel_command(&mut state, 10, "decline", &mut out);
        assert!(state.sessions[&10].pending_cc_invite.is_none());
        assert!(state.sim.parties.command_channel_for_char(c10).is_none());

        // Re-invite + accept joins and activates channel.
        runtime.on_command_channel_command(&mut state, 1, "invite HeadlessCcB1", &mut out);
        runtime.on_command_channel_command(&mut state, 10, "accept", &mut out);
        assert!(state.sim.parties.command_channel_for_char(c10).is_some());
        assert!(state.sim.parties.command_channel_for_char(c1).unwrap().active);

        // Same-CC attack refused; command channel chat delivered to both parties.
        out.clear();
        assert!(super::super::pvp::refuse_same_cc_attack(&mut state, 1, c1, c10, &mut out));
        assert!(out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(1, _))));
        out.clear();
        assert!(relay_command_channel_speak(&mut state, 1, "HeadlessCcA1", "Pull!", &mut out));
        assert!(out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(10, _))));
        assert!(out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(11, _))));

        // Leader leaving leader party propagates CC leadership to c2.
        out.clear();
        assert!(!remove_member_from_party(&mut state, p1, c1, PartyRemovalReason::Left, &mut out));
        assert_eq!(state.sim.parties.command_channel_for_party(p1).unwrap().leader_char_id, c2);
    }

    #[test]
    fn d5_party_accept_revalidates_responder_in_party_and_expired_invite() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("d5_party_accept");
        let mut state = runtime.state.lock().unwrap();
        let c1 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 1, "headless-account-1", "HeadlessInv1", 50,
        );
        let c2 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 2, "headless-account-2", "HeadlessInv2", 50,
        );
        let c3 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 3, "headless-account-3", "HeadlessInv3", 50,
        );
        let mut out = Vec::new();

        // Positive control: valid invite + accept creates a 2-member party.
        runtime.on_ask_for_team_up(&mut state, 1, "HeadlessInv2", 0, &mut out);
        assert!(state.sessions[&2].pending_party_invite.is_some());
        out.clear();
        runtime.on_answer_for_team_up(&mut state, 2, 1, &mut out);
        assert!(state.sessions[&1].party_id.is_some());
        assert_eq!(state.sessions[&1].party_id, state.sessions[&2].party_id);

        // Negative control: if responder joined another party before accepting,
        // accept fails cleanly and does not steal the responder.
        let pid1 = state.sessions[&1].party_id.unwrap();
        let now = now_ms(&state);
        let invite = PendingPartyInvite {
            requestor_char_id: c1,
            target_char_id: c3,
            distribution: 0,
            expires_ms: now.saturating_add(PARTY_INVITE_TIMEOUT_MS),
        };
        state.sessions.get_mut(&1).unwrap().outgoing_party_invite = Some(invite);
        state.sessions.get_mut(&3).unwrap().pending_party_invite = Some(invite);
        state.sim.parties.insert_test_party(c3, 0, &[(c3, "HeadlessInv3")]);
        let other_pid = state.sim.parties.group_for_char(c3).unwrap().0;
        state.sessions.get_mut(&3).unwrap().party_id = Some(other_pid);
        out.clear();
        runtime.on_answer_for_team_up(&mut state, 3, 1, &mut out);
        assert_eq!(state.sessions[&3].party_id, Some(other_pid));
        assert_eq!(state.sim.parties.groups[&pid1].roster.len(), 2);

        // Negative control 2: expired invite is rejected with ActionFailed.
        let c4 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 4, "headless-account-4", "HeadlessInv4", 50,
        );
        let expired_invite = PendingPartyInvite {
            requestor_char_id: c1,
            target_char_id: c4,
            distribution: 0,
            expires_ms: now.saturating_sub(1),
        };
        state.sessions.get_mut(&1).unwrap().outgoing_party_invite = Some(expired_invite);
        state.sessions.get_mut(&4).unwrap().pending_party_invite = Some(expired_invite);
        out.clear();
        runtime.on_answer_for_team_up(&mut state, 4, 1, &mut out);
        assert!(state.sessions[&4].party_id.is_none());
        assert_eq!(state.sim.parties.groups[&pid1].roster.len(), 2);
        let _ = c2;
    }

    #[test]
    fn d5_two_member_leave_and_oust_clear_removed_party_id_for_reinvite() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("d5_disband_clear");
        let mut state = runtime.state.lock().unwrap();
        let _c1 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 1, "headless-account-1", "HeadlessDis1", 50,
        );
        let _c2 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 2, "headless-account-2", "HeadlessDis2", 50,
        );
        let mut out = Vec::new();

        runtime.on_ask_for_team_up(&mut state, 1, "HeadlessDis2", 0, &mut out);
        runtime.on_answer_for_team_up(&mut state, 2, 1, &mut out);
        assert!(state.sessions.get(&1).unwrap().party_id.is_some());
        assert!(state.sessions.get(&2).unwrap().party_id.is_some());

        // Non-leader leaves 2-member party -> both sessions cleared -> immediate re-invite succeeds.
        runtime.on_dismiss_party(&mut state, 2, &mut out);
        assert!(state.sessions.get(&1).unwrap().party_id.is_none());
        assert!(state.sessions.get(&2).unwrap().party_id.is_none());
        assert!(state.sim.parties.groups.is_empty());

        out.clear();
        runtime.on_ask_for_team_up(&mut state, 1, "HeadlessDis2", 3, &mut out);
        assert!(
            out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(2, frame) if frame.len() >= 3 && frame[2] == 0x39)),
            "re-invite after 2-member leave must emit AskForTeamUp (0x39)"
        );
        runtime.on_answer_for_team_up(&mut state, 2, 1, &mut out);
        assert!(state.sessions.get(&1).unwrap().party_id.is_some());
        assert!(state.sessions.get(&2).unwrap().party_id.is_some());

        // Leader ousts last member -> both sessions cleared.
        runtime.on_oust_party_member(&mut state, 1, "HeadlessDis2", &mut out);
        assert!(state.sessions.get(&1).unwrap().party_id.is_none());
        assert!(state.sessions.get(&2).unwrap().party_id.is_none());
        assert!(state.sim.parties.groups.is_empty());
    }

    #[test]
    fn d5_change_party_leader_enforces_leader_and_member_guards() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("d5_change_leader");
        let mut state = runtime.state.lock().unwrap();
        let c1 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 1, "headless-account-1", "HeadlessLead1", 50,
        );
        let c2 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 2, "headless-account-2", "HeadlessLead2", 50,
        );
        let _c3 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 3, "headless-account-3", "HeadlessLead3", 50,
        );
        state.sim.parties.insert_test_party(
            c1,
            0,
            &[(c1, "HeadlessLead1"), (c2, "HeadlessLead2")],
        );
        let pid = state.sim.parties.group_for_char(c1).unwrap().0;
        state.sessions.get_mut(&1).unwrap().party_id = Some(pid);
        state.sessions.get_mut(&2).unwrap().party_id = Some(pid);
        let mut out = Vec::new();

        // Negative control: non-leader cannot transfer leadership.
        runtime.on_change_party_leader(&mut state, 2, "HeadlessLead1", &mut out);
        assert_eq!(state.sim.parties.groups[&pid].roster.leader(), c1);

        // Negative control: core change_leader rejects self-transfer.
        assert_eq!(
            state.sim.parties.groups.get_mut(&pid).unwrap().roster.change_leader(c1, c1),
            Err("same_leader")
        );

        // Negative control: leader cannot transfer leadership to non-member.
        out.clear();
        runtime.on_change_party_leader(&mut state, 1, "HeadlessLead3", &mut out);
        assert_eq!(state.sim.parties.groups[&pid].roster.leader(), c1);

        // Positive control: leader transfers leadership to member c2, refreshes windows, and emits SysMsg 1384.
        out.clear();
        runtime.on_change_party_leader(&mut state, 1, "HeadlessLead2", &mut out);
        assert_eq!(state.sim.parties.groups[&pid].roster.leader(), c2);
        assert!(out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(1, _))));
        assert!(out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(2, _))));
        let sysmsg_ids = |cmds: &[OutboundCmd], conn: u64| -> Vec<i32> {
            cmds.iter()
                .filter_map(|c| match c {
                    OutboundCmd::Send(cid, frame) if *cid == conn && frame.len() >= 7 && frame[2] == 0x64 => {
                        Some(i32::from_le_bytes([frame[3], frame[4], frame[5], frame[6]]))
                    }
                    _ => None,
                })
                .collect()
        };
        assert!(sysmsg_ids(&out, 1).contains(&SYSMSG_BECAME_PARTY_LEADER));
        assert!(sysmsg_ids(&out, 2).contains(&SYSMSG_BECAME_PARTY_LEADER));

        // 3-member SysMsg coverage: 107 join, 201 expel, 108 leave, and 1384 on leader leave promotion.
        let c3 = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 4, "headless-account-4", "HeadlessLead4", 50,
        );
        let now = now_ms(&state);
        let inv = PendingPartyInvite {
            requestor_char_id: c2,
            target_char_id: c3,
            distribution: 0,
            expires_ms: now.saturating_add(PARTY_INVITE_TIMEOUT_MS),
        };
        state.sessions.get_mut(&2).unwrap().outgoing_party_invite = Some(inv);
        state.sessions.get_mut(&4).unwrap().pending_party_invite = Some(inv);
        out.clear();
        runtime.on_answer_for_team_up(&mut state, 4, 1, &mut out);
        assert!(sysmsg_ids(&out, 1).contains(&SYSMSG_JOINED_PARTY));
        assert!(sysmsg_ids(&out, 2).contains(&SYSMSG_JOINED_PARTY));

        out.clear();
        runtime.on_oust_party_member(&mut state, 2, "HeadlessLead4", &mut out);
        assert!(sysmsg_ids(&out, 1).contains(&SYSMSG_EXPELLED_FROM_PARTY));
        assert!(sysmsg_ids(&out, 2).contains(&SYSMSG_EXPELLED_FROM_PARTY));

        // Re-add c3, then leader c2 leaves voluntarily -> c1 gets 108 + 1384, c3 gets 108 + 1384.
        let inv2 = PendingPartyInvite {
            requestor_char_id: c2,
            target_char_id: c3,
            distribution: 0,
            expires_ms: now_ms(&state).saturating_add(PARTY_INVITE_TIMEOUT_MS),
        };
        state.sessions.get_mut(&2).unwrap().outgoing_party_invite = Some(inv2);
        state.sessions.get_mut(&4).unwrap().pending_party_invite = Some(inv2);
        runtime.on_answer_for_team_up(&mut state, 4, 1, &mut out);
        out.clear();
        runtime.on_dismiss_party(&mut state, 2, &mut out);
        assert!(sysmsg_ids(&out, 1).contains(&SYSMSG_LEFT_PARTY));
        assert!(sysmsg_ids(&out, 1).contains(&SYSMSG_BECAME_PARTY_LEADER));
        assert!(sysmsg_ids(&out, 4).contains(&SYSMSG_LEFT_PARTY));
        assert!(sysmsg_ids(&out, 4).contains(&SYSMSG_BECAME_PARTY_LEADER));
        assert_eq!(state.sim.parties.groups[&pid].roster.leader(), c1);

        // Voluntary leave from 2-member party disbands and still sends 108 to remaining member.
        out.clear();
        runtime.on_dismiss_party(&mut state, 4, &mut out);
        assert!(sysmsg_ids(&out, 1).contains(&SYSMSG_LEFT_PARTY));
        assert!(!state.sim.parties.groups.contains_key(&pid));

        // Forced position cadence stays at 12.5s (no emit at 6s, emit at 12.5s).
        let c_a = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 10, "headless-account-10", "HeadlessPosA", 50,
        );
        let c_b = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 11, "headless-account-11", "HeadlessPosB", 50,
        );
        state.sim.parties.insert_test_party(c_a, 0, &[(c_a, "HeadlessPosA"), (c_b, "HeadlessPosB")]);
        let pos_pid = state.sim.parties.group_for_char(c_a).unwrap().0;
        let t0 = now_ms(&state);
        out.clear();
        tick_party(&mut state, t0, &mut out);
        let pos_t0 = state.sim.parties.groups[&pos_pid].last_pos_ms;
        assert!(pos_t0 >= t0);
        out.clear();
        tick_party(&mut state, pos_t0 + 6_000, &mut out);
        let has_0xa7 = |cmds: &[OutboundCmd]| {
            cmds.iter().any(|c| matches!(c, OutboundCmd::Send(10, f) if f.len() >= 3 && f[2] == 0xa7))
        };
        assert!(!has_0xa7(&out), "must not emit stationary 0xa7 at 6s");
        out.clear();
        tick_party(&mut state, pos_t0 + 12_500, &mut out);
        assert!(has_0xa7(&out), "must emit stationary 0xa7 at 12.5s");
    }

    #[cfg(feature = "bots")]
    #[test]
    fn bot_companion_joins_player_party_prompts_town_run_and_trades() {
        let (_dir, runtime) = super::super::clan::tests::setup_clan_runtime("bot-companion");
        let mut state = runtime.state.lock().unwrap();
        let leader = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 1, "headless-account-1", "HeadlessLead1", 30,
        );
        let bot_id = {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account("headless_2", "pw").unwrap();
            let bch = st
                .create_character(crate::persistence::NewCharacterSpec {
                    username: "headless_2".to_string(),
                    name: "HeadlessComp1".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 28,
                    hp: 300.0,
                    max_hp: 300.0,
                    mp: 120.0,
                    max_mp: 120.0,
                    cp: 120.0,
                    max_cp: 120.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            st.add_item(
                leader,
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
                leader,
                crate::persistence::AddItemSpec {
                    self_id: 1060,
                    name: "Lesser Healing Potion".to_string(),
                    amount: 3,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            bch.id
        };
        let mut bot = super::super::bots::bot_visibility::tests::make_test_bot(
            &runtime.world_data,
            0,
            20,
            0,
            0,
        );
        bot.id = bot_id;
        bot.name = "HeadlessComp1".to_string();
        bot.activity = "merchant".to_string();
        bot.merchant_title = Some("Shop".to_string());
        state.sim.living.add_bot(bot);
        let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: bot_id as u32,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_BOT,
            hp: 300.0,
            max_hp: 300.0,
            mp: 120.0,
            max_mp: 120.0,
            cp: 120.0,
            max_cp: 120.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 20.0,
            y: 0.0,
            z: 0.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: leader as u32,
            flags: FLAG_ALIVE,
            hp: 300.0,
            max_hp: 300.0,
            mp: 120.0,
            max_mp: 120.0,
            cp: 120.0,
            max_cp: 120.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.sessions.get_mut(&1).unwrap().known_bots.insert(bot_id);
        state.sessions.get_mut(&1).unwrap().known_actors.insert(bot_id);

        // Negative control: merchant bot declines party invite and refuses trade.
        let mut out = Vec::new();
        runtime.on_ask_for_team_up(&mut state, 1, "HeadlessComp1", 0, &mut out);
        assert!(state.sim.parties.group_for_char(leader).is_none());
        out.clear();
        runtime.on_trade_request(&mut state, 1, bot_id as i32, &mut out);
        assert!(state.sessions[&1].active_trade.is_none());

        // Positive control: hunting bot with stale pre-party movement state accepts party
        // invite, clears movement leg, and emits JoinParty(1) + window.
        let bidx = state.sim.living.by_id[&bot_id];
        {
            let b = &mut state.sim.living.bots[bidx];
            b.activity = "hunting".to_string();
            b.merchant_title = None;
            b.move_from = (20, 0, 0);
            b.move_started_ms = 1_000;
            b.move_ends_ms = 9_999_999_999_999;
            b.target_x = -9_999;
            b.target_y = -9_999;
        }
        out.clear();
        runtime.on_ask_for_team_up(&mut state, 1, "HeadlessComp1", 0, &mut out);
        let pid = state.sim.parties.group_for_char(leader).expect("party created").0;
        assert!(state.sim.parties.groups[&pid].roster.contains(bot_id));
        assert_eq!(state.sim.living.bots[bidx].move_ends_ms, 0);
        assert_eq!(state.sim.living.bots[bidx].target_x, 20);
        // Simulate player teleport far away + living_world tick + sync_visible_bots + tick_party:
        // companion must stay hot, remain in the party, never snap back to stale target, and
        // advance smoothly toward the leader.
        state.sim.living.initialized = true;
        let _ = state.hot_world.set_position(leader as u32, 10_000.0, 0.0, 0.0);
        let living_now = now_ms(&state) as i64;
        let sim_cfg = state.sim.config.clone();
        {
            let WorldSim {
                living,
                sieges,
                cleared_siege_registrations,
                ..
            } = &mut state.sim;
            living.tick_with_sieges(
                &runtime.world_data,
                &sim_cfg,
                &runtime.store,
                living_now,
                &[(leader, 10_000.0, 0.0)],
                sieges,
                cleared_siege_registrations,
                &[],
            );
        }
        assert_eq!(state.sim.living.bots[bidx].phase, "hot");
        assert_eq!(state.sim.living.bots[bidx].loc_x, 20);
        let mut sync_out = Vec::new();
        let sync_now = now_ms(&state);
        super::super::bots::sync_visible_bots(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            sync_now,
            2_500.0,
            &mut sync_out,
        );
        let ts_follow = now_ms(&state) + 500;
        let mut follow_out = Vec::new();
        tick_party(&mut state, ts_follow, &mut follow_out);
        assert!(
            state.sim.parties.groups[&pid].roster.contains(bot_id),
            "player teleport must not evict bot companion"
        );
        let stepped_x = state.sim.living.bots[bidx].loc_x;
        assert!(stepped_x > 20 && stepped_x <= 20 + 20, "companion must step smoothly toward leader, got x={stepped_x}");
        let snap = state.hot_world.get_entity(bot_id as u32).expect("companion remains in hot_world");
        assert_eq!(snap.x as i32, stepped_x);
        assert!(state.aoi_grid.query_radius(f64::from(stepped_x), 0.0, 32.0).contains(&(bot_id as u32)));
        // Move leader back beside companion for remaining assertions.
        let _ = state.hot_world.set_position(leader as u32, 0.0, 0.0, 0.0);
        let join_pkt = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(1, f) if f.len() >= 7 && f[2] == 0x3a => {
                    Some(i32::from_le_bytes([f[3], f[4], f[5], f[6]]))
                }
                _ => None,
            })
            .expect("JoinParty (0x3a) packet");
        assert_eq!(join_pkt, 1, "bot must accept with JoinParty(1)");
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x4f)));

        // Negative control: human leader cannot transfer leadership to a bot companion.
        out.clear();
        runtime.on_change_party_leader(&mut state, 1, "HeadlessComp1", &mut out);
        assert_eq!(state.sim.parties.groups[&pid].roster.leader(), leader);

        // Town-errand rule: player-party bot asks player via CHAT_PARTY instead of leaving.
        // Set a realistic epoch_origin_ms to prove activity_started_ms uses epoch_now_ms(), not monotonic `ts`.
        state.sim.epoch_origin_ms = 1_700_000_000_000;
        state.sim.living.bots[bidx].activity = "town".to_string();
        let epoch_before = state.epoch_now_ms();
        let ts = now_ms(&state) + 1_000;
        out.clear();
        tick_party(&mut state, ts, &mut out);
        assert_eq!(
            state.sim.living.bots[bidx].activity,
            "party_companion"
        );
        assert!(
            state.sim.living.bots[bidx].activity_started_ms >= epoch_before
                && state.sim.living.bots[bidx].activity_started_ms >= 1_700_000_000_000,
            "activity_started_ms must use Unix epoch ms (not monotonic ts={ts}), got {}",
            state.sim.living.bots[bidx].activity_started_ms
        );
        assert!(state.sim.parties.groups[&pid].roster.contains(bot_id));
        let saw_party_prompt = out.iter().any(|c| match c {
            OutboundCmd::Send(1, f) if f.len() >= 11 && f[2] == 0x4a => {
                let kind = i32::from_le_bytes([f[7], f[8], f[9], f[10]]);
                let body = String::from_utf16_lossy(
                    &f[11..]
                        .chunks_exact(2)
                        .map(|b| u16::from_le_bytes([b[0], b[1]]))
                        .collect::<Vec<_>>(),
                );
                kind == CHAT_PARTY && body.contains("town supply/unload")
            }
            _ => false,
        });
        assert!(saw_party_prompt, "expected CHAT_PARTY town-errand prompt");

        // Leader leaves -> human-empty party disbands and restores bot activity.
        out.clear();
        runtime.on_dismiss_party(&mut state, 1, &mut out);
        assert!(!state.sim.parties.groups.contains_key(&pid));
        assert_eq!(
            state.sim.living.bots[bidx].activity,
            "hunting"
        );

        // Player-to-bot trade survives tick_trades and settles both Adena AND weighted items.
        let (leader_adena_row, leader_pot_row) = {
            let st = runtime.store.lock().unwrap();
            let items = st.character_by_id(leader).unwrap().items;
            (
                items.iter().find(|i| i.self_id == 57).unwrap().id,
                items.iter().find(|i| i.self_id == 1060).unwrap().id,
            )
        };
        let bot_adena_before = state.sim.living.bots[bidx].adena;
        out.clear();
        runtime.on_trade_request(&mut state, 1, bot_id as i32, &mut out);
        assert!(state.sessions[&1].active_trade.is_some());
        // Regression guard: 32 Hz tick_trades must NOT cancel a live player-to-bot trade.
        let trade_ts = now_ms(&state);
        out.clear();
        super::super::trade::tick_trades(&mut state, trade_ts, &mut out);
        assert!(
            state.sessions[&1].active_trade.is_some(),
            "tick_trades must keep live player-to-bot trade open"
        );
        out.clear();
        runtime.on_add_trade_item(&mut state, 1, 0, leader_adena_row as i32, 200, &mut out);
        runtime.on_add_trade_item(&mut state, 1, 0, leader_pot_row as i32, 2, &mut out);
        assert_eq!(
            state.sessions[&1].active_trade.as_ref().unwrap().items.len(),
            2
        );
        out.clear();
        runtime.on_trade_done(&mut state, 1, 1, &mut out);
        assert!(state.sessions[&1].active_trade.is_none());
        assert_eq!(
            state.sim.living.bots[bidx].adena,
            bot_adena_before + 200
        );
        let st = runtime.store.lock().unwrap();
        let leader_items = st.character_by_id(leader).unwrap().items;
        let bot_items = st.character_by_id(bot_id).unwrap().items;
        let leader_after: i64 = leader_items.iter().filter(|i| i.self_id == 57).map(|i| i.amount).sum();
        let bot_after: i64 = bot_items.iter().filter(|i| i.self_id == 57).map(|i| i.amount).sum();
        let leader_pots: i64 = leader_items.iter().filter(|i| i.self_id == 1060).map(|i| i.amount).sum();
        let bot_pots: i64 = bot_items.iter().filter(|i| i.self_id == 1060).map(|i| i.amount).sum();
        assert_eq!(leader_after, 300);
        assert_eq!(bot_after, 200);
        assert_eq!(leader_pots, 1);
        assert_eq!(bot_pots, 2);
    }

    #[test]
    fn party_spelled_broadcasts_on_join_change_clear_and_stops_after_dismiss() {
        let (_dir, runtime) = super::super::clan::tests::setup_clan_runtime("party-spelled");
        let mut state = runtime.state.lock().unwrap();
        let a_id = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 1, "headless-account-1", "HeadlessSpelledA", 20,
        );
        let b_id = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 2, "headless-account-2", "HeadlessSpelledB", 20,
        );
        let now = now_ms(&state);
        let mut out = Vec::new();
        let mk_buff = |id: u32, lv: i32| super::super::effects::ActiveEffect {
            key: format!("buff_{id}"),
            id,
            level: lv,
            name: format!("Buff{id}"),
            kind: l2_hot_combat_core::EffectKind::Buff,
            category: "buff".to_string(),
            stack_family: None,
            stack_order: f64::from(lv),
            dispellable: true,
            toggle: false,
            stats: Vec::new(),
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: a_id as u32,
            expires_at_ms: Some(now + 60_000),
            sequence: u64::from(id),
        };
        let extract_spelled = |cmds: &[OutboundCmd], target_conn: u64| -> Vec<(i32, i32, i32)> {
            cmds.iter()
                .filter_map(|cmd| match cmd {
                    OutboundCmd::Send(cid, f) if *cid == target_conn && f.len() >= 15 && f[2] == 0xee => {
                        let summon = i32::from_le_bytes([f[3], f[4], f[5], f[6]]);
                        let oid = i32::from_le_bytes([f[7], f[8], f[9], f[10]]);
                        let cnt = i32::from_le_bytes([f[11], f[12], f[13], f[14]]);
                        Some((summon, oid, cnt))
                    }
                    _ => None,
                })
                .collect()
        };

        // Pre-buff Alpha before forming the party; Beta joins and must receive Alpha's PartySpelled (0xee).
        state.sessions.get_mut(&1).unwrap().effects.push(mk_buff(1040, 2));
        let pid = state
            .sim
            .parties
            .insert_test_party(a_id, 0, &[(a_id, "HeadlessSpelledA"), (b_id, "HeadlessSpelledB")]);
        state.sessions.get_mut(&1).unwrap().party_id = Some(pid);
        state.sessions.get_mut(&2).unwrap().party_id = Some(pid);
        send_join_packets(&mut state, pid, b_id, &mut out);
        assert!(
            extract_spelled(&out, 2).contains(&(0, a_id as i32, 1)),
            "joining member Beta must receive Alpha's existing buffs via PartySpelled (0xee)"
        );
        assert!(
            extract_spelled(&out, 1).is_empty(),
            "Alpha must not receive PartySpelled for itself or empty Beta"
        );

        // Effect change broadcasts to party mate only (never self).
        out.clear();
        state.sessions.get_mut(&1).unwrap().effects.push(mk_buff(1068, 3));
        broadcast_party_spelled_for_char(&mut state, a_id, now, &mut out);
        assert_eq!(extract_spelled(&out, 2), vec![(0, a_id as i32, 2)]);
        assert!(extract_spelled(&out, 1).is_empty());

        // Clearing all effects emits an empty PartySpelled (count=0) so mate's HUD clears icons.
        out.clear();
        state.sessions.get_mut(&1).unwrap().effects.clear();
        broadcast_party_spelled_for_char(&mut state, a_id, now, &mut out);
        assert_eq!(extract_spelled(&out, 2), vec![(0, a_id as i32, 0)]);

        // Dismiss stops all future PartySpelled broadcasts.
        remove_member_from_party(&mut state, pid, b_id, PartyRemovalReason::Left, &mut out);
        out.clear();
        state.sessions.get_mut(&1).unwrap().effects.push(mk_buff(1040, 2));
        broadcast_party_spelled_for_char(&mut state, a_id, now, &mut out);
        assert!(extract_spelled(&out, 2).is_empty());
    }
}
