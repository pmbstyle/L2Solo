//! Temporary loans from an autonomous group. A selected friend can leave
//! without dissolving the original party. Only activity and remaining travel
//! time are frozen. XP, HP, equipment, skill reuse and inventory stay live.
//! Only participants pay for a marker. It lives in the normal life snapshot
//! so it commits in the same transaction as inventory and wallet changes.
use super::*;
use crate::game_server::{WorldState, bots::companions::invite};
use l2_party_core::MAX_PARTY_MEMBERS as BACKGROUND_PARTY_LIMIT;
use serde::{Deserialize, Serialize};

const KEY: &str = "nativeConstParty";
pub(in crate::game_server::bots) const WAITING: &str = "const_wait";
const BUSY: &str = "The original group is busy.";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    id: i64,
    owner: i64,
    inherited: bool,
    group: Option<String>,
    members: Vec<i64>,
    at: i64,
    started: i64,
    next: i64,
    pos: (i32, i32, i32),
    region: String,
    spot: String,
    activity: String,
    trip: Option<Box<economy::Errand>>,
}
impl Saved {
    fn capture(b: &BotState, members: &[i64], at: i64, owner: i64, inherited: bool) -> Self {
        Self {
            id: b.id,
            owner,
            inherited,
            group: b.party_id.clone(),
            members: members.to_vec(),
            at,
            started: b.activity_started_ms,
            next: b.next_resolve_ms,
            pos: (b.loc_x, b.loc_y, b.loc_z),
            region: b.current_region.clone(),
            spot: b.spot_id.clone(),
            activity: b.activity.clone(),
            trip: b.errand.clone(),
        }
    }
    fn load(b: &BotState) -> Option<Self> {
        let m: Self = serde_json::from_value(b.extra_stats.get(KEY)?.clone()).ok()?;
        if m.id != b.id
            || !m.members.contains(&b.id)
            || m.members.len() > BACKGROUND_PARTY_LIMIT
            || !matches!(
                m.activity.as_str(),
                "hunting" | "traveling" | "resting" | "idle" | "town"
            )
            || m.members
                .iter()
                .enumerate()
                .any(|(i, id)| m.members[..i].contains(id))
            || m.group.is_some() != (m.members.len() > 1)
            || m.group.as_ref().is_some_and(|g| {
                g.strip_prefix("native_party_")
                    .and_then(|n| n.parse::<u32>().ok())
                    .is_none()
            })
        {
            return None;
        }
        Some(m)
    }
    fn save(&self, b: &mut BotState) {
        b.extra_stats.insert(KEY.into(), json!(self));
    }
    fn restore(self, b: &mut BotState, now: i64, group: bool) {
        b.extra_stats.remove(KEY);
        b.extra_stats.remove("nativePartySlot");
        reset_bot_resolve_window(b, now);
        let shift = now.saturating_sub(self.at);
        b.activity_started_ms = self.started.saturating_add(shift).min(now);
        b.next_resolve_ms = self
            .next
            .saturating_add(shift)
            .max(now.saturating_add(1000));
        b.current_region = self.region;
        b.spot_id = self.spot;
        b.activity = self.activity;
        b.phase = "cold".into();
        b.errand = self.trip;
        if let Some(e) = &mut b.errand {
            e.shift_for_pause(shift);
        }
        if b.dead {
            // A dismissal is not a resurrection or a refund.
            b.activity = "dead".into();
            b.errand = None;
        }
        b.party_id = self.group.filter(|_| group);
        if b.party_id.is_some()
            && let Some(slot) = self.members.iter().position(|&id| id == b.id)
        {
            b.extra_stats.insert("nativePartySlot".into(), json!(slot));
        }
        (b.loc_x, b.loc_y, b.loc_z) = self.pos;
        stop_bot_movement(b, now);
        b.needs_geo_snap = false;
        b.geo_snap_epoch = b.geo_snap_epoch.wrapping_add(1);
    }
}

fn wait(b: &mut BotState, now: i64) {
    b.phase = "cold".into();
    b.activity = WAITING.into();
    b.activity_started_ms = now;
    b.party_id = None;
    b.errand = None;
    reset_bot_resolve_window(b, now);
    hold_or_stop_bot(b, now);
    b.needs_geo_snap = false;
    b.geo_snap_epoch = b.geo_snap_epoch.wrapping_add(1);
}

impl LivingWorld {
    fn put_away(&mut self, member: i64, saved: Saved, now: i64) {
        let i = self.by_id[&member];
        self.detach_bot_from_party(i);
        self.bot_visibility.pve.remove(&member);
        self.bot_visibility.field_orders.remove(&member);
        self.bot_visibility.invalidate_view(member);
        self.pending_geo_bots.remove(&member);
        let b = &mut self.bots[i];
        saved.save(b);
        wait(b, now);
        self.link_snapshot(member);
    }

    fn saved(&self, id: i64) -> Option<Saved> {
        Saved::load(&self.bots[*self.by_id.get(&id)?])
    }

    /// Takeovers are resumable only when the original roster is dismissed
    /// intact, or explicitly converted to a permanent friends roster.
    pub(in crate::game_server) fn note_takeover(&mut self, members: &[i64], player: i64, now: i64) {
        for &id in members {
            let b = &mut self.bots[self.by_id[&id]];
            Saved::capture(b, members, now, player, true).save(b);
            self.link_snapshot(id);
        }
    }

    pub(in crate::game_server) fn preserve_roster(
        &mut self,
        player: i64,
        members: &[i64],
        selected: Option<&[i64]>,
    ) {
        let Some(m) = members
            .iter()
            .find_map(|&id| self.saved(id).filter(|s| s.inherited && s.owner == player))
        else {
            return;
        };
        if selected.is_none()
            && members
                .iter()
                .filter(|id| self.by_id.contains_key(id))
                .count()
                != m.members.len()
            || selected.is_some_and(|ids| !ids.iter().any(|id| m.members.contains(id)))
        {
            return;
        }
        let Some(saved) = m
            .members
            .iter()
            .map(|&id| {
                self.saved(id).filter(|s| {
                    members.contains(&id)
                        && s.inherited
                        && s.owner == player
                        && s.group == m.group
                        && s.members == m.members
                })
            })
            .collect::<Option<Vec<_>>>()
        else {
            return;
        };
        for mut s in saved {
            s.inherited = false;
            s.save(&mut self.bots[self.by_id[&s.id]]);
            self.link_snapshot(s.id);
        }
    }

    pub(in crate::game_server::bots) fn release_loan(&mut self, id: i64, now: i64) -> bool {
        let Some(mut m) = self.saved(id) else {
            return false;
        };
        if m.owner == 0 {
            return true;
        }
        let i = self.by_id[&id];
        if m.inherited {
            // A single expulsion breaks the original handoff. Do not reserve
            // the expelled member while waiting for the rest of the party.
            for &member in &m.members {
                if self.saved(member).is_some_and(|s| {
                    s.inherited
                        && s.owner == m.owner
                        && s.members == m.members
                        && s.group == m.group
                }) {
                    self.bots[self.by_id[&member]].extra_stats.remove(KEY);
                    self.link_snapshot(member);
                }
            }
            return false;
        }
        m.owner = 0;
        m.save(&mut self.bots[i]);
        wait(&mut self.bots[i], now);
        self.link_snapshot(id);
        let mut rows = Vec::with_capacity(m.members.len());
        for &member in &m.members {
            if let Some(row) = self
                .saved(member)
                .filter(|s| s.members == m.members && s.group == m.group && !s.inherited)
            {
                if row.owner != 0 {
                    return true;
                }
                rows.push(row);
            }
        }
        let group = m
            .group
            .filter(|g| rows.len() == m.members.len() && !self.parties.iter().any(|p| &p.id == g));
        for saved in rows {
            let id = saved.id;
            let b = &mut self.bots[self.by_id[&id]];
            saved.restore(b, now, group.is_some());
            if let Some(spot) = self.hunt_index.saved(&self.spots, &b.spot_id) {
                sync_bot_spot_location(b, spot, false);
            }
            economy::resume(b, now, 0);
            self.bot_visibility.invalidate_view(id);
            self.link_snapshot(id);
        }
        if let Some(group) = group {
            let slot = self.parties.len();
            for id in &m.members {
                self.party_slots.insert(*id, slot);
            }
            self.parties.push(SimParty {
                id: group,
                members: m.members,
            });
        }
        true
    }
}

/// No controlling session survives a restart. Restore before rebuilding
/// party indices, so the ordinary roster coherence checks still run.
#[derive(Default)]
pub(super) struct Recovery {
    // Only returning hunters have entries. A corrupt or truncated group may
    // recover individual clocks and wallets, but must not bind a different bot.
    expected: std::collections::HashMap<i64, Vec<i64>>,
}

impl Recovery {
    pub(super) fn recover(&mut self, b: &mut BotState, now: i64) -> bool {
        if let Some(saved) = Saved::load(b) {
            if saved.group.is_some() {
                self.expected.insert(b.id, saved.members.clone());
            }
            saved.restore(b, now, true);
            return true;
        }
        b.extra_stats.remove(KEY);
        if b.activity == WAITING {
            b.activity = "hunting".into();
            reset_bot_resolve_window(b, now);
        }
        false
    }

    pub(super) fn finish(self, l: &mut LivingWorld) {
        if self.expected.is_empty() {
            return;
        }
        let mut sizes = std::collections::HashMap::<&str, usize>::new();
        for b in &l.bots {
            if let Some(group) = b.party_id.as_deref() {
                *sizes.entry(group).or_default() += 1;
            }
        }
        let mut invalid = Vec::new();
        for (&id, roster) in &self.expected {
            let i = l.by_id[&id];
            let Some(group) = l.bots[i].party_id.as_deref() else {
                continue;
            };
            if let Some(seq) = group
                .strip_prefix("native_party_")
                .and_then(|n| n.parse::<u32>().ok())
            {
                l.party_seq = l.party_seq.max(seq);
            }
            if sizes[group] != roster.len()
                || !roster.iter().all(|member| {
                    self.expected.get(member) == Some(roster)
                        && l.bots[l.by_id[member]].party_id.as_deref() == Some(group)
                })
            {
                invalid.push(i);
            }
        }
        for i in invalid {
            l.bots[i].party_id = None;
            l.bots[i].extra_stats.remove("nativePartySlot");
        }
    }
}

/// A saved member can be loaned again while another member is still out.
/// The action is reachable only after rereading an accepted friend selection.
pub(in crate::game_server) fn candidates(
    state: &WorldState,
    id: i64,
) -> Result<Vec<i64>, &'static str> {
    let l = &state.sim.living;
    let b = &l.bots[*l.by_id.get(&id).ok_or(BUSY)?];
    if b.activity == WAITING {
        if l.saved(id).is_none_or(|m| m.owner != 0 || m.inherited) {
            return Err(BUSY);
        }
        invite::loanable(state, id)?;
        return Ok(vec![id]);
    }
    let members = if b.party_id.is_some() {
        let ids = l.hunting_party(id).ok_or(BUSY)?;
        if !(2..=BACKGROUND_PARTY_LIMIT).contains(&ids.len())
            || !ids.contains(&id)
            || ids.iter().enumerate().any(|(i, x)| ids[..i].contains(x))
        {
            return Err(BUSY);
        }
        ids.to_vec()
    } else {
        vec![id]
    };
    for &peer in &members {
        let other = invite::loanable(state, peer)?;
        if other.party_id != b.party_id
            || other.extra_stats.contains_key(KEY)
            || other.party_id.as_ref().is_some_and(|p| {
                !p.starts_with("native_party_") || l.hunting_party(peer) != Some(&members)
            })
        {
            return Err(BUSY);
        }
    }
    Ok(members)
}

pub(in crate::game_server) fn borrow(
    state: &mut WorldState,
    player: i64,
    id: i64,
) -> Result<String, &'static str> {
    let members = candidates(state, id)?;
    let now = state.epoch_now_ms();
    Ok(reserve(&mut state.sim.living, player, id, &members, now))
}

pub(super) fn reserve(
    l: &mut LivingWorld,
    player: i64,
    id: i64,
    members: &[i64],
    now: i64,
) -> String {
    let i = l.by_id[&id];
    if let Some(mut saved) = l.saved(id) {
        saved.owner = player;
        saved.save(&mut l.bots[i]);
        l.link_snapshot(id);
    } else {
        // Detaching a penultimate member also clears the last one's link.
        // Capture the complete roster before changing a single pointer.
        let saved = members
            .iter()
            .map(|&m| {
                Saved::capture(
                    &l.bots[l.by_id[&m]],
                    members,
                    now,
                    if m == id { player } else { 0 },
                    false,
                )
            })
            .collect::<Vec<_>>();
        for s in saved {
            l.put_away(s.id, s, now);
        }
    }
    l.bots[i].name.clone()
}
