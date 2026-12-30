#![forbid(unsafe_code)]

//! Pure C4 aggro, town-guard, target-validity, social-assist, and player
//! selection/attack decision rules.
//!
//! These helpers are the single source of truth shared between `crates/l2-server`
//! and `crates/l2-c4-conformance`. Runtime-only inputs (session maps, hot-world
//! snapshots, geodata LOS) are resolved by the caller and passed explicitly.

/// `TownGuard.AGGRO_RADIUS`: town guards engage positive-karma players within
/// 1000 units (2-D, no Z gate).
pub const TOWN_GUARD_AGGRO_RADIUS: f64 = 1000.0;

/// `SocialAggro.MAX_ASSIST_Z_DIFFERENCE`: vertical tolerance for clan assists.
pub const SOCIAL_ASSIST_MAX_Z_DIFFERENCE: f64 = 600.0;

/// Post-spawn grace delay (ms) before a newly spawned/respawned NPC responds
/// to `CLAN_ATTACKED` social assist (distinct from the `3..=7 s` auto-aggro
/// spawn grace in `SPAWN_AGGRO_DELAY_MIN_MS..=SPAWN_AGGRO_DELAY_MAX_MS` and
/// `NPC_COMBAT_START_DELAY_MS` for post-engage swing start).
pub const SOCIAL_ASSIST_SPAWN_DELAY_MS: u64 = 7_000;

/// Whether a helper NPC with recorded spawn timestamp `spawned_at_ms` has
/// cleared the C4 7-second `CLAN_ATTACKED` social-assist spawn delay at `now_ms`.
#[inline]
pub const fn social_assist_spawn_ready(now_ms: u64, spawned_at_ms: u64) -> bool {
    now_ms.saturating_sub(spawned_at_ms) >= SOCIAL_ASSIST_SPAWN_DELAY_MS
}

/// Passive Grand Boss template id (`12002`) excluded from aggro/combat engagement.
pub const PASSIVE_GRAND_BOSS_SELF_ID: u32 = 12002;

/// Scripted NPC id (`12173`) allowed to socially assist while already in combat
/// or already targeting the attacker.
pub const SOCIAL_ASSIST_SCRIPT_SELF_ID: u32 = 12173;

/// Maximum distance (2-D) to open a peddler's private store directly on second click.
pub const PRIVATE_STORE_INTERACT_RADIUS: f64 = 150.0;

const TOWN_GUARD_CITIES: [&str; 9] = [
    "gludio", "dion", "giran", "oren", "aden", "goddard", "rune", "innadril", "heine",
];

const TOWN_GUARD_ROLES: [&str; 4] = ["guard", "knight", "wizard", "cleric"];

#[inline]
fn is_ascii_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[inline]
fn is_ascii_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Classifies whether an NPC is a town guard (`aggro.town_guard`).
///
/// Matches the C4 rule:
/// - `siege_type == Some("guard")` overrides template kind and name and returns `false`.
/// - `kind == "Guard"` or exact ASCII case-insensitive name `"Guard"` returns `true`.
/// - Otherwise matches `^(Gludio|Dion|Giran|Oren|Aden|Goddard|Rune|Innadril|Heine)\b.*\b(Guard|Knight|Wizard|Cleric)\b`
///   using exact ASCII word boundaries (`[A-Za-z0-9_]`).
pub fn is_town_guard(kind: &str, name: &str, siege_type: Option<&str>) -> bool {
    if siege_type == Some("guard") {
        return false;
    }
    if kind == "Guard" {
        return true;
    }
    if name.eq_ignore_ascii_case("guard") {
        return true;
    }
    if !name.as_bytes().first().is_some_and(|&b| is_ascii_word_byte(b)) {
        return false;
    }
    // JS regex `.` (without `/s`) does not match line terminators.
    if name
        .chars()
        .any(|c| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
    {
        return false;
    }
    let mut parts = name.split(|c: char| !is_ascii_word_char(c));
    let Some(first) = parts.next() else {
        return false;
    };
    let city_match = TOWN_GUARD_CITIES
        .iter()
        .any(|city| first.eq_ignore_ascii_case(city));
    if !city_match {
        return false;
    }
    parts.any(|token| {
        !token.is_empty()
            && TOWN_GUARD_ROLES
                .iter()
                .any(|role| token.eq_ignore_ascii_case(role))
    })
}

/// Input parameters for full town-guard engagement evaluation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TownGuardEngageInput<'a> {
    pub kind: &'a str,
    pub name: &'a str,
    pub siege_type: Option<&'a str>,
    pub karma: i32,
    pub dist_sq: f64,
    pub dead: bool,
    pub in_combat: bool,
    pub los: bool,
}

/// Output of `evaluate_town_guard_engage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TownGuardEngageOutcome {
    pub is_town_guard: bool,
    pub can_engage: bool,
}

/// Evaluates whether an already-classified guard may engage a target
/// (`aggro.town_guard`, `karma.guard_engagement`).
///
/// Requires a town guard that is not a siege guard, positive karma, alive, idle
/// (not in combat), line-of-sight clear, and 2-D squared distance within
/// `TOWN_GUARD_AGGRO_RADIUS^2`. No Z gate applies.
pub fn town_guard_can_engage_flags(
    is_town_guard: bool,
    is_siege_guard: bool,
    karma: i32,
    dist_sq: f64,
    dead: bool,
    in_combat: bool,
    los: bool,
) -> bool {
    let max_sq = TOWN_GUARD_AGGRO_RADIUS * TOWN_GUARD_AGGRO_RADIUS;
    is_town_guard
        && !is_siege_guard
        && karma > 0
        && !dead
        && !in_combat
        && los
        && dist_sq.is_finite()
        && dist_sq >= 0.0
        && dist_sq <= max_sq
}

/// Classifies the NPC and evaluates town-guard engagement in one step.
pub fn evaluate_town_guard_engage(input: &TownGuardEngageInput<'_>) -> TownGuardEngageOutcome {
    let tg = is_town_guard(input.kind, input.name, input.siege_type);
    let can_engage = town_guard_can_engage_flags(
        tg,
        input.siege_type == Some("guard"),
        input.karma,
        input.dist_sq,
        input.dead,
        input.in_combat,
        input.los,
    );
    TownGuardEngageOutcome {
        is_town_guard: tg,
        can_engage,
    }
}

/// Target class for `aggro.target_validity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AggroTargetClass {
    Player,
    HotBot,
    Summon,
    Npc,
    ConfusionNpc,
    Flag,
}

/// Session/life state of an aggro candidate (`aggro.target_validity`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AggroTargetState {
    Alive,
    Dead,
    FakeDead,
    Offline,
    Stale,
}

impl AggroTargetState {
    pub fn as_reason(self) -> &'static str {
        match self {
            Self::Alive => "alive",
            Self::Dead => "dead",
            Self::FakeDead => "fake_dead",
            Self::Offline => "offline",
            Self::Stale => "stale",
        }
    }
}

/// Input parameters for `evaluate_aggro_target_validity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AggroTargetValidityInput {
    pub target_class: AggroTargetClass,
    pub state: AggroTargetState,
    pub is_self: bool,
    pub siege_guard: bool,
    pub can_guard_attack: bool,
    pub passive_grand_boss: bool,
    pub non_guard_siege_type: bool,
}

/// Result of `evaluate_aggro_target_validity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AggroTargetValidity {
    pub valid: bool,
    pub can_engage: bool,
    pub reason: &'static str,
}

/// Evaluates the C4 aggro/combat target-validity matrix (`aggro.target_validity`).
pub fn evaluate_aggro_target_validity(input: &AggroTargetValidityInput) -> AggroTargetValidity {
    if input.is_self {
        return AggroTargetValidity {
            valid: false,
            can_engage: false,
            reason: "self",
        };
    }
    if input.state != AggroTargetState::Alive {
        return AggroTargetValidity {
            valid: false,
            can_engage: false,
            reason: input.state.as_reason(),
        };
    }
    if input.non_guard_siege_type {
        return AggroTargetValidity {
            valid: false,
            can_engage: false,
            reason: "siege_type_cannot_engage",
        };
    }
    if input.passive_grand_boss {
        return AggroTargetValidity {
            valid: false,
            can_engage: false,
            reason: "passive_grand_boss_12002",
        };
    }
    if input.target_class == AggroTargetClass::Npc {
        return AggroTargetValidity {
            valid: false,
            can_engage: false,
            reason: "ordinary_npc_not_target",
        };
    }
    if input.target_class == AggroTargetClass::ConfusionNpc {
        return AggroTargetValidity {
            valid: true,
            can_engage: false,
            reason: "confusion_target_uses_npc_damage_path",
        };
    }
    if input.siege_guard {
        return AggroTargetValidity {
            valid: input.can_guard_attack,
            can_engage: input.can_guard_attack,
            reason: if input.can_guard_attack {
                "siege_guard_allowed"
            } else {
                "can_guard_attack_false"
            },
        };
    }
    if input.target_class == AggroTargetClass::Flag {
        return AggroTargetValidity {
            valid: false,
            can_engage: false,
            reason: "ordinary_npc_not_target",
        };
    }
    AggroTargetValidity {
        valid: true,
        can_engage: true,
        reason: "valid_playable_target",
    }
}

/// Input parameters for `can_social_assist` (`aggro.social_assist`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SocialAssistInput<'a> {
    pub helper_id: i64,
    pub attacked_id: i64,
    pub helper_is_attacked: bool,
    pub helper_attackable: bool,
    pub helper_dead: bool,
    pub helper_in_combat: bool,
    pub script_call: bool,
    pub helper_clan: &'a str,
    pub attacked_clan: &'a str,
    pub helper_dest_id: i64,
    pub attacker_id: i64,
    pub dx: f64,
    pub dy: f64,
    pub dz: f64,
    pub radius: f64,
    pub los: bool,
}

/// Returns `true` when two comma-separated NPC clan lists share at least one
/// non-empty clan name (whitespace trimmed). Zero heap allocations.
#[inline]
fn clans_overlap(helper_clan: &str, attacked_clan: &str) -> bool {
    let helper_trim = helper_clan.trim();
    let attacked_trim = attacked_clan.trim();
    if helper_trim.is_empty() || attacked_trim.is_empty() {
        return false;
    }
    if !helper_trim.contains(',') && !attacked_trim.contains(',') {
        return helper_trim == attacked_trim;
    }
    for h in helper_trim.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        for a in attacked_trim
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if h == a {
                return true;
            }
        }
    }
    false
}

/// Evaluates whether a helper NPC joins a same-clan social assist (`aggro.social_assist`).
pub fn can_social_assist(input: &SocialAssistInput<'_>) -> bool {
    if input.helper_is_attacked || input.helper_id == input.attacked_id {
        return false;
    }
    if !input.helper_attackable || input.helper_dead {
        return false;
    }
    if !input.script_call && input.helper_in_combat {
        return false;
    }
    if !clans_overlap(input.helper_clan, input.attacked_clan) {
        return false;
    }
    if !input.script_call && input.attacker_id != 0 && input.helper_dest_id == input.attacker_id {
        return false;
    }
    if !input.radius.is_finite()
        || input.radius <= 0.0
        || !input.dx.is_finite()
        || !input.dy.is_finite()
        || !input.dz.is_finite()
    {
        return false;
    }
    if input.dx.hypot(input.dy) > input.radius {
        return false;
    }
    if input.dz.abs() > SOCIAL_ASSIST_MAX_Z_DIFFERENCE {
        return false;
    }
    input.los
}

/// Object class for `evaluate_player_click` (`targeting.player_select_attack`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerClickTarget {
    Npc,
    Player,
    Bot,
    Peddler,
    Item,
    Merchant,
    Unknown,
}

/// Selection outcome for `evaluate_player_click` (`targeting.player_select_attack`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerClickAction {
    Select,
    AttackRequest,
    Pickup,
    OpenStore,
    ApproachOrRefuse,
    OpenMerchant,
    ActionFailedAndDeleteObject,
}

impl PlayerClickAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Select => "select",
            Self::AttackRequest => "attack_request",
            Self::Pickup => "pickup",
            Self::OpenStore => "open_store",
            Self::ApproachOrRefuse => "approach_or_refuse",
            Self::OpenMerchant => "open_merchant",
            Self::ActionFailedAndDeleteObject => "action_failed_and_delete_object",
        }
    }

    pub fn packets(self) -> Option<&'static [&'static str]> {
        match self {
            Self::Select => Some(&["DestSelected"]),
            Self::AttackRequest => Some(&["AttackRequest"]),
            Self::ActionFailedAndDeleteObject => Some(&["ActionFailed", "DeleteObject"]),
            _ => None,
        }
    }
}

/// Decides what a player click (`Action`) does (`targeting.player_select_attack`).
pub fn evaluate_player_click(
    click_count: u32,
    target: PlayerClickTarget,
    same_target: bool,
    distance: Option<f64>,
) -> PlayerClickAction {
    if target == PlayerClickTarget::Unknown {
        return PlayerClickAction::ActionFailedAndDeleteObject;
    }
    if click_count <= 1 || !same_target {
        return PlayerClickAction::Select;
    }
    match target {
        PlayerClickTarget::Npc | PlayerClickTarget::Player | PlayerClickTarget::Bot => {
            PlayerClickAction::AttackRequest
        }
        PlayerClickTarget::Peddler => {
            if distance.is_some_and(|d| {
                d.is_finite() && d >= 0.0 && d <= PRIVATE_STORE_INTERACT_RADIUS
            }) {
                PlayerClickAction::OpenStore
            } else {
                PlayerClickAction::ApproachOrRefuse
            }
        }
        PlayerClickTarget::Item => PlayerClickAction::Pickup,
        PlayerClickTarget::Merchant => PlayerClickAction::OpenMerchant,
        PlayerClickTarget::Unknown => PlayerClickAction::ActionFailedAndDeleteObject,
    }
}

/// Decision outcome for `evaluate_attack_request` (`targeting.player_select_attack`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttackRequestDecision {
    Ignore,
    Reject,
    QueueAttack,
    AttackFromAuthoritativePosition,
    ActionFailed,
    StopAutomationAndAttack,
}

impl AttackRequestDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ignore => "ignore",
            Self::Reject => "reject",
            Self::QueueAttack => "queue_attack",
            Self::AttackFromAuthoritativePosition => "attack_from_authoritative_position",
            Self::ActionFailed => "action_failed",
            Self::StopAutomationAndAttack => "stop_automation_and_attack",
        }
    }
}

/// Input gates for `evaluate_attack_request` (`targeting.player_select_attack`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttackRequestGate {
    pub target_dead: bool,
    pub can_attack: bool,
    pub blocked: bool,
    pub rooted: bool,
    pub in_range: bool,
    pub same_melee_target: bool,
}

/// Evaluates the C4 `AttackRequest` decision order (`targeting.player_select_attack`).
pub fn evaluate_attack_request(gate: &AttackRequestGate) -> AttackRequestDecision {
    if gate.target_dead {
        return AttackRequestDecision::Ignore;
    }
    if !gate.can_attack {
        return AttackRequestDecision::Reject;
    }
    if gate.blocked {
        return AttackRequestDecision::QueueAttack;
    }
    if gate.rooted {
        return if gate.in_range {
            AttackRequestDecision::AttackFromAuthoritativePosition
        } else {
            AttackRequestDecision::ActionFailed
        };
    }
    if gate.same_melee_target {
        return AttackRequestDecision::ActionFailed;
    }
    AttackRequestDecision::StopAutomationAndAttack
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn town_guard_classification_and_word_boundaries() {
        assert!(is_town_guard("Guard", "Some NPC", None));
        assert!(is_town_guard("Citizen", "Guard", None));
        assert!(is_town_guard("Citizen", "guard", None));
        assert!(is_town_guard("Citizen", "Giran Guard", None));
        assert!(is_town_guard("Citizen", "Giran Knight", None));
        assert!(is_town_guard("Citizen", "Gludio Wizard", None));
        assert!(is_town_guard("Citizen", "Aden Cleric", None));
        assert!(is_town_guard("Citizen", "Giran Guard Captain", None));
        assert!(is_town_guard("Citizen", "Rune-Guard", None));
        // Negative controls: word boundary and siege guard override.
        assert!(!is_town_guard("Citizen", "Guardian", None));
        assert!(!is_town_guard("Citizen", "Giran Merchant", None));
        assert!(!is_town_guard("Citizen", "Giranian Guard", None));
        assert!(!is_town_guard("Citizen", "Giran_Guard", None));
        assert!(!is_town_guard("Citizen", " Giran Guard", None));
        assert!(!is_town_guard("Citizen", "Giran\nGuard", None));
        assert!(!is_town_guard("Citizen", "Giran\rGuard", None));
        assert!(!is_town_guard("Guard", "Giran Guard", Some("guard")));
    }

    #[test]
    fn town_guard_engagement_boundaries() {
        let base = TownGuardEngageInput {
            kind: "Citizen",
            name: "Giran Guard",
            siege_type: None,
            karma: 240,
            dist_sq: 1000.0 * 1000.0,
            dead: false,
            in_combat: false,
            los: true,
        };
        assert_eq!(
            evaluate_town_guard_engage(&base),
            TownGuardEngageOutcome {
                is_town_guard: true,
                can_engage: true,
            }
        );
        assert!(!evaluate_town_guard_engage(&TownGuardEngageInput {
            dist_sq: 1001.0 * 1001.0,
            ..base
        })
        .can_engage);
        assert!(!evaluate_town_guard_engage(&TownGuardEngageInput {
            karma: 0,
            ..base
        })
        .can_engage);
        assert!(!evaluate_town_guard_engage(&TownGuardEngageInput {
            dist_sq: f64::NAN,
            ..base
        })
        .can_engage);
        assert!(!evaluate_town_guard_engage(&TownGuardEngageInput {
            dist_sq: -1.0,
            ..base
        })
        .can_engage);
        assert!(!town_guard_can_engage_flags(true, true, 240, 10.0, false, false, true));
        assert!(!evaluate_town_guard_engage(&TownGuardEngageInput {
            dead: true,
            ..base
        })
        .can_engage);
        assert!(!evaluate_town_guard_engage(&TownGuardEngageInput {
            in_combat: true,
            ..base
        })
        .can_engage);
        assert!(!evaluate_town_guard_engage(&TownGuardEngageInput {
            los: false,
            ..base
        })
        .can_engage);
    }

    #[test]
    fn aggro_target_validity_precedence_and_flag_guard() {
        let base = AggroTargetValidityInput {
            target_class: AggroTargetClass::Player,
            state: AggroTargetState::Alive,
            is_self: false,
            siege_guard: false,
            can_guard_attack: false,
            passive_grand_boss: false,
            non_guard_siege_type: false,
        };
        assert_eq!(
            evaluate_aggro_target_validity(&base),
            AggroTargetValidity {
                valid: true,
                can_engage: true,
                reason: "valid_playable_target",
            }
        );
        assert_eq!(
            evaluate_aggro_target_validity(&AggroTargetValidityInput {
                is_self: true,
                state: AggroTargetState::Dead,
                ..base
            })
            .reason,
            "self"
        );
        assert_eq!(
            evaluate_aggro_target_validity(&AggroTargetValidityInput {
                state: AggroTargetState::FakeDead,
                non_guard_siege_type: true,
                ..base
            })
            .reason,
            "fake_dead"
        );
        assert_eq!(
            evaluate_aggro_target_validity(&AggroTargetValidityInput {
                non_guard_siege_type: true,
                passive_grand_boss: true,
                ..base
            })
            .reason,
            "siege_type_cannot_engage"
        );
        assert_eq!(
            evaluate_aggro_target_validity(&AggroTargetValidityInput {
                passive_grand_boss: true,
                target_class: AggroTargetClass::Npc,
                ..base
            })
            .reason,
            "passive_grand_boss_12002"
        );
        assert_eq!(
            evaluate_aggro_target_validity(&AggroTargetValidityInput {
                target_class: AggroTargetClass::ConfusionNpc,
                ..base
            }),
            AggroTargetValidity {
                valid: true,
                can_engage: false,
                reason: "confusion_target_uses_npc_damage_path",
            }
        );
        // Non-siege-guard cannot target a siege flag.
        assert_eq!(
            evaluate_aggro_target_validity(&AggroTargetValidityInput {
                target_class: AggroTargetClass::Flag,
                ..base
            }),
            AggroTargetValidity {
                valid: false,
                can_engage: false,
                reason: "ordinary_npc_not_target",
            }
        );
        assert_eq!(
            evaluate_aggro_target_validity(&AggroTargetValidityInput {
                target_class: AggroTargetClass::Flag,
                siege_guard: true,
                can_guard_attack: true,
                ..base
            }),
            AggroTargetValidity {
                valid: true,
                can_engage: true,
                reason: "siege_guard_allowed",
            }
        );
        assert_eq!(
            evaluate_aggro_target_validity(&AggroTargetValidityInput {
                siege_guard: true,
                can_guard_attack: false,
                ..base
            })
            .reason,
            "can_guard_attack_false"
        );
    }

    #[test]
    fn social_assist_boundaries_and_script_override() {
        let base = SocialAssistInput {
            helper_id: 2,
            attacked_id: 1,
            helper_is_attacked: false,
            helper_attackable: true,
            helper_dead: false,
            helper_in_combat: false,
            script_call: false,
            helper_clan: "orc",
            attacked_clan: "orc",
            helper_dest_id: 0,
            attacker_id: 10,
            dx: 300.0,
            dy: 0.0,
            dz: 600.0,
            radius: 300.0,
            los: true,
        };
        assert!(can_social_assist(&base));
        assert!(!can_social_assist(&SocialAssistInput { dx: 301.0, ..base }));
        assert!(!can_social_assist(&SocialAssistInput { dz: 601.0, ..base }));
        assert!(!can_social_assist(&SocialAssistInput { dz: -601.0, ..base }));
        assert!(!can_social_assist(&SocialAssistInput { helper_clan: "", attacked_clan: "", ..base }));
        assert!(!can_social_assist(&SocialAssistInput { helper_clan: " , ", attacked_clan: " , ", ..base }));
        assert!(can_social_assist(&SocialAssistInput {
            helper_clan: "door_clan, dion_siege_clan",
            attacked_clan: "door_clan",
            ..base
        }));
        assert!(can_social_assist(&SocialAssistInput {
            helper_clan: "Door, Dion Siege",
            attacked_clan: "Door, Gludio Siege",
            ..base
        }));
        assert!(can_social_assist(&SocialAssistInput {
            helper_clan: "orc_clan, goblin_clan",
            attacked_clan: "goblin_clan, lizard_clan",
            ..base
        }));
        assert!(can_social_assist(&SocialAssistInput {
            helper_clan: "Ol Mahum",
            attacked_clan: "Ol Mahum",
            ..base
        }));
        assert!(!can_social_assist(&SocialAssistInput {
            helper_clan: "door_clan, dion_siege_clan",
            attacked_clan: "door",
            ..base
        }));
        assert!(!can_social_assist(&SocialAssistInput {
            helper_clan: "Ol Mahum",
            attacked_clan: "Mahum",
            ..base
        }));
        assert!(!can_social_assist(&SocialAssistInput {
            helper_clan: "door_clan, dion_siege_clan",
            attacked_clan: "giran_siege_clan",
            ..base
        }));
        assert!(!can_social_assist(&SocialAssistInput { radius: f64::NAN, ..base }));
        assert!(!can_social_assist(&SocialAssistInput { radius: 0.0, ..base }));
        assert!(!can_social_assist(&SocialAssistInput { helper_in_combat: true, ..base }));
        assert!(can_social_assist(&SocialAssistInput {
            helper_in_combat: true,
            helper_dest_id: 10,
            script_call: true,
            ..base
        }));
        assert!(!can_social_assist(&SocialAssistInput {
            helper_dest_id: 10,
            script_call: false,
            ..base
        }));
        assert_eq!(SOCIAL_ASSIST_SPAWN_DELAY_MS, 7_000);
        assert!(!social_assist_spawn_ready(6_999, 0));
        assert!(social_assist_spawn_ready(7_000, 0));
        assert!(!social_assist_spawn_ready(16_999, 10_000));
        assert!(social_assist_spawn_ready(17_000, 10_000));
        assert!(!social_assist_spawn_ready(5_000, 10_000));
    }

    #[test]
    fn click_and_attack_request_decisions() {
        assert_eq!(
            evaluate_player_click(1, PlayerClickTarget::Unknown, false, None),
            PlayerClickAction::ActionFailedAndDeleteObject
        );
        assert_eq!(
            evaluate_player_click(1, PlayerClickTarget::Npc, false, None),
            PlayerClickAction::Select
        );
        assert_eq!(
            evaluate_player_click(2, PlayerClickTarget::Npc, true, None),
            PlayerClickAction::AttackRequest
        );
        assert_eq!(
            evaluate_player_click(2, PlayerClickTarget::Npc, false, None),
            PlayerClickAction::Select
        );
        assert_eq!(
            evaluate_player_click(2, PlayerClickTarget::Peddler, true, Some(150.0)),
            PlayerClickAction::OpenStore
        );
        assert_eq!(
            evaluate_player_click(2, PlayerClickTarget::Peddler, true, Some(151.0)),
            PlayerClickAction::ApproachOrRefuse
        );
        assert_eq!(
            evaluate_player_click(2, PlayerClickTarget::Peddler, true, Some(-1.0)),
            PlayerClickAction::ApproachOrRefuse
        );
        assert_eq!(
            evaluate_player_click(2, PlayerClickTarget::Peddler, true, Some(f64::NAN)),
            PlayerClickAction::ApproachOrRefuse
        );
        assert_eq!(
            evaluate_player_click(2, PlayerClickTarget::Item, true, None),
            PlayerClickAction::Pickup
        );
        assert_eq!(
            evaluate_player_click(2, PlayerClickTarget::Merchant, true, None),
            PlayerClickAction::OpenMerchant
        );

        let neutral = AttackRequestGate {
            target_dead: false,
            can_attack: true,
            blocked: false,
            rooted: false,
            in_range: true,
            same_melee_target: false,
        };
        assert_eq!(
            evaluate_attack_request(&neutral),
            AttackRequestDecision::StopAutomationAndAttack
        );
        assert_eq!(
            evaluate_attack_request(&AttackRequestGate {
                target_dead: true,
                can_attack: false,
                ..neutral
            }),
            AttackRequestDecision::Ignore
        );
        assert_eq!(
            evaluate_attack_request(&AttackRequestGate {
                can_attack: false,
                blocked: true,
                ..neutral
            }),
            AttackRequestDecision::Reject
        );
        assert_eq!(
            evaluate_attack_request(&AttackRequestGate {
                blocked: true,
                rooted: true,
                ..neutral
            }),
            AttackRequestDecision::QueueAttack
        );
        assert_eq!(
            evaluate_attack_request(&AttackRequestGate {
                rooted: true,
                in_range: true,
                ..neutral
            }),
            AttackRequestDecision::AttackFromAuthoritativePosition
        );
        assert_eq!(
            evaluate_attack_request(&AttackRequestGate {
                rooted: true,
                in_range: false,
                ..neutral
            }),
            AttackRequestDecision::ActionFailed
        );
        assert_eq!(
            evaluate_attack_request(&AttackRequestGate {
                same_melee_target: true,
                ..neutral
            }),
            AttackRequestDecision::ActionFailed
        );
    }

    #[test]
    fn festival_swarm_aggro_matches_c4() {
        let base = AggroDetectionInput {
            hostile: true,
            town_guard: false,
            dead: false,
            in_combat: false,
            eligible: true,
            silent: false,
            raid_boss: false,
            siege_guard: false,
            festival_active: true,
            festival_member: true,
            festival_swarm: false,
            base_range: 500.0,
            attack_range: None,
            horizontal: 500.0,
            dz: 0.0,
            los: true,
        };
        assert!(evaluate_festival_swarm_aggro(&base));
        assert!(!evaluate_festival_swarm_aggro(&AggroDetectionInput {
            festival_member: false,
            festival_swarm: true,
            horizontal: 100.0,
            ..base
        }));
        assert!(evaluate_festival_swarm_aggro(&AggroDetectionInput {
            festival_swarm: true,
            horizontal: 1200.0,
            ..base
        }));
        assert!(!evaluate_festival_swarm_aggro(&AggroDetectionInput {
            festival_swarm: true,
            horizontal: 1201.0,
            ..base
        }));
        assert!(!evaluate_festival_swarm_aggro(&AggroDetectionInput {
            horizontal: f64::NAN,
            ..base
        }));
    }

    #[test]
    fn spawn_aggro_delay_matches_c4_3_to_7s() {
        let delays: Vec<u64> = (0..5).map(sample_spawn_aggro_delay_ms).collect();
        assert_eq!(delays, vec![3_000, 4_000, 5_000, 6_000, 7_000]);
        assert_eq!(sample_spawn_aggro_delay_ms(5), SPAWN_AGGRO_DELAY_MIN_MS);
        assert_eq!(sample_spawn_aggro_delay_ms(9), SPAWN_AGGRO_DELAY_MAX_MS);

        assert!(!spawn_aggro_eligible_with_delay(0, 2_999, 3_000));
        assert!(spawn_aggro_eligible_with_delay(0, 3_000, 3_000));
        assert!(!spawn_aggro_eligible_with_delay(0, 6_999, 7_000));
        assert!(spawn_aggro_eligible_with_delay(0, 7_000, 7_000));
        assert!(!spawn_aggro_eligible_with_delay(5_000, 7_999, 3_000));
        assert!(spawn_aggro_eligible_with_delay(5_000, 8_000, 3_000));
        assert!(!spawn_aggro_eligible_with_delay(5_000, 11_999, 7_000));
        assert!(spawn_aggro_eligible_with_delay(5_000, 12_000, 7_000));
        assert!(!spawn_aggro_eligible_with_delay(u64::MAX - 100, u64::MAX - 1, 3_000));
        assert!(spawn_aggro_eligible_with_delay(u64::MAX - 100, u64::MAX, 3_000));
    }
}

/// Default hostile NPC aggro range when no template override is present.
pub const DEFAULT_HOSTILE_AGGRO_RANGE: f64 = 500.0;
/// Outer spatial scan radius used by auto-aggro sweeps.
pub const AGGRO_SCAN_RADIUS: f64 = 1200.0;
/// Minimum post-spawn grace delay (ms) before a hostile NPC may auto-aggro.
/// Matches the default discrete `3..=7 s` window (`(roll % 5 + 3) * 1000`).
pub const SPAWN_AGGRO_DELAY_MIN_MS: u64 = 3_000;
/// Maximum post-spawn grace delay (ms) before a hostile NPC may auto-aggro.
pub const SPAWN_AGGRO_DELAY_MAX_MS: u64 = 7_000;
/// Number of discrete 1-second buckets in the default `3..=7 s` spawn aggro grace.
pub const SPAWN_AGGRO_DELAY_BUCKETS: u32 = 5;

/// Maps an integer RNG roll into the discrete C4 spawn aggro grace window
/// `{3000, 4000, 5000, 6000, 7000}` ms.
#[inline]
pub const fn sample_spawn_aggro_delay_ms(roll: u32) -> u64 {
    let delay = SPAWN_AGGRO_DELAY_MIN_MS + ((roll % SPAWN_AGGRO_DELAY_BUCKETS) as u64) * 1_000;
    if delay > SPAWN_AGGRO_DELAY_MAX_MS {
        SPAWN_AGGRO_DELAY_MAX_MS
    } else {
        delay
    }
}

/// Whether a newly spawned attackable with `spawn_at_ms` and sampled `delay_ms`
/// has cleared its spawn aggro grace at `now_ms`.
#[inline]
pub const fn spawn_aggro_eligible_with_delay(spawn_at_ms: u64, now_ms: u64, delay_ms: u64) -> bool {
    spawn_at_ms.saturating_add(delay_ms) <= now_ms
}
/// Seven Signs Festival swarm aggro detection range.
pub const FESTIVAL_SWARM_AGGRO_RANGE: f64 = 1200.0;
/// Normal NPC vertical aggro tolerance.
pub const NORMAL_AGGRO_MAX_Z: f64 = 400.0;
/// Radius within which a siege guard detects a Silent Move target.
pub const SILENT_SIEGE_GUARD_RADIUS: f64 = 250.0;

/// Full input struct for `evaluate_festival_swarm_aggro` (`aggro.festival_swarm`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AggroDetectionInput {
    pub hostile: bool,
    pub town_guard: bool,
    pub dead: bool,
    pub in_combat: bool,
    pub eligible: bool,
    pub silent: bool,
    pub raid_boss: bool,
    pub siege_guard: bool,
    pub festival_active: bool,
    pub festival_member: bool,
    pub festival_swarm: bool,
    pub base_range: f64,
    pub attack_range: Option<f64>,
    pub horizontal: f64,
    pub dz: f64,
    pub los: bool,
}

/// Evaluates `C4Spec.WorldRules.aggroEngages` for festival/swarm aggro detection.
#[inline]
pub fn evaluate_festival_swarm_aggro(input: &AggroDetectionInput) -> bool {
    if !input.hostile || input.town_guard || input.dead || input.in_combat || !input.eligible {
        return false;
    }
    if !input.base_range.is_finite()
        || input.base_range < 0.0
        || !input.horizontal.is_finite()
        || input.horizontal < 0.0
        || !input.dz.is_finite()
    {
        return false;
    }
    let horizontal_sq = input.horizontal * input.horizontal;
    let mut range = input.base_range;
    if input.festival_active {
        if !input.festival_member {
            return false;
        }
        if input.festival_swarm {
            range = FESTIVAL_SWARM_AGGRO_RANGE;
        }
    }
    if input.siege_guard {
        if let Some(ar) = input.attack_range {
            if !ar.is_finite() || ar < 0.0 {
                return false;
            }
            range = ar;
        }
        let dist3_sq = horizontal_sq + input.dz * input.dz;
        let range_sq = range * range;
        if !dist3_sq.is_finite() || !range_sq.is_finite() || dist3_sq > range_sq {
            return false;
        }
    } else {
        let range_sq = range * range;
        if !horizontal_sq.is_finite()
            || !range_sq.is_finite()
            || horizontal_sq > range_sq
            || input.dz.abs() > NORMAL_AGGRO_MAX_Z
        {
            return false;
        }
    }
    if input.silent
        && !input.raid_boss
        && (!input.siege_guard
            || horizontal_sq > SILENT_SIEGE_GUARD_RADIUS * SILENT_SIEGE_GUARD_RADIUS)
    {
        return false;
    }
    input.los
}
