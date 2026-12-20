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
}
