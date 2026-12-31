#![forbid(unsafe_code)]
//! Pure-safe Rust domain core for L2Solo player parties.
//!
//! Two independent pieces with zero external dependencies:
//! * [`shares`]: C4/L2J `PartyRewardMath` party EXP/SP bonus, level-cutoff
//!   eligibility and squared-level share allocation (parity with the
//!   pre-cutover JS reference and the `exp.party.*` fixture vectors).
//! * [`roster`]: party membership state machine (max 9 players, leader
//!   promotion/disband, oust/dismiss) used by the native GameServer session
//!   party registry.
//!
//! No `napi`, no `unsafe`, no I/O: safe for worker threads and unit/golden/
//! property tests.

pub mod command_channel;
pub mod roster;
pub mod shares;

pub use command_channel::{
    can_create_command_channel, cc_leader_propagates, cc_reward_scope,
    cc_same_channel_non_hostile, evaluate_cc_activation, remove_party_from_cc,
    try_add_party_to_cc, try_oust_party_from_cc, CC_MAX_PARTIES, CC_MIN_ACTIVATION_PARTIES,
    CC_MIN_CLAN_LEVEL,
};
pub use roster::{
    allocate_party_loot, evaluate_non_hostility, evaluate_party_decline, party_dismiss_packet_order,
    party_invite_error_sysmsg, party_item_distributes, select_party_loot_target,
    should_send_party_position_update, split_party_adena,
    DismissOutcome, LeaveOutcome, NonHostilityContext, OustOutcome, PartyDeclineOutcome,
    PartyError, PartyInviteRejectReason, PartyRoster, PARTY_DELETE_ALL_OPCODE,
    PARTY_DISMISS_OPCODE, PARTY_POSITION_FORCED_INTERVAL_MS, PARTY_POSITION_UPDATE_DISTANCE,
    SYSMSG_ALREADY_IN_PARTY, SYSMSG_BECAME_PARTY_LEADER, SYSMSG_EXPELLED_FROM_PARTY,
    SYSMSG_INVITED_WRONG_TARGET, SYSMSG_JOINED_PARTY, SYSMSG_LEFT_PARTY,
    SYSMSG_ONLY_LEADER_CAN_INVITE, SYSMSG_PARTY_FULL, SYSMSG_PLAYER_ON_ANOTHER_TASK,
    SYSMSG_WAITING_FOR_ANOTHER_REPLY,
};
pub use shares::{
    bonus_index, comp_shares_experience, is_within_party_reward_radius, low_level_count, max_level_in, normalized_level,
    party_bonus, party_bonus_for_levels, party_bonus_with_rate, party_kill_rewards, scale_share,
    shares_for_levels, shares_for_levels_with_rate_and_rng,
    shares_for_levels_with_rate_and_rolls, valid_member_indexes, PartyKillReward, PartyShare,
    MAX_PARTY_MEMBERS, PARTY_EXP_SP_BONUS, PARTY_LOW_LEVEL_GAP, PARTY_QUEST_MAX_HEIGHT_DIFFERENCE,
    PARTY_QUEST_RADIUS, PARTY_REWARD_RADIUS,
};

/// Exact JavaScript `Math.round(x)` semantics: rounds half towards +infinity,
/// preserves `NaN` and infinities, avoids `(x + 0.5).floor()` drift at
/// `0.5 - ulp` and `|x| >= 2^52`.
#[inline]
pub fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 || x.abs() >= 4_503_599_627_370_496.0 {
        return x;
    }
    let t = x.trunc();
    let frac = x - t;
    if frac >= 0.5 {
        t + 1.0
    } else if frac < -0.5 {
        t - 1.0
    } else {
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_round_matches_ecmascript_half_towards_positive_infinity() {
        assert_eq!(js_round(2.5), 3.0);
        assert_eq!(js_round(3.5), 4.0);
        assert_eq!(js_round(-2.5), -2.0);
        assert_eq!(js_round(-3.5), -3.0);
        assert_eq!(js_round(0.49999999999999994), 0.0);
        assert_eq!(js_round(-0.5), 0.0);
        assert_eq!(js_round(65.0), 65.0);
        assert!(js_round(f64::NAN).is_nan());
        assert_eq!(js_round(f64::INFINITY), f64::INFINITY);
    }

    #[test]
    fn party_cadence_sysmsgs_and_dismiss_order_match_c4() {
        assert!(!should_send_party_position_update(12_499, 149.9 * 149.9));
        assert!(should_send_party_position_update(12_500, 0.0));
        assert!(should_send_party_position_update(1_000, 150.0 * 150.0));
        assert!(!should_send_party_position_update(0, f64::NAN));
        assert_eq!(party_dismiss_packet_order(), [0x3f, 0x50]);
        assert_eq!(SYSMSG_JOINED_PARTY, 107);
        assert_eq!(SYSMSG_LEFT_PARTY, 108);
        assert_eq!(SYSMSG_EXPELLED_FROM_PARTY, 201);
        assert_eq!(SYSMSG_BECAME_PARTY_LEADER, 1384);
        assert_eq!(party_invite_error_sysmsg(PartyInviteRejectReason::WrongTarget), 152);
        assert_eq!(party_invite_error_sysmsg(PartyInviteRejectReason::OnAnotherTask), 153);
        assert_eq!(party_invite_error_sysmsg(PartyInviteRejectReason::OnlyLeaderCanInvite), 154);
        assert_eq!(party_invite_error_sysmsg(PartyInviteRejectReason::PartyFull), 155);
        assert_eq!(party_invite_error_sysmsg(PartyInviteRejectReason::AlreadyInParty), 160);
        assert_eq!(party_invite_error_sysmsg(PartyInviteRejectReason::WaitingForReply), 164);
    }
}
