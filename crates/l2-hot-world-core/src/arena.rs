#![forbid(unsafe_code)]

//! Pure-safe C4 Giran Arena duel rules (`arena.buff_eligibility`,
//! `arena.combat_isolation`, `arena.duel_state_machine`).

/// Maximum distance from the Giran Arena manager NPC to open the dialog.
pub const ARENA_MANAGER_MAX_DISTANCE: f64 = 250.0;

/// Prepare-phase timeout in milliseconds (10 minutes).
pub const ARENA_PREPARE_TIMEOUT_MS: i64 = 600_000;

/// Refusal message when a second duel is requested while the arena is busy.
pub const ARENA_OCCUPIED_REFUSAL: &str = "The Giran arena is occupied";

/// Flags describing a candidate self-buff skill for arena buff mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArenaBuffInput {
    pub passive: bool,
    pub not_used_in_c4: bool,
    pub self_target: bool,
    pub buff_effect: bool,
    pub effect_or_heal_pct: bool,
    pub toggle: bool,
    pub self_effect: bool,
    pub condition: bool,
    pub possession: bool,
    pub dagger_focus: bool,
    pub bad_stat: bool,
    pub duration_positive: bool,
    pub has_bonus: bool,
}

/// Evaluates whether a skill qualifies for automatic Giran Arena buffing.
#[inline]
pub fn is_arena_buff_eligible(input: &ArenaBuffInput) -> bool {
    !input.passive
        && !input.not_used_in_c4
        && input.self_target
        && input.buff_effect
        && input.effect_or_heal_pct
        && !input.toggle
        && !input.self_effect
        && !input.condition
        && !input.possession
        && !input.dagger_focus
        && !input.bad_stat
        && input.duration_positive
        && input.has_bonus
}

/// Giran Arena duel lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArenaDuelState {
    None,
    Prepared,
    Ready,
    Fighting,
    Finished,
}

impl ArenaDuelState {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "NONE" => Some(Self::None),
            "PREPARED" => Some(Self::Prepared),
            "READY" => Some(Self::Ready),
            "FIGHTING" => Some(Self::Fighting),
            "FINISHED" => Some(Self::Finished),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::Prepared => "PREPARED",
            Self::Ready => "READY",
            Self::Fighting => "FIGHTING",
            Self::Finished => "FINISHED",
        }
    }
}

/// Giran Arena duel transition trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArenaDuelAction {
    Select,
    Enter,
    Go,
    Leave,
    Timeout,
    BotDeath,
    PlayerDeath,
    Release,
}

impl ArenaDuelAction {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "select" => Some(Self::Select),
            "enter" => Some(Self::Enter),
            "go" => Some(Self::Go),
            "leave" => Some(Self::Leave),
            "timeout" => Some(Self::Timeout),
            "botDeath" => Some(Self::BotDeath),
            "playerDeath" => Some(Self::PlayerDeath),
            "release" => Some(Self::Release),
            _ => None,
        }
    }
}

/// Pure transition table for the Giran Arena duel state machine.
#[inline]
pub fn arena_duel_transition(
    state: ArenaDuelState,
    action: ArenaDuelAction,
) -> Option<ArenaDuelState> {
    use ArenaDuelAction::*;
    use ArenaDuelState::*;
    match (state, action) {
        (None, Select) => Some(Prepared),
        (Prepared, Enter) => Some(Ready),
        (Prepared, Leave) | (Prepared, Timeout) => Some(None),
        (Ready, Go) => Some(Fighting),
        (Ready, Leave) => Some(None),
        (Fighting, BotDeath) => Some(Ready),
        (Fighting, PlayerDeath) => Some(Finished),
        (Fighting, Leave) => Some(None),
        (Finished, Release) => Some(None),
        _ => Option::None,
    }
}

/// Selects a duel candidate if the arena is idle; otherwise keeps the active duel.
#[inline]
pub fn try_select_arena_duel(
    active_duel: Option<i64>,
    candidate: i64,
) -> (Option<i64>, Option<&'static str>) {
    match active_duel {
        Some(active) => (Some(active), Some(ARENA_OCCUPIED_REFUSAL)),
        None => (Some(candidate), None),
    }
}

/// Whether a player may interact with the Giran Arena manager NPC.
#[inline]
pub fn can_use_arena_manager(in_arena: bool, distance: f64) -> bool {
    !in_arena && distance.is_finite() && (0.0..=ARENA_MANAGER_MAX_DISTANCE).contains(&distance)
}

/// Whether the player may pick an arena buff mode before entering.
#[inline]
pub fn can_choose_arena_buff_mode(state: ArenaDuelState, entered_arena: bool) -> bool {
    state == ArenaDuelState::Prepared && !entered_arena
}

/// Whether the arena manager may heal the player before entering.
#[inline]
pub fn arena_manager_heal_allowed(state: ArenaDuelState, entered_arena: bool) -> bool {
    state == ArenaDuelState::Prepared && !entered_arena
}

/// Whether the arena prepare timeout fires (strictly after `600_000` ms).
#[inline]
pub fn arena_prepare_timeout_fires(state: ArenaDuelState, elapsed_ms: i64) -> bool {
    state == ArenaDuelState::Prepared && elapsed_ms > ARENA_PREPARE_TIMEOUT_MS
}

/// Outcome of a participant death during an active `Fighting` Giran Arena duel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArenaDeathOutcome {
    pub next_state: Option<ArenaDuelState>,
    pub arena_death: bool,
    pub bot_survives: bool,
    pub bot_revived: bool,
}

/// Evaluates arena duel state and survival flags on player death or bot death.
#[inline]
pub fn evaluate_arena_duel_death(player_dies: bool) -> ArenaDeathOutcome {
    if player_dies {
        ArenaDeathOutcome {
            next_state: arena_duel_transition(
                ArenaDuelState::Fighting,
                ArenaDuelAction::PlayerDeath,
            ),
            arena_death: true,
            bot_survives: true,
            bot_revived: false,
        }
    } else {
        ArenaDeathOutcome {
            next_state: arena_duel_transition(
                ArenaDuelState::Fighting,
                ArenaDuelAction::BotDeath,
            ),
            arena_death: false,
            bot_survives: false,
            bot_revived: true,
        }
    }
}

/// Inputs for pairwise Giran Arena combat isolation checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArenaInteractionInput {
    pub duel_active: bool,
    pub state: ArenaDuelState,
    pub entered: bool,
    pub a_arena_participant: bool,
    pub b_arena_participant: bool,
    pub a_resolves: bool,
    pub b_resolves: bool,
    pub a_ephemeral: bool,
    pub b_ephemeral: bool,
    pub a_eq_b: bool,
}

/// Returns `(can_interact, suppress_consequences)` for an actor pair.
#[inline]
pub fn evaluate_arena_combat_isolation(input: &ArenaInteractionInput) -> (bool, bool) {
    let any_ephemeral = input.a_ephemeral || input.b_ephemeral;
    let both_participants = input.a_arena_participant && input.b_arena_participant;
    let both_resolve = input.a_resolves && input.b_resolves;
    let suppress_consequences =
        input.duel_active && both_participants && both_resolve && !input.a_eq_b;

    if input.a_eq_b {
        return (false, false);
    }
    if !input.duel_active {
        if input.a_arena_participant || input.b_arena_participant {
            return (false, false);
        }
        return (true, false);
    }
    if input.state == ArenaDuelState::Prepared && !input.entered {
        if !both_participants && !any_ephemeral {
            return (true, false);
        }
        return (false, suppress_consequences);
    }
    if input.state == ArenaDuelState::Fighting
        && input.entered
        && both_participants
        && both_resolve
    {
        return (true, true);
    }
    (false, suppress_consequences)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arena_buff_eligibility_rejects_every_exclusion_flag() {
        let base = ArenaBuffInput {
            self_target: true,
            buff_effect: true,
            effect_or_heal_pct: true,
            duration_positive: true,
            has_bonus: true,
            ..Default::default()
        };
        assert!(is_arena_buff_eligible(&base));
        assert!(!is_arena_buff_eligible(&ArenaBuffInput { passive: true, ..base }));
        assert!(!is_arena_buff_eligible(&ArenaBuffInput { not_used_in_c4: true, ..base }));
        assert!(!is_arena_buff_eligible(&ArenaBuffInput { self_target: false, ..base }));
        assert!(!is_arena_buff_eligible(&ArenaBuffInput { buff_effect: false, ..base }));
        assert!(!is_arena_buff_eligible(&ArenaBuffInput { effect_or_heal_pct: false, ..base }));
        assert!(!is_arena_buff_eligible(&ArenaBuffInput { toggle: true, ..base }));
        assert!(!is_arena_buff_eligible(&ArenaBuffInput { self_effect: true, ..base }));
        assert!(!is_arena_buff_eligible(&ArenaBuffInput { condition: true, ..base }));
        assert!(!is_arena_buff_eligible(&ArenaBuffInput { possession: true, ..base }));
        assert!(!is_arena_buff_eligible(&ArenaBuffInput { dagger_focus: true, ..base }));
        assert!(!is_arena_buff_eligible(&ArenaBuffInput { bad_stat: true, ..base }));
        assert!(!is_arena_buff_eligible(&ArenaBuffInput { duration_positive: false, ..base }));
        assert!(!is_arena_buff_eligible(&ArenaBuffInput { has_bonus: false, ..base }));
    }

    #[test]
    fn arena_duel_state_machine_and_isolation_match_c4() {
        use ArenaDuelAction::*;
        use ArenaDuelState::*;
        assert_eq!(arena_duel_transition(None, Select), Some(Prepared));
        assert_eq!(arena_duel_transition(Prepared, Enter), Some(Ready));
        assert_eq!(arena_duel_transition(Ready, Go), Some(Fighting));
        assert_eq!(arena_duel_transition(Fighting, BotDeath), Some(Ready));
        assert_eq!(arena_duel_transition(Fighting, PlayerDeath), Some(Finished));
        assert_eq!(arena_duel_transition(Finished, Release), Some(None));
        assert_eq!(arena_duel_transition(Ready, Timeout), Option::None);
        assert_eq!(arena_duel_transition(Fighting, Timeout), Option::None);

        assert_eq!(try_select_arena_duel(Option::None, 9), (Some(9), Option::None));
        assert_eq!(try_select_arena_duel(Some(7), 9), (Some(7), Some(ARENA_OCCUPIED_REFUSAL)));

        assert!(can_use_arena_manager(false, 250.0));
        assert!(!can_use_arena_manager(false, 251.0));
        assert!(!can_use_arena_manager(true, 100.0));
        assert!(!can_use_arena_manager(false, f64::NAN));
        assert!(!can_use_arena_manager(false, -1.0));

        assert!(!arena_prepare_timeout_fires(Prepared, 600_000));
        assert!(arena_prepare_timeout_fires(Prepared, 600_001));
        assert!(!arena_prepare_timeout_fires(Fighting, 600_001));

        assert_eq!(
            evaluate_arena_combat_isolation(&ArenaInteractionInput {
                duel_active: true,
                state: Fighting,
                entered: true,
                a_arena_participant: true,
                b_arena_participant: true,
                a_resolves: true,
                b_resolves: true,
                a_ephemeral: false,
                b_ephemeral: true,
                a_eq_b: false,
            }),
            (true, true)
        );
        assert_eq!(
            evaluate_arena_combat_isolation(&ArenaInteractionInput {
                duel_active: true,
                state: Fighting,
                entered: true,
                a_arena_participant: true,
                b_arena_participant: false,
                a_resolves: true,
                b_resolves: false,
                a_ephemeral: false,
                b_ephemeral: false,
                a_eq_b: false,
            }),
            (false, false)
        );
    }
}
