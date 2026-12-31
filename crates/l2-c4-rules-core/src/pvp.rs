//! C4 PvP flag, kill-outcome and karma tally rules.
//!
//! Pure-safe integer parity with the pre-cutover `PvpRules.js` and `Karma.js`.
//! The live server calls these for player-vs-bot attacks and kills.

/// C4 PvP-vs-PvP flag duration: 20 seconds total (15 s active + 5 s blink).
pub const PVP_FLAG_MS: u64 = 20_000;
/// C4 PvP flag blink window before expiry (last 5 seconds).
pub const PVP_FLAG_BLINK_MS: u64 = 5_000;
/// `Karma.MIN_KARMA`: base karma awarded for a PK kill.
pub const PK_KILL_MIN_KARMA: i32 = 240;
/// `Karma.MAX_KARMA`: cap for one PK kill karma award (`14_400` in Chronicle 4).
pub const PK_KILL_MAX_KARMA: i32 = 14_400;

/// C4 `RelationChanged` bitmask constants.
pub const RELATION_PVP_FLAG: u32 = 0x00002;
pub const RELATION_HAS_KARMA: u32 = 0x00004;
pub const RELATION_PARTY_LEADER: u32 = 0x00010;
pub const RELATION_HAS_PARTY: u32 = 0x00020;
pub const RELATION_CLAN_MEMBER: u32 = 0x00040;
pub const RELATION_CLAN_LEADER: u32 = 0x00080;
pub const RELATION_INSIEGE: u32 = 0x00200;
pub const RELATION_ATTACKER: u32 = 0x00400;
pub const RELATION_ALLY: u32 = 0x00800;
pub const RELATION_ENEMY: u32 = 0x01000;
pub const RELATION_MUTUAL_WAR: u32 = 0x08000;
pub const RELATION_1SIDED_WAR: u32 = 0x10000;

/// Inputs to the C4 `RelationChanged` bitmask computation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RelationMaskInput {
    pub pvp_flag: bool,
    pub karma: i32,
    pub clan: bool,
    pub clan_leader: bool,
    pub same_party: bool,
    pub party_index: i32,
    pub siege_state: i32,
    pub target_siege_state: i32,
    pub target_at_war_with_my_clan: bool,
    pub my_clan_at_war_with_target: bool,
}

/// Decoded boolean flags for a C4 `RelationChanged` bitmask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RelationBits {
    pub pvp_flag: bool,
    pub has_karma: bool,
    pub has_party: bool,
    pub party_leader: bool,
    pub clan_member: bool,
    pub clan_leader: bool,
    pub in_siege: bool,
    pub attacker: bool,
    pub ally: bool,
    pub enemy: bool,
    pub mutual_war: bool,
    pub one_sided_war: bool,
}

/// Result of `compute_relation_mask`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RelationMaskResult {
    pub mask: u32,
    pub bits: RelationBits,
}

/// Computes the C4 `RelationChanged` bitmask and decoded flags.
pub fn compute_relation_mask(input: RelationMaskInput) -> RelationMaskResult {
    let mut mask = 0u32;
    if input.pvp_flag {
        mask |= RELATION_PVP_FLAG;
    }
    if input.karma > 0 {
        mask |= RELATION_HAS_KARMA;
    }
    if input.same_party {
        mask |= RELATION_HAS_PARTY;
        if input.party_index == 0 {
            mask |= RELATION_PARTY_LEADER;
        } else if (1..=8).contains(&input.party_index) {
            mask |= (9 - input.party_index) as u32;
        }
    }
    if input.clan {
        mask |= RELATION_CLAN_MEMBER;
        if input.clan_leader {
            mask |= RELATION_CLAN_LEADER;
        }
    }
    if input.siege_state > 0 {
        mask |= RELATION_INSIEGE;
        if input.siege_state == 1 {
            mask |= RELATION_ATTACKER;
        }
        if input.target_siege_state == input.siege_state {
            mask |= RELATION_ALLY;
        } else {
            mask |= RELATION_ENEMY;
        }
    }
    if input.target_at_war_with_my_clan && input.my_clan_at_war_with_target {
        mask |= RELATION_MUTUAL_WAR | RELATION_1SIDED_WAR;
    } else if input.target_at_war_with_my_clan {
        mask |= RELATION_1SIDED_WAR;
    }
    let bits = RelationBits {
        pvp_flag: input.pvp_flag,
        has_karma: input.karma > 0,
        has_party: (mask & RELATION_HAS_PARTY) != 0,
        party_leader: (mask & RELATION_PARTY_LEADER) != 0,
        clan_member: (mask & RELATION_CLAN_MEMBER) != 0,
        clan_leader: (mask & RELATION_CLAN_LEADER) != 0,
        in_siege: (mask & RELATION_INSIEGE) != 0,
        attacker: (mask & RELATION_ATTACKER) != 0,
        ally: (mask & RELATION_ALLY) != 0,
        enemy: (mask & RELATION_ENEMY) != 0,
        mutual_war: (mask & RELATION_MUTUAL_WAR) != 0,
        one_sided_war: (mask & RELATION_1SIDED_WAR) != 0,
    };
    RelationMaskResult { mask, bits }
}

/// Inputs to the C4 `isAutoAttackable` check between two actors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AutoAttackableInput {
    pub attacker_null: bool,
    pub attacker_self: bool,
    pub attacker_own_pet: bool,
    pub attacker_monster: bool,
    pub same_party: bool,
    pub same_command_channel: bool,
    pub same_event: bool,
    pub same_event_team: bool,
    pub peace_zone: bool,
    pub same_siege_side: bool,
    pub both_pvp_zone: bool,
    pub same_clan: bool,
    pub same_ally: bool,
    pub mutual_war: bool,
    pub karma: i32,
    pub pvp_flag: i32,
}

/// C4 `isAutoAttackable` decision order.
pub fn is_auto_attackable(input: AutoAttackableInput) -> bool {
    if input.attacker_null || input.attacker_self || input.attacker_own_pet {
        return false;
    }
    if input.attacker_monster {
        return true;
    }
    if input.same_party || input.same_command_channel {
        return false;
    }
    if input.same_event {
        return !input.same_event_team;
    }
    if input.peace_zone || input.same_siege_side {
        return false;
    }
    if input.both_pvp_zone {
        return true;
    }
    if input.same_clan || input.same_ally {
        return false;
    }
    input.mutual_war || input.karma > 0 || input.pvp_flag > 0
}

/// Kill-tally outcome for `PvpRules.killOutcome`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KillOutcome {
    None,
    Pvp,
    Pk,
    Karma,
}

impl KillOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            KillOutcome::None => "none",
            KillOutcome::Pvp => "pvp",
            KillOutcome::Pk => "pk",
            KillOutcome::Karma => "karma",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "none" => Some(KillOutcome::None),
            "pvp" => Some(KillOutcome::Pvp),
            "pk" => Some(KillOutcome::Pk),
            "karma" => Some(KillOutcome::Karma),
            _ => None,
        }
    }
}

/// Killer tally after a kill (`PvpRules.tallyAfterKill`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PvpTally {
    pub pvp: i32,
    pub pk: i32,
    pub karma: i32,
}

/// Computes the PvP flag expiry timestamp (`mark_at_ms + duration_ms`, saturating).
#[inline]
pub fn pvp_flag_expiry(mark_at_ms: u64, duration_ms: u64) -> u64 {
    mark_at_ms.saturating_add(duration_ms)
}

/// Returns `true` when a PvP flag is still active at `now_ms`.
#[inline]
pub fn is_pvp_flag_active(now_ms: u64, expiry_ms: u64) -> bool {
    expiry_ms != 0 && now_ms < expiry_ms
}

/// Computes `(phase, expiry_ms, flagged)` for a PvP flag timer.
///
/// When `blink` is `true`, the last `PVP_FLAG_BLINK_MS` (5 seconds) before expiry
/// report phase `"blink"`; otherwise active timers report `"active"`, and expired
/// timers report `("inactive", expiry, false)`.
#[inline]
pub fn pvp_flag_phase(
    now_ms: u64,
    mark_at_ms: u64,
    duration_ms: u64,
    blink: bool,
) -> (&'static str, u64, bool) {
    let expiry = pvp_flag_expiry(mark_at_ms, duration_ms);
    if !is_pvp_flag_active(now_ms, expiry) {
        return ("inactive", expiry, false);
    }
    if blink && expiry.saturating_sub(now_ms) <= PVP_FLAG_BLINK_MS {
        ("blink", expiry, true)
    } else {
        ("active", expiry, true)
    }
}

/// `PvpRules.flagsAttacker`: attacking a character only flags the attacker
/// when the target has no karma (hunting a PK is free).
#[inline]
pub fn flags_attacker(target_karma: i32) -> bool {
    target_karma <= 0
}

/// Chronicle 4 PK-kill karma award evaluated directly at post-kill PK count
/// `pk = clamp(pk_count, 0, 10_000)`:
/// - `pk < 100`: `int(((pk - 1) * 0.5 + 1.0) * 240.0)`
/// - `pk < 180`: `int(((pk + 1) * 0.125 + 37.5) * 240.0)`
/// - `pk >= 180`: `14_400`
#[inline]
pub fn pk_kill_karma_for_count(pk_count: i32) -> i32 {
    let pk = pk_count.clamp(0, 10_000);
    if pk < 100 {
        ((f64::from(pk - 1) * 0.5 + 1.0) * f64::from(PK_KILL_MIN_KARMA)) as i32
    } else if pk < 180 {
        ((f64::from(pk + 1) * 0.125 + 37.5) * f64::from(PK_KILL_MIN_KARMA)) as i32
    } else {
        PK_KILL_MAX_KARMA
    }
}

/// Chronicle 4 PK-kill karma award for a killer whose pre-kill PK count is
/// `actor_pk` (increments PK count before evaluating the karma curve).
#[inline]
pub fn pk_kill_karma(actor_pk: i32, _actor_level: i32, _victim_level: i32) -> i32 {
    pk_kill_karma_for_count(actor_pk.max(0).saturating_add(1))
}

/// `PvpRules.killOutcome`:
/// - white killer + white flagged victim -> `Pvp`;
/// - mutual clan war -> `Pvp`;
/// - victim with karma -> `Pvp`;
/// - white unflagged victim -> `Pk` (a character) or `Karma` (its summon/pet);
/// - flagged victim killed by a karma'd killer -> `None`.
///
/// `victim_is_player` follows the reference meaning: `true` when the victim is
/// a character (a bot counts as one), `false` for its summon/pet.
pub fn kill_outcome(
    killer_karma: i32,
    victim_karma: i32,
    victim_flagged: bool,
    mutual_war: bool,
    victim_is_player: bool,
) -> KillOutcome {
    let killer_white = killer_karma <= 0;
    let victim_white = victim_karma <= 0;
    let character_only = |outcome: KillOutcome| {
        if victim_is_player {
            outcome
        } else {
            KillOutcome::None
        }
    };
    if killer_white && victim_white && victim_flagged {
        return character_only(KillOutcome::Pvp);
    }
    if mutual_war {
        return character_only(KillOutcome::Pvp);
    }
    if !victim_white {
        return character_only(KillOutcome::Pvp);
    }
    if !victim_flagged {
        return if victim_is_player {
            KillOutcome::Pk
        } else {
            KillOutcome::Karma
        };
    }
    KillOutcome::None
}

/// `PvpRules.tallyAfterKill`: applies `outcome` to the killer's tally. The
/// karma award reads the PK count before this kill.
pub fn tally_after_kill(
    killer_pvp: i32,
    killer_pk: i32,
    killer_karma: i32,
    killer_level: i32,
    outcome: KillOutcome,
    victim_level: i32,
) -> PvpTally {
    let award = match outcome {
        // Player PK increments PK count before evaluating the karma curve;
        // summon/pet kills (`Karma`) do not increment PK count.
        KillOutcome::Pk => pk_kill_karma(killer_pk, killer_level, victim_level),
        KillOutcome::Karma => pk_kill_karma_for_count(killer_pk.max(0)),
        _ => 0,
    };
    PvpTally {
        pvp: killer_pvp.saturating_add(i32::from(outcome == KillOutcome::Pvp)),
        pk: killer_pk.saturating_add(i32::from(outcome == KillOutcome::Pk)),
        karma: killer_karma.saturating_add(award),
    }
}

/// C4 gatekeeper refusal line for chaotic (karma > 0) players.
pub const GATEKEEPER_KARMA_REFUSAL_TEXT: &str = "Go away, you're not welcome here.";

/// Returns whether a victim's PvP flag clears on death (`pvp.flag_state`).
/// Only credited playable kills clear the flag; NPC deaths leave the timer running.
#[inline]
pub const fn should_clear_pvp_flag_on_death(credited_playable_kill: bool) -> bool {
    credited_playable_kill
}

/// Restores a cold-bot PvP flag expiry (`pvp.flag_state`). Returns `(restored, expiry)`.
#[inline]
pub const fn restore_pvp_flag(restore_until_ms: u64, now_ms: u64) -> (bool, u64) {
    if restore_until_ms > now_ms {
        (true, restore_until_ms)
    } else {
        (false, 0)
    }
}

/// Result of checking gatekeeper access against actor karma (`karma.access_restrictions`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GatekeeperKarmaOutcome {
    pub refused: bool,
    pub text: Option<&'static str>,
    pub action_failed: bool,
    pub adena_unchanged: bool,
    pub order: &'static str,
}

#[inline]
pub fn check_gatekeeper_karma_access(karma: i32) -> GatekeeperKarmaOutcome {
    let refused = karma > 0;
    GatekeeperKarmaOutcome {
        refused,
        text: if refused {
            Some(GATEKEEPER_KARMA_REFUSAL_TEXT)
        } else {
            None
        },
        action_failed: refused,
        adena_unchanged: refused,
        order: "speak then ActionFailed before Adena",
    }
}

/// L2Solo's town-service karma policy (`d1.karma_npc_refusal` / `Karma.closesTowns`):
/// chaotic characters (`karma > 0`) are refused by regular town service NPCs
/// (merchant, warehouse, fisherman, multisell) and served inside Floran Village.
///
/// Note: This models the `closesTowns` / `townFor -> "Floran Village"` rule in
/// `C4Spec/PvpParty.lean`, distinct from the configurable Lisvus `AltSettings.properties`
/// defaults (`altKarmaCanShop = true`, `altKarmaCanUseWareHouse = true`) tracked for
/// reference comparison. Gatekeeper access remains governed by [`check_gatekeeper_karma_access`].
#[inline]
pub const fn check_town_service_karma_access(
    karma: i32,
    in_floran_sanctuary: bool,
) -> GatekeeperKarmaOutcome {
    let refused = karma > 0 && !in_floran_sanctuary;
    GatekeeperKarmaOutcome {
        refused,
        text: if refused {
            Some(GATEKEEPER_KARMA_REFUSAL_TEXT)
        } else {
            None
        },
        action_failed: refused,
        adena_unchanged: refused,
        order: "speak then ActionFailed before Adena",
    }
}

/// C4 peace-zone red-player targetability check (`karma.access_restrictions`).
/// In C4 (`AltKarmaPlayerCanBeKilledInPeaceZone = false`), peace zones block
/// player attacks even against red (`karma > 0`) targets.
/// Returns `(attack_refused, c4_default_kill_in_peace_zone)`.
#[inline]
pub fn check_peace_zone_red_targetability(
    attacker_karma: i32,
    target_karma: i32,
    both_in_town_peace_zone: bool,
) -> (bool, bool) {
    let _ = (attacker_karma, target_karma);
    (both_in_town_peace_zone, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pvp_flag_phase_matches_active_blink_and_expiry() {
        assert_eq!(PVP_FLAG_MS, 20_000);
        assert_eq!(pvp_flag_phase(1000, 1000, PVP_FLAG_MS, false), ("active", 21000, true));
        assert_eq!(pvp_flag_phase(20999, 1000, PVP_FLAG_MS, false), ("active", 21000, true));
        assert_eq!(pvp_flag_phase(21000, 1000, PVP_FLAG_MS, false), ("inactive", 21000, false));
        assert_eq!(pvp_flag_phase(15999, 1000, PVP_FLAG_MS, true), ("active", 21000, true));
        assert_eq!(pvp_flag_phase(16000, 1000, PVP_FLAG_MS, true), ("blink", 21000, true));
        assert_eq!(pvp_flag_phase(21000, 1000, PVP_FLAG_MS, true), ("inactive", 21000, false));
        assert_eq!(pvp_flag_phase(34999, 0, 40000, true), ("active", 40000, true));
        assert_eq!(pvp_flag_phase(35000, 0, 40000, true), ("blink", 40000, true));
        assert_eq!(pvp_flag_phase(40000, 0, 40000, true), ("inactive", 40000, false));
        assert!(!is_pvp_flag_active(1000, 0));
    }

    #[test]
    fn flags_attacker_only_for_karma_free_targets() {
        assert!(flags_attacker(0));
        assert!(!flags_attacker(1));
        assert!(!flags_attacker(240));
    }

    #[test]
    fn pk_kill_karma_matches_js_reference_vectors() {
        // Post-kill PK count: actor_pk + 1 clamped to [0, 10_000].
        assert_eq!(pk_kill_karma(-3, 10, 10), 240);
        assert_eq!(pk_kill_karma(0, 40, 20), 240);
        assert_eq!(pk_kill_karma(0, 10, 80), 240);
        assert_eq!(pk_kill_karma(0, 0, 0), 240);
        assert_eq!(pk_kill_karma(1, 40, 20), 360);
        assert_eq!(pk_kill_karma(2, 40, 20), 480);
        assert_eq!(pk_kill_karma(5, 50, 10), 840);
        assert_eq!(pk_kill_karma(98, 40, 40), 12_000);
        assert_eq!(pk_kill_karma(99, 40, 40), 12_030);
        assert_eq!(pk_kill_karma(178, 40, 40), 14_400);
        assert_eq!(pk_kill_karma(179, 40, 40), 14_400);
        assert_eq!(pk_kill_karma(200, 80, 1), 14_400);
        assert_eq!(pk_kill_karma(i32::MAX, 80, 1), 14_400);
    }

    #[test]
    fn kill_outcome_matches_js_matrix() {
        // Neutral white character victim -> PK + karma.
        assert_eq!(kill_outcome(0, 0, false, false, true), KillOutcome::Pk);
        // Flagged white victim -> PvP.
        assert_eq!(kill_outcome(0, 0, true, false, true), KillOutcome::Pvp);
        // Mutual clan war -> PvP even unflagged.
        assert_eq!(kill_outcome(0, 0, false, true, true), KillOutcome::Pvp);
        // Karma'd victim -> PvP.
        assert_eq!(kill_outcome(0, 240, false, false, true), KillOutcome::Pvp);
        // Karma'd killer vs flagged white victim -> nothing.
        assert_eq!(kill_outcome(240, 0, true, false, true), KillOutcome::None);
        // Karma'd killer vs unflagged white victim -> PK + karma (JS
        // `if (!victimFlagged) return victimIsPlayer ? 'pk' : 'karma'`).
        assert_eq!(kill_outcome(240, 0, false, false, true), KillOutcome::Pk);
        // White unflagged summon/pet -> karma only.
        assert_eq!(kill_outcome(0, 0, false, false, false), KillOutcome::Karma);
        // Flagged summon/pet of a white character -> character_only('pvp') = none.
        assert_eq!(kill_outcome(0, 0, true, false, false), KillOutcome::None);
    }

    #[test]
    fn tally_after_kill_applies_pk_pvp_and_karma() {
        let pk = tally_after_kill(0, 0, 0, 40, KillOutcome::Pk, 20);
        assert_eq!(pk, PvpTally { pvp: 0, pk: 1, karma: 240 });
        let pvp = tally_after_kill(2, 1, 0, 40, KillOutcome::Pvp, 20);
        assert_eq!(pvp, PvpTally { pvp: 3, pk: 1, karma: 0 });
        // Karma-only outcome: PK count is NOT incremented before curve lookup.
        let karma = tally_after_kill(0, 3, 10, 40, KillOutcome::Karma, 20);
        assert_eq!(karma, PvpTally { pvp: 0, pk: 3, karma: 10 + 480 });
        let karma_pk0 = tally_after_kill(0, 0, 0, 40, KillOutcome::Karma, 20);
        assert_eq!(karma_pk0, PvpTally { pvp: 0, pk: 0, karma: 120 });
        assert_eq!(
            tally_after_kill(1, 2, 30, 40, KillOutcome::None, 20),
            PvpTally { pvp: 1, pk: 2, karma: 30 }
        );
    }

    #[test]
    fn outcome_round_trips_through_strings() {
        for outcome in [
            KillOutcome::None,
            KillOutcome::Pvp,
            KillOutcome::Pk,
            KillOutcome::Karma,
        ] {
            assert_eq!(KillOutcome::parse(outcome.as_str()), Some(outcome));
        }
    }

    #[test]
    fn relation_mask_and_auto_attackable_match_c4_rules() {
        let leader = compute_relation_mask(RelationMaskInput {
            clan: true,
            clan_leader: true,
            ..Default::default()
        });
        assert_eq!(leader.mask, 192);
        assert!(leader.bits.clan_member && leader.bits.clan_leader);

        let party_member = compute_relation_mask(RelationMaskInput {
            clan: true,
            same_party: true,
            party_index: 2,
            ..Default::default()
        });
        assert_eq!(party_member.mask, 103);
        assert!(party_member.bits.has_party && !party_member.bits.party_leader);
        // Party slot 2 encodes 7 (0b111) in the low nibble, which must not spoof pvp_flag/has_karma bits.
        assert!(!party_member.bits.pvp_flag && !party_member.bits.has_karma);

        let siege_enemy = compute_relation_mask(RelationMaskInput {
            clan: true,
            siege_state: 1,
            target_siege_state: 0,
            ..Default::default()
        });
        assert_eq!(siege_enemy.mask, 5696);
        assert!(siege_enemy.bits.in_siege && siege_enemy.bits.attacker && siege_enemy.bits.enemy);

        let war_mutual = compute_relation_mask(RelationMaskInput {
            clan: true,
            target_at_war_with_my_clan: true,
            my_clan_at_war_with_target: true,
            ..Default::default()
        });
        assert_eq!(war_mutual.mask, 98368);
        assert!(war_mutual.bits.mutual_war && war_mutual.bits.one_sided_war);

        // Positive and negative controls for is_auto_attackable.
        assert!(is_auto_attackable(AutoAttackableInput {
            pvp_flag: 1,
            ..Default::default()
        }));
        assert!(!is_auto_attackable(AutoAttackableInput {
            peace_zone: true,
            pvp_flag: 1,
            ..Default::default()
        }));
        assert!(is_auto_attackable(AutoAttackableInput {
            same_event: true,
            same_event_team: false,
            ..Default::default()
        }));
        assert!(!is_auto_attackable(AutoAttackableInput {
            same_event: true,
            same_event_team: true,
            ..Default::default()
        }));
        assert!(!is_auto_attackable(AutoAttackableInput {
            same_clan: true,
            karma: 240,
            ..Default::default()
        }));
    }

    #[test]
    fn relation_mask_covers_all_bits_and_boundaries() {
        let empty = compute_relation_mask(RelationMaskInput::default());
        assert_eq!(empty.mask, 0);
        assert_eq!(empty.bits, RelationBits::default());

        let flagged = compute_relation_mask(RelationMaskInput {
            pvp_flag: true,
            ..Default::default()
        });
        assert_eq!(flagged.mask, RELATION_PVP_FLAG);
        assert!(flagged.bits.pvp_flag && !flagged.bits.has_karma);

        let red = compute_relation_mask(RelationMaskInput {
            karma: 1,
            ..Default::default()
        });
        assert_eq!(red.mask, RELATION_HAS_KARMA);
        assert!(red.bits.has_karma && !red.bits.pvp_flag);
        assert!(!compute_relation_mask(RelationMaskInput {
            karma: -1,
            ..Default::default()
        })
        .bits
        .has_karma);

        let party_lead = compute_relation_mask(RelationMaskInput {
            same_party: true,
            party_index: 0,
            ..Default::default()
        });
        assert_eq!(party_lead.mask, RELATION_HAS_PARTY | RELATION_PARTY_LEADER);
        assert!(party_lead.bits.has_party && party_lead.bits.party_leader);

        let siege_ally = compute_relation_mask(RelationMaskInput {
            siege_state: 2,
            target_siege_state: 2,
            ..Default::default()
        });
        assert_eq!(siege_ally.mask, RELATION_INSIEGE | RELATION_ALLY);
        assert!(siege_ally.bits.in_siege && siege_ally.bits.ally && !siege_ally.bits.enemy && !siege_ally.bits.attacker);

        let war_in_only = compute_relation_mask(RelationMaskInput {
            target_at_war_with_my_clan: true,
            my_clan_at_war_with_target: false,
            ..Default::default()
        });
        assert_eq!(war_in_only.mask, RELATION_1SIDED_WAR);
        assert!(war_in_only.bits.one_sided_war && !war_in_only.bits.mutual_war);

        let war_out_only = compute_relation_mask(RelationMaskInput {
            target_at_war_with_my_clan: false,
            my_clan_at_war_with_target: true,
            ..Default::default()
        });
        assert_eq!(war_out_only.mask, 0);
        assert!(!war_out_only.bits.one_sided_war && !war_out_only.bits.mutual_war);
    }

    #[test]
    fn auto_attackable_and_flag_helpers_cover_every_guard() {
        // Every individual non-attackable guard blocks even with karma/pvp_flag set.
        let base_hostile = AutoAttackableInput {
            karma: 1,
            pvp_flag: 1,
            ..Default::default()
        };
        assert!(is_auto_attackable(base_hostile));
        assert!(!is_auto_attackable(AutoAttackableInput { attacker_null: true, ..base_hostile }));
        assert!(!is_auto_attackable(AutoAttackableInput { attacker_self: true, ..base_hostile }));
        assert!(!is_auto_attackable(AutoAttackableInput { attacker_own_pet: true, ..base_hostile }));
        assert!(is_auto_attackable(AutoAttackableInput { attacker_monster: true, ..Default::default() }));
        assert!(!is_auto_attackable(AutoAttackableInput { same_party: true, ..base_hostile }));
        assert!(!is_auto_attackable(AutoAttackableInput { same_command_channel: true, ..base_hostile }));
        assert!(!is_auto_attackable(AutoAttackableInput { same_siege_side: true, ..base_hostile }));
        assert!(is_auto_attackable(AutoAttackableInput { both_pvp_zone: true, ..Default::default() }));
        assert!(!is_auto_attackable(AutoAttackableInput { same_ally: true, ..base_hostile }));

        // Individual hostility triggers and exact zero/negative boundaries.
        assert!(!is_auto_attackable(AutoAttackableInput::default()));
        assert!(is_auto_attackable(AutoAttackableInput { mutual_war: true, ..Default::default() }));
        assert!(is_auto_attackable(AutoAttackableInput { karma: 1, ..Default::default() }));
        assert!(!is_auto_attackable(AutoAttackableInput { karma: 0, ..Default::default() }));
        assert!(!is_auto_attackable(AutoAttackableInput { karma: -1, ..Default::default() }));
        assert!(is_auto_attackable(AutoAttackableInput { pvp_flag: 1, ..Default::default() }));
        assert!(!is_auto_attackable(AutoAttackableInput { pvp_flag: 0, ..Default::default() }));
        assert!(!is_auto_attackable(AutoAttackableInput { pvp_flag: -1, ..Default::default() }));

        // Flag death/restore boundaries.
        assert!(should_clear_pvp_flag_on_death(true));
        assert!(!should_clear_pvp_flag_on_death(false));
        assert_eq!(restore_pvp_flag(1000, 1000), (false, 0));
        assert_eq!(restore_pvp_flag(999, 1000), (false, 0));
        assert_eq!(restore_pvp_flag(1001, 1000), (true, 1001));

        // Gatekeeper karma access boundaries.
        let gk_neg = check_gatekeeper_karma_access(-1);
        assert!(!gk_neg.refused && gk_neg.text.is_none() && !gk_neg.action_failed && !gk_neg.adena_unchanged);
        let gk_zero = check_gatekeeper_karma_access(0);
        assert!(!gk_zero.refused && gk_zero.text.is_none());
        let gk_pos = check_gatekeeper_karma_access(1);
        assert!(gk_pos.refused && gk_pos.text == Some(GATEKEEPER_KARMA_REFUSAL_TEXT) && gk_pos.action_failed && gk_pos.adena_unchanged);

        // Town-service karma policy (`closesTowns`) refuses outside Floran and exempts Floran sanctuary.
        assert!(!check_town_service_karma_access(0, false).refused);
        assert!(!check_town_service_karma_access(0, true).refused);
        assert!(check_town_service_karma_access(240, false).refused);
        assert!(!check_town_service_karma_access(240, true).refused);

        // Peace-zone red-targetability check (both true and false).
        assert_eq!(check_peace_zone_red_targetability(0, 240, true), (true, false));
        assert_eq!(check_peace_zone_red_targetability(0, 240, false), (false, false));
    }
}
