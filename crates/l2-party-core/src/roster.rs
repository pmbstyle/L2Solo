//! Pure party membership state machine for player parties.
//!
//! The runtime keeps one [`PartyRoster`] per live party and maps membership
//! changes to C4 party packets. The rules follow the C4 party reference
//! (`L2Party.addPartyMember` / `removePartyMember`):
//! * at most [`MAX_PARTY_MEMBERS`] (9) characters, leader listed first;
//! * a non-leader leaving a two-member party ends the party;
//! * when the leader leaves (explicit leave or logout) while at least two
//!   other members remain, the first remaining member becomes the new leader;
//!   otherwise the party ends;
//! * only the leader may oust a member or dismiss (disband) the party;
//! * every ending outcome reports the remaining members so the runtime can
//!   close their party windows (`PartySmallWindowDeleteAll`).

use crate::shares::MAX_PARTY_MEMBERS;

/// Deterministic party roster: `members[0]` is always the leader. After a
/// [`LeaveOutcome::Disbanded`] or [`DismissOutcome::Disbanded`] outcome the
/// roster becomes empty and the runtime drops it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyRoster {
    leader: i64,
    members: Vec<i64>,
    distribution: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartyError {
    InvalidMember,
    AlreadyMember,
    PartyFull,
}

/// Result of removing one member (`RequestWithDrawalParty` / logout / oust).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeaveOutcome {
    NotMember,
    /// Party continues with `remaining >= 2` members and an unchanged leader.
    MemberRemoved { removed: i64, remaining: usize },
    /// The leader left while at least two other members remained; `new_leader`
    /// now leads `remaining >= 2` members.
    LeaderChanged { removed: i64, new_leader: i64, remaining: usize },
    /// Party ended; every character in `remaining_members` (excluding `removed`)
    /// must close its party window. The roster is now empty.
    Disbanded { removed: i64, remaining_members: Vec<i64> },
}

/// Result of a leader oust request (`RequestOustPartyMember`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OustOutcome {
    /// Actor or target is not in this party.
    NotMember,
    NotLeader,
    CannotOustSelf,
    MemberRemoved { removed: i64, remaining: usize },
    Disbanded { removed: i64, remaining_members: Vec<i64> },
}

/// Result of a leader dismiss request (`RequestDismissParty`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DismissOutcome {
    NotMember,
    NotLeader,
    /// Whole party ended; `members` includes the leader and every member.
    Disbanded { members: Vec<i64> },
}

impl PartyRoster {
    /// Creates a single-member party led by `leader` with the client-supplied
    /// loot `distribution` value clamped non-negative (`max(0, raw)`).
    pub fn new(leader: i64, distribution: i32) -> Result<Self, PartyError> {
        if leader <= 0 {
            return Err(PartyError::InvalidMember);
        }
        Ok(Self {
            leader,
            members: vec![leader],
            distribution: distribution.max(0),
        })
    }

    #[inline]
    pub fn leader(&self) -> i64 {
        self.leader
    }

    #[inline]
    pub fn members(&self) -> &[i64] {
        &self.members
    }

    #[inline]
    pub fn distribution(&self) -> i32 {
        self.distribution
    }

    #[inline]
    pub fn set_distribution(&mut self, distribution: i32) {
        self.distribution = distribution.max(0);
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.members.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    #[inline]
    pub fn contains(&self, member: i64) -> bool {
        self.members.contains(&member)
    }

    #[inline]
    pub fn is_leader(&self, member: i64) -> bool {
        self.leader == member && self.contains(member)
    }

    /// Adds an accepted invitee at the end of the roster. The caller sends
    /// `JoinParty(1)`, `PartySmallWindowAll` to the new member and
    /// `PartySmallWindowAdd` to existing members after this succeeds.
    pub fn add_member(&mut self, member: i64) -> Result<(), PartyError> {
        if member <= 0 {
            return Err(PartyError::InvalidMember);
        }
        if self.members.contains(&member) {
            return Err(PartyError::AlreadyMember);
        }
        if self.members.len() >= MAX_PARTY_MEMBERS {
            return Err(PartyError::PartyFull);
        }
        self.members.push(member);
        Ok(())
    }

    /// Removes a member (explicit leave, logout or oust). A non-leader leaving
    /// a two-member party ends it; a leader leaving while at least two other
    /// members remain promotes the first remaining member.
    pub fn remove_member(&mut self, member: i64) -> LeaveOutcome {
        if !self.members.contains(&member) {
            return LeaveOutcome::NotMember;
        }
        let others: Vec<i64> = self
            .members
            .iter()
            .copied()
            .filter(|&id| id != member)
            .collect();
        if others.is_empty() {
            self.members.clear();
            return LeaveOutcome::Disbanded {
                removed: member,
                remaining_members: Vec::new(),
            };
        }
        if member == self.leader {
            if others.len() > 1 {
                let new_leader = others[0];
                self.members = others;
                self.leader = new_leader;
                return LeaveOutcome::LeaderChanged {
                    removed: member,
                    new_leader,
                    remaining: self.members.len(),
                };
            }
            self.members.clear();
            return LeaveOutcome::Disbanded {
                removed: member,
                remaining_members: others,
            };
        }
        if self.members.len() == 2 {
            self.members.clear();
            return LeaveOutcome::Disbanded {
                removed: member,
                remaining_members: others,
            };
        }
        self.members.retain(|&id| id != member);
        LeaveOutcome::MemberRemoved {
            removed: member,
            remaining: self.members.len(),
        }
    }

    /// Leader ousts `target`. Ousting the last other member ends the party.
    pub fn oust(&mut self, actor: i64, target: i64) -> OustOutcome {
        if !self.members.contains(&actor) || !self.members.contains(&target) {
            return OustOutcome::NotMember;
        }
        if actor != self.leader {
            return OustOutcome::NotLeader;
        }
        if target == actor {
            return OustOutcome::CannotOustSelf;
        }
        let others: Vec<i64> = self
            .members
            .iter()
            .copied()
            .filter(|&id| id != target)
            .collect();
        if others.len() <= 1 {
            self.members.clear();
            return OustOutcome::Disbanded {
                removed: target,
                remaining_members: others,
            };
        }
        self.members = others;
        OustOutcome::MemberRemoved {
            removed: target,
            remaining: self.members.len(),
        }
    }

    /// Leader disbands the whole party (`RequestDismissParty`).
    pub fn dismiss(&mut self, actor: i64) -> DismissOutcome {
        if !self.members.contains(&actor) {
            return DismissOutcome::NotMember;
        }
        if actor != self.leader {
            return DismissOutcome::NotLeader;
        }
        let members = std::mem::take(&mut self.members);
        DismissOutcome::Disbanded { members }
    }

    /// Transfers leadership to another current member (`ChangePartyLeader` `0xd0:0x0004`).
    pub fn change_leader(&mut self, actor: i64, target: i64) -> Result<i64, &'static str> {
        if actor != self.leader {
            return Err("not_leader");
        }
        if actor == target {
            return Err("same_leader");
        }
        if !self.members.contains(&target) {
            return Err("not_member");
        }
        self.leader = target;
        if let Some(pos) = self.members.iter().position(|&id| id == target) {
            if pos > 0 {
                self.members.swap(0, pos);
            }
        }
        Ok(self.leader)
    }
}

/// Outcome of declining a pending party invitation (`party.membership_invariants`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartyDeclineOutcome {
    pub roster_changed: bool,
    pub response_to_requester: i32,
}

/// Evaluates the non-accept branch of `RequestAnswerJoinParty` (`0x2a`):
/// preserves the roster unchanged and maps `-1` (busy/auto-refuse) or `0` (decline).
#[inline]
pub const fn evaluate_party_decline(answer: i32) -> PartyDeclineOutcome {
    PartyDeclineOutcome {
        roster_changed: false,
        response_to_requester: if answer == -1 { -1 } else { 0 },
    }
}

/// Pending party-invite TTL in milliseconds (`party.membership_invariants`).
pub const PARTY_INVITE_TIMEOUT_MS: u64 = 15_000;

/// Pure invite eligibility check (`party.membership_invariants`).
/// Returns `(allowed, creates_new_party, party_size_after)`.
#[inline]
pub fn evaluate_party_invite(
    party_size: usize,
    requester_in_party: bool,
    requester_leader: bool,
    target_online: bool,
    target_self: bool,
    target_in_party: bool,
    target_pending: bool,
) -> (bool, bool, usize) {
    if !target_online || target_self || target_in_party || target_pending {
        return (false, false, party_size);
    }
    if requester_in_party {
        if !requester_leader || party_size >= MAX_PARTY_MEMBERS {
            return (false, false, party_size);
        }
        (true, false, party_size + 1)
    } else {
        (true, true, 2)
    }
}

/// Pure invite-accept revalidation (`party.membership_invariants`).
/// Returns `(accepted, response_to_requester, party_size_after, reason)`.
#[inline]
pub fn evaluate_party_accept(
    requester_online: bool,
    requester_leader: bool,
    party_size: usize,
    target_in_party: bool,
    pending_age_ms: u64,
) -> (bool, i32, usize, Option<&'static str>) {
    if pending_age_ms >= PARTY_INVITE_TIMEOUT_MS {
        return (false, 0, party_size, Some("timeout"));
    }
    if !requester_online || !requester_leader || target_in_party || party_size >= MAX_PARTY_MEMBERS
    {
        return (false, 0, party_size, Some("revalidation_failed"));
    }
    (true, 1, party_size + 1, None)
}

/// Pure invite-timeout check (`pending_age_ms >= 15_000`).
#[inline]
pub const fn is_party_invite_expired(pending_age_ms: u64) -> bool {
    pending_age_ms >= PARTY_INVITE_TIMEOUT_MS
}

/// Pure party-chat eligibility check (`party.membership_invariants`).
#[inline]
pub const fn party_chat_delivery(is_member: bool) -> (bool, Option<&'static str>) {
    if is_member {
        (true, None)
    } else {
        (false, Some("ActionFailed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn party(ids: &[i64]) -> PartyRoster {
        let mut roster = PartyRoster::new(ids[0], 2).expect("valid leader");
        for &id in &ids[1..] {
            roster.add_member(id).expect("room");
        }
        roster
    }

    #[test]
    fn join_caps_at_nine_members_and_rejects_duplicates() {
        let mut roster = PartyRoster::new(100, 1).unwrap();
        for id in 101..=108 {
            roster.add_member(id).unwrap();
        }
        assert_eq!(roster.len(), 9);
        assert_eq!(roster.leader(), 100);
        assert_eq!(roster.members(), &[100, 101, 102, 103, 104, 105, 106, 107, 108]);
        assert_eq!(roster.add_member(109), Err(PartyError::PartyFull));
        assert_eq!(roster.add_member(101), Err(PartyError::AlreadyMember));
        assert_eq!(roster.add_member(0), Err(PartyError::InvalidMember));
        assert_eq!(PartyRoster::new(0, 0), Err(PartyError::InvalidMember));
        assert_eq!(roster.distribution(), 1);
        roster.set_distribution(4);
        assert_eq!(roster.distribution(), 4);
        roster.set_distribution(-3);
        assert_eq!(roster.distribution(), 0);
        let neg = PartyRoster::new(1, -1).unwrap();
        assert_eq!(neg.distribution(), 0);
    }

    #[test]
    fn non_leader_leave_keeps_party_until_two_members() {
        let mut roster = party(&[1, 2, 3]);
        assert_eq!(
            roster.remove_member(2),
            LeaveOutcome::MemberRemoved { removed: 2, remaining: 2 }
        );
        assert_eq!(roster.members(), &[1, 3]);
        assert_eq!(
            roster.remove_member(3),
            LeaveOutcome::Disbanded { removed: 3, remaining_members: vec![1] }
        );
        assert!(roster.is_empty());
        assert_eq!(roster.remove_member(3), LeaveOutcome::NotMember);
    }

    #[test]
    fn leader_leaving_promotes_when_more_than_one_member_remains() {
        let mut roster = party(&[1, 2, 3, 4]);
        assert_eq!(
            roster.remove_member(1),
            LeaveOutcome::LeaderChanged { removed: 1, new_leader: 2, remaining: 3 }
        );
        assert_eq!(roster.leader(), 2);
        assert_eq!(roster.members(), &[2, 3, 4]);
        // Two-member party: the remaining member is alone, so the party ends.
        let mut roster = party(&[1, 2]);
        assert_eq!(
            roster.remove_member(1),
            LeaveOutcome::Disbanded { removed: 1, remaining_members: vec![2] }
        );
        assert!(roster.is_empty());
        // Three-member party where the leader leaves: one member remains after
        // promotion? No - two remain, so leadership transfers.
        let mut roster = party(&[1, 2, 3]);
        assert_eq!(
            roster.remove_member(1),
            LeaveOutcome::LeaderChanged { removed: 1, new_leader: 2, remaining: 2 }
        );
    }

    #[test]
    fn single_member_roster_disbands_on_any_removal() {
        let mut roster = party(&[7]);
        assert_eq!(
            roster.remove_member(7),
            LeaveOutcome::Disbanded { removed: 7, remaining_members: Vec::new() }
        );
        assert!(roster.is_empty());
    }

    #[test]
    fn oust_requires_leader_and_handles_last_member() {
        let mut roster = party(&[1, 2, 3]);
        assert_eq!(roster.oust(2, 3), OustOutcome::NotLeader);
        assert_eq!(roster.oust(1, 9), OustOutcome::NotMember);
        assert_eq!(roster.oust(9, 1), OustOutcome::NotMember);
        assert_eq!(roster.oust(1, 1), OustOutcome::CannotOustSelf);
        assert_eq!(
            roster.oust(1, 2),
            OustOutcome::MemberRemoved { removed: 2, remaining: 2 }
        );
        assert_eq!(roster.members(), &[1, 3]);
        assert_eq!(
            roster.oust(1, 3),
            OustOutcome::Disbanded { removed: 3, remaining_members: vec![1] }
        );
        assert!(roster.is_empty());
    }

    #[test]
    fn dismiss_requires_leader_and_returns_every_member() {
        let mut roster = party(&[1, 2, 3]);
        assert_eq!(roster.dismiss(2), DismissOutcome::NotLeader);
        assert_eq!(roster.dismiss(9), DismissOutcome::NotMember);
        assert_eq!(
            roster.dismiss(1),
            DismissOutcome::Disbanded { members: vec![1, 2, 3] }
        );
        assert!(roster.is_empty());
        let mut solo = party(&[5]);
        assert_eq!(solo.dismiss(5), DismissOutcome::Disbanded { members: vec![5] });
        assert_eq!(
            evaluate_party_decline(0),
            PartyDeclineOutcome { roster_changed: false, response_to_requester: 0 }
        );
        assert_eq!(
            evaluate_party_decline(-1),
            PartyDeclineOutcome { roster_changed: false, response_to_requester: -1 }
        );
    }

    #[test]
    fn property_leader_always_leads_and_removals_keep_roster_consistent() {
        for size in 1..=9usize {
            let ids: Vec<i64> = (1..=size as i64).collect();
            for &removed in &ids {
                let mut roster = party(&ids);
                let outcome = roster.remove_member(removed);
                if !roster.is_empty() {
                    assert_eq!(roster.leader(), roster.members()[0], "leader is members[0]");
                    assert!(roster.members().len() < size);
                    assert!(!roster.contains(removed));
                    match outcome {
                        LeaveOutcome::MemberRemoved { removed: r, remaining } => {
                            assert_eq!(r, removed);
                            assert_eq!(remaining, roster.len());
                            assert!(remaining >= 2);
                            assert_ne!(removed, 1, "leader removal cannot be MemberRemoved");
                        }
                        LeaveOutcome::LeaderChanged { removed: r, new_leader, remaining } => {
                            assert_eq!(r, removed);
                            assert_eq!(removed, 1);
                            assert_eq!(new_leader, roster.leader());
                            assert_eq!(remaining, roster.len());
                            assert!(remaining >= 2);
                            assert_eq!(new_leader, 2);
                        }
                        other => panic!("non-empty party produced {other:?}"),
                    }
                } else {
                    assert!(matches!(outcome, LeaveOutcome::Disbanded { .. }));
                    // A party ends when at most one member remains after removal.
                    assert!(size <= 2, "only a party of at most two can disband on removal");
                }
                for (i, a) in roster.members().iter().enumerate() {
                    assert!(!roster.members()[i + 1..].contains(a), "unique members");
                }
            }
        }
    }

    #[test]
    fn split_party_adena_conserves_total_and_handles_remainder_and_empty() {
        assert_eq!(split_party_adena(100, &[10, 20], 10), vec![(10, 50), (20, 50)]);
        assert_eq!(split_party_adena(101, &[10, 20], 20), vec![(10, 50), (20, 51)]);
        assert_eq!(split_party_adena(101, &[10, 20], 99), vec![(10, 51), (20, 50)]);
        assert_eq!(split_party_adena(1, &[10, 20, 30], 20), vec![(20, 1)]);
        assert_eq!(split_party_adena(100, &[], 10), vec![(10, 100)]);
        assert!(split_party_adena(0, &[10, 20], 10).is_empty());
        assert!(split_party_adena(-5, &[10, 20], 10).is_empty());
    }

    #[test]
    fn loot_allocation_and_non_hostility_match_c4() {
        let elig = [10, 20, 30];
        assert_eq!(allocate_party_loot(0, false, &elig, 0, 0, 99), (99, 0));
        assert_eq!(allocate_party_loot(1, false, &elig, 0, 4, 99), (20, 0));
        assert_eq!(allocate_party_loot(1, true, &elig, 0, 4, 99), (99, 0));
        assert_eq!(allocate_party_loot(2, false, &elig, 0, 4, 99), (20, 0));
        assert_eq!(allocate_party_loot(2, true, &elig, 0, 4, 99), (20, 0));
        assert_eq!(allocate_party_loot(3, false, &elig, 0, 0, 99), (10, 1));
        assert_eq!(allocate_party_loot(3, false, &elig, 3, 0, 99), (10, 4));
        assert_eq!(allocate_party_loot(3, true, &elig, 2, 0, 99), (99, 2));
        assert_eq!(allocate_party_loot(4, true, &elig, 4, 0, 99), (20, 5));
        assert_eq!(allocate_party_loot(2, true, &[], 0, 4, 99), (99, 0));

        assert_eq!(evaluate_non_hostility(&NonHostilityContext::default()), (false, true));
        assert_eq!(
            evaluate_non_hostility(&NonHostilityContext {
                same_party: true,
                ..Default::default()
            }),
            (true, false)
        );
        assert_eq!(
            evaluate_non_hostility(&NonHostilityContext {
                same_siege_side: true,
                ..Default::default()
            }),
            (true, false)
        );
    }

    #[test]
    fn party_item_distribution_and_target_selection_skip_full_candidates() {
        assert!(!party_item_distributes(0, false, false));
        assert!(!party_item_distributes(2, true, false));
        assert!(!party_item_distributes(4, true, true));
        assert!(party_item_distributes(1, false, false));
        assert!(!party_item_distributes(1, false, true));
        assert!(party_item_distributes(2, false, true));
        assert!(party_item_distributes(3, false, false));
        assert!(!party_item_distributes(3, false, true));
        assert!(party_item_distributes(4, false, true));

        let elig = [10, 20, 30];
        // Turn mode skips full candidate 10 and awards 20, advancing cursor past 20.
        assert_eq!(
            select_party_loot_target(3, false, &elig, 0, 0, 99, |id| id != 10),
            Some((20, Some(2)))
        );
        // Random mode wraps roll offset when first candidate is overweight.
        assert_eq!(
            select_party_loot_target(2, true, &elig, 5, 1, 99, |id| id != 20),
            Some((30, None))
        );
        // All candidates unable to receive yields None.
        assert_eq!(
            select_party_loot_target(3, false, &elig, 0, 0, 99, |_| false),
            None
        );
        // Empty eligible list checks fallback directly without advancing cursor.
        assert_eq!(
            select_party_loot_target(3, false, &[], 4, 0, 99, |id| id == 99),
            Some((99, None))
        );
        assert_eq!(
            select_party_loot_target(3, false, &[], 4, 0, 99, |_| false),
            None
        );
    }
}

/// Splits a picked-up Adena stack evenly across all eligible party members
/// within strict 3D reward range, independent of the party item loot mode.
///
/// Any remainder (`amount % eligible.len()`) goes to `picker` when eligible
/// (otherwise to `eligible[0]`) so total Adena is always strictly conserved.
/// Entries whose computed share is zero are omitted.
pub fn split_party_adena(amount: i64, eligible: &[i64], picker: i64) -> Vec<(i64, i64)> {
    if amount <= 0 {
        return Vec::new();
    }
    if eligible.is_empty() {
        return vec![(picker, amount)];
    }
    let count = eligible.len() as i64;
    let base = amount / count;
    let rem = amount % count;
    let rem_recipient = if eligible.contains(&picker) {
        picker
    } else {
        eligible[0]
    };
    let mut out = Vec::with_capacity(eligible.len());
    let mut rem_assigned = false;
    for &char_id in eligible {
        let mut share = base;
        if !rem_assigned && char_id == rem_recipient {
            share = share.saturating_add(rem);
            rem_assigned = true;
        }
        if share > 0 {
            out.push((char_id, share));
        }
    }
    out
}

/// Allocates a single dropped item among eligible party members (`party.loot_allocation`).
///
/// Modes: `0` Finder's Keepers, `1` Random, `2` Random incl. Spoil,
/// `3` By Turn, `4` By Turn incl. Spoil. Returns `(recipient, cursor_after)`.
///
/// In mode `3` (`By Turn`, excluding spoil), spoil drops route to `fallback`
/// without advancing the turn cursor so the next non-spoil drop preserves order.
#[inline]
pub fn allocate_party_loot(
    mode: i32,
    is_spoil: bool,
    eligible: &[i64],
    cursor: usize,
    roll: usize,
    fallback: i64,
) -> (i64, usize) {
    if eligible.is_empty() {
        return (fallback, cursor);
    }
    match mode {
        1 if !is_spoil => (eligible[roll % eligible.len()], cursor),
        2 => (eligible[roll % eligible.len()], cursor),
        3 if !is_spoil => (
            eligible[cursor % eligible.len()],
            cursor.saturating_add(1),
        ),
        4 => (
            eligible[cursor % eligible.len()],
            cursor.saturating_add(1),
        ),
        _ => (fallback, cursor),
    }
}

/// Returns `true` when a picked-up party item should be routed across eligible
/// party members rather than staying directly with the picker. Quest items
/// never distribute; spoil drops only distribute in modes `2` and `4`.
#[inline]
pub const fn party_item_distributes(mode: i32, is_quest: bool, is_spoil: bool) -> bool {
    if is_quest {
        return false;
    }
    matches!((mode, is_spoil), (2 | 4, _) | (1 | 3, false))
}

/// Selects the first eligible party loot recipient accepted by `can_receive`,
/// skipping offline/full/overweight candidates. Turn-based modes (`3`/`4`)
/// advance the cursor across attempts and return `Some(next_cursor)` to commit;
/// random modes (`1`/`2`) wrap the roll offset and return `None` for the cursor.
pub fn select_party_loot_target<F>(
    mode: i32,
    is_spoil: bool,
    eligible: &[i64],
    base_cursor: usize,
    base_roll: usize,
    fallback: i64,
    mut can_receive: F,
) -> Option<(i64, Option<usize>)>
where
    F: FnMut(i64) -> bool,
{
    if eligible.is_empty() {
        return can_receive(fallback).then_some((fallback, None));
    }
    for attempt in 0..eligible.len() {
        let cursor_try = if matches!(mode, 3 | 4) {
            base_cursor
                .checked_add(attempt)
                .unwrap_or_else(|| (base_cursor % eligible.len()).saturating_add(attempt))
        } else {
            base_cursor
        };
        let roll_try = if matches!(mode, 1 | 2) {
            base_roll.wrapping_add(attempt)
        } else {
            0
        };
        let (cand_char_id, next_cursor) =
            allocate_party_loot(mode, is_spoil, eligible, cursor_try, roll_try, fallback);
        if can_receive(cand_char_id) {
            let commit = matches!(mode, 3 | 4).then_some(next_cursor);
            return Some((cand_char_id, commit));
        }
    }
    None
}

/// Shared affiliation flags evaluated for friendly-fire/non-hostility (`party.non_hostility`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NonHostilityContext {
    pub same_party: bool,
    pub same_command_channel: bool,
    pub same_event_team: bool,
    pub same_clan: bool,
    pub same_ally: bool,
    pub same_siege_side: bool,
}

/// Returns `(non_hostile, auto_attackable)` for a pair of playable actors.
#[inline]
pub fn evaluate_non_hostility(ctx: &NonHostilityContext) -> (bool, bool) {
    let non_hostile = ctx.same_party
        || ctx.same_command_channel
        || ctx.same_event_team
        || ctx.same_clan
        || ctx.same_ally
        || ctx.same_siege_side;
    (non_hostile, !non_hostile)
}

/// C4 `PartyMemberPosition` (`0xa7`) update distance threshold (150 world units).
pub const PARTY_POSITION_UPDATE_DISTANCE: f64 = 150.0;
/// C4 `PartyMemberPosition` (`0xa7`) forced periodic cadence (12.5 s).
pub const PARTY_POSITION_FORCED_INTERVAL_MS: u64 = 12_500;
/// C4 `PartyDismiss` (`0x3f`) opcode emitted before `PartySmallWindowDeleteAll` (`0x50`).
pub const PARTY_DISMISS_OPCODE: u8 = 0x3f;
/// C4 `PartySmallWindowDeleteAll` (`0x50`) opcode emitted after `PartyDismiss` (`0x3f`).
pub const PARTY_DELETE_ALL_OPCODE: u8 = 0x50;

/// C4 `SystemMessageId` constants for party membership changes.
pub const SYSMSG_JOINED_PARTY: i32 = 107;
pub const SYSMSG_LEFT_PARTY: i32 = 108;
pub const SYSMSG_EXPELLED_FROM_PARTY: i32 = 201;
pub const SYSMSG_BECAME_PARTY_LEADER: i32 = 1384;

/// C4 `SystemMessageId` constants for party invite failures.
pub const SYSMSG_INVITED_WRONG_TARGET: i32 = 152;
pub const SYSMSG_PLAYER_ON_ANOTHER_TASK: i32 = 153;
pub const SYSMSG_ONLY_LEADER_CAN_INVITE: i32 = 154;
pub const SYSMSG_PARTY_FULL: i32 = 155;
pub const SYSMSG_ALREADY_IN_PARTY: i32 = 160;
pub const SYSMSG_WAITING_FOR_ANOTHER_REPLY: i32 = 164;

/// Returns `true` when `PartyMemberPosition` (`0xa7`) should be broadcast:
/// either at least `12.5 s` elapsed or any member moved at least `150` units.
#[inline]
pub fn should_send_party_position_update(elapsed_ms: u64, max_dist_sq: f64) -> bool {
    let thresh_sq = PARTY_POSITION_UPDATE_DISTANCE * PARTY_POSITION_UPDATE_DISTANCE;
    elapsed_ms >= PARTY_POSITION_FORCED_INTERVAL_MS || (max_dist_sq.is_finite() && max_dist_sq >= thresh_sq)
}

/// Returns the canonical C4 packet sequence emitted when dismissing a party (`[0x3f, 0x50]`).
#[inline]
pub const fn party_dismiss_packet_order() -> [u8; 2] {
    [PARTY_DISMISS_OPCODE, PARTY_DELETE_ALL_OPCODE]
}

/// Maps a party invite failure reason to its canonical C4 `SystemMessageId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartyInviteRejectReason {
    WrongTarget,
    OnAnotherTask,
    OnlyLeaderCanInvite,
    PartyFull,
    AlreadyInParty,
    WaitingForReply,
}

#[inline]
pub const fn party_invite_error_sysmsg(reason: PartyInviteRejectReason) -> i32 {
    match reason {
        PartyInviteRejectReason::WrongTarget => SYSMSG_INVITED_WRONG_TARGET,
        PartyInviteRejectReason::OnAnotherTask => SYSMSG_PLAYER_ON_ANOTHER_TASK,
        PartyInviteRejectReason::OnlyLeaderCanInvite => SYSMSG_ONLY_LEADER_CAN_INVITE,
        PartyInviteRejectReason::PartyFull => SYSMSG_PARTY_FULL,
        PartyInviteRejectReason::AlreadyInParty => SYSMSG_ALREADY_IN_PARTY,
        PartyInviteRejectReason::WaitingForReply => SYSMSG_WAITING_FOR_ANOTHER_REPLY,
    }
}
