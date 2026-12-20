#![forbid(unsafe_code)]

//! Pure-safe C4 command-channel membership invariants (`command_channel.membership_invariants`).

/// Minimum clan level required to create a command channel.
pub const CC_MIN_CLAN_LEVEL: i32 = 5;

/// Maximum parties allowed in one command channel.
pub const CC_MAX_PARTIES: usize = 50;

/// Minimum parties required for an active command channel.
pub const CC_MIN_ACTIVATION_PARTIES: usize = 2;

/// Whether a clan leader may open a new command channel.
#[inline]
pub fn can_create_command_channel(is_clan_leader: bool, clan_level: i32, in_channel: bool) -> bool {
    is_clan_leader && clan_level >= CC_MIN_CLAN_LEVEL && !in_channel
}

/// Attempts to add a party to an existing command channel.
/// Returns `(allowed, parties_after)`.
#[inline]
pub fn try_add_party_to_cc(
    parties: usize,
    requester_leader: bool,
    target_is_leader: bool,
    target_in_party: bool,
    target_in_channel: bool,
    same_party: bool,
) -> (bool, usize) {
    let allowed = requester_leader
        && target_is_leader
        && target_in_party
        && !target_in_channel
        && !same_party
        && parties < CC_MAX_PARTIES;
    if allowed {
        (true, parties.saturating_add(1))
    } else {
        (false, parties)
    }
}

/// Computes effective activation threshold and whether the channel is active.
#[inline]
pub fn evaluate_cc_activation(configured: usize, parties: usize) -> (usize, bool) {
    let eff = configured.max(CC_MIN_ACTIVATION_PARTIES);
    (eff, parties >= eff)
}

/// Removes a party from a command channel.
/// Returns `(outcome, parties_after)` where `outcome` is `"disband_channel"` or `"remove_party"`.
#[inline]
pub fn remove_party_from_cc(parties: usize, removed_party_held_leader: bool) -> (&'static str, usize) {
    if removed_party_held_leader || parties <= CC_MIN_ACTIVATION_PARTIES {
        ("disband_channel", 0)
    } else {
        ("remove_party", parties - 1)
    }
}

/// Whether a party-leader transfer propagates to the command-channel leader.
#[inline]
pub fn cc_leader_propagates(party_held_channel_leader: bool, party_leader_changed: bool) -> bool {
    party_held_channel_leader && party_leader_changed
}

/// Whether two actors in the same command channel are non-hostile.
#[inline]
pub fn cc_same_channel_non_hostile(same_command_channel: bool) -> bool {
    same_command_channel
}

/// Command channels do not pool party EXP/SP rewards across parties.
/// Returns `(reward_members, cc_members_included, bonus_pct_unchanged)`.
#[inline]
pub fn cc_reward_scope(party_members: &[i64]) -> (Vec<i64>, bool, bool) {
    (party_members.to_vec(), false, true)
}

/// Attempts to oust a party from a command channel.
/// Returns `(allowed, parties_after, disbanded)`.
#[inline]
pub fn try_oust_party_from_cc(requester_is_channel_leader: bool, parties: usize) -> (bool, usize, bool) {
    if !requester_is_channel_leader {
        (false, parties, false)
    } else if parties <= CC_MIN_ACTIVATION_PARTIES {
        (true, 0, true)
    } else {
        (true, parties - 1, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_channel_invariants_match_c4() {
        assert!(can_create_command_channel(true, 5, false));
        assert!(!can_create_command_channel(true, 4, false));
        assert!(!can_create_command_channel(false, 8, false));
        assert!(!can_create_command_channel(true, 8, true));

        assert_eq!(try_add_party_to_cc(2, true, true, true, false, false), (true, 3));
        assert_eq!(try_add_party_to_cc(2, true, true, true, false, true), (false, 2));
        assert_eq!(try_add_party_to_cc(2, true, true, true, true, false), (false, 2));
        assert_eq!(try_add_party_to_cc(50, true, true, true, false, false), (false, 50));

        assert_eq!(evaluate_cc_activation(5, 5), (5, true));
        assert_eq!(evaluate_cc_activation(5, 4), (5, false));
        assert_eq!(evaluate_cc_activation(1, 2), (2, true));
        assert_eq!(evaluate_cc_activation(1, 1), (2, false));

        assert_eq!(remove_party_from_cc(2, false), ("disband_channel", 0));
        assert_eq!(remove_party_from_cc(5, true), ("disband_channel", 0));
        assert_eq!(remove_party_from_cc(5, false), ("remove_party", 4));

        assert!(cc_leader_propagates(true, true));
        assert!(!cc_leader_propagates(false, true));
        assert!(cc_same_channel_non_hostile(true));
        assert_eq!(cc_reward_scope(&[1, 2]), (vec![1, 2], false, true));

        assert_eq!(try_oust_party_from_cc(true, 5), (true, 4, false));
        assert_eq!(try_oust_party_from_cc(false, 5), (false, 5, false));
        assert_eq!(try_oust_party_from_cc(true, 2), (true, 0, true));
    }
}
