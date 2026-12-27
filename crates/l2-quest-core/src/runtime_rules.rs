//! Pure-safe, zero-dependency C4 quest runtime transition, transfer, hook
//! dispatch, talk selection, spawn ownership, and bypass-gating rules.

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;

/// Canonical quest hook dispatch order (`C4Spec/QuestFlow.lean`).
pub const HOOK_DISPATCH_ORDER: [&str; 5] =
    ["kill", "partyKill", "attack", "skillSee", "summonDeath"];

/// Maximum 2D distance for party kill quest credit (matches `l2-party-core`).
pub const PARTY_QUEST_MAX_DIST: i64 = 2_500;
/// Maximum vertical delta for party kill quest credit (matches `l2-party-core`).
pub const PARTY_QUEST_MAX_Z_DIFF: i64 = 400;
/// Minimum level required for first-profession class transfer.
pub const FIRST_PROFESSION_MIN_LEVEL: i32 = 20;
/// Maximum number of concurrently active (`"started"`) quests per character
/// enforced by L2Solo's `d6.quest_limit_16` contract.
pub const MAX_ACTIVE_QUESTS: usize = 16;

/// Returns `true` when a quest step targeting `"started"` is allowed under the
/// active-quest cap (already-started quests may always progress).
#[inline]
pub const fn can_start_new_quest(active_started_count: usize, already_started: bool) -> bool {
    already_started || active_started_count < MAX_ACTIVE_QUESTS
}

/// Strict parser for canonical quest statuses (`"created" | "started" | "completed"`).
#[inline]
pub fn parse_quest_status_strict(raw: &str) -> Option<QuestStatus> {
    match raw {
        "created" => Some(QuestStatus::Created),
        "started" => Some(QuestStatus::Started),
        "completed" => Some(QuestStatus::Completed),
        _ => None,
    }
}

/// Snapshot of a quest's persisted state (`quest.state_machine`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestStateRecord {
    pub status: String,
    pub revision: i64,
    pub variables: BTreeMap<String, String>,
}

/// Compare-and-swap transition on a quest state record.
/// Returns `None` if either state has an invalid status or negative revision,
/// or if `current.revision` cannot advance without overflowing `i64`.
/// Returns `Some((applied, resulting_state))` otherwise.
pub fn quest_state_cas(
    current: &QuestStateRecord,
    expected: &QuestStateRecord,
    next_status: &str,
    next_variables: &BTreeMap<String, String>,
) -> Option<(bool, QuestStateRecord)> {
    let _ = parse_quest_status_strict(&current.status)?;
    let _ = parse_quest_status_strict(&expected.status)?;
    let next_st = parse_quest_status_strict(next_status)?;
    if current.revision < 0 || expected.revision < 0 {
        return None;
    }
    if current == expected {
        let next_rev = current.revision.checked_add(1)?;
        Some((
            true,
            QuestStateRecord {
                status: next_st.as_str().to_string(),
                revision: next_rev,
                variables: next_variables.clone(),
            },
        ))
    } else {
        Some((false, current.clone()))
    }
}

/// Generic quest exit transition (`repeatable` resets to `"created"` and clears variables).
/// Does not bump `revision` (`C4Spec/QuestState.lean:56-60`).
/// Returns `None` if `current` has an invalid status or negative revision.
pub fn quest_state_exit(
    current: &QuestStateRecord,
    repeatable: bool,
) -> Option<(bool, QuestStateRecord)> {
    let _ = parse_quest_status_strict(&current.status)?;
    if current.revision < 0 {
        return None;
    }
    if repeatable {
        Some((
            true,
            QuestStateRecord {
                status: QuestStatus::Created.as_str().to_string(),
                revision: current.revision,
                variables: BTreeMap::new(),
            },
        ))
    } else {
        Some((
            true,
            QuestStateRecord {
                status: QuestStatus::Completed.as_str().to_string(),
                revision: current.revision,
                variables: current.variables.clone(),
            },
        ))
    }
}

/// Returns `Some(true)` for `"created"` / `"started"`, `Some(false)` for `"completed"`,
/// and `None` for any unknown status string.
#[inline]
pub fn quest_can_start(status: &str) -> Option<bool> {
    parse_quest_status_strict(status).map(|st| st != QuestStatus::Completed)
}

/// Returns `true` when a loaded quest save belongs to the active session actor.
#[inline]
pub fn quest_save_matches_session(loaded_actor_id: i64, session_actor_id: i64) -> bool {
    loaded_actor_id == session_actor_id
}

/// Outcome of evaluating a quest journal entry (`quest.client_journal_condition`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JournalEntryOutcome {
    pub visible: bool,
    pub condition: i32,
}

/// Pure dispatch decision for `QuestAbort` (`present`, `started`, `cas_ok`).
/// Returns `(should_proceed, action_failed, quest_list_sent)`.
#[inline]
pub const fn abort_dispatch_decision(
    present: bool,
    started: bool,
    cas_ok: bool,
) -> (bool, bool, bool) {
    if !present || !started {
        (false, false, true)
    } else if !cas_ok {
        (false, true, false)
    } else {
        (true, false, true)
    }
}

/// Outcome of evaluating a quest abort request (`quest.abort_cleanup`, `C4Spec/QuestRuntime.lean:306-331`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestAbortOutcome {
    pub ok: bool,
    pub action_failed: bool,
    pub state_unchanged: bool,
    pub quest_list_sent: bool,
    pub missing_quest: bool,
    pub handler: &'static str,
    pub status: Option<QuestStatus>,
    pub taken: BTreeMap<i32, i64>,
    pub equipped_retained: BTreeMap<i32, i64>,
    pub kept_receipt_vars: BTreeMap<String, String>,
    pub kept_completions: i64,
    pub kept_cashouts: i64,
    pub dropped_vars: Vec<String>,
}

/// Evaluates `QuestAbort` matching `C4Spec/QuestRuntime.lean:306-331`:
/// - Missing or non-started quests take nothing, preserve all vars/counters, and send `QuestList`.
/// - CAS failure sends `ActionFailed`, preserves all vars/counters, and skips `QuestList`.
/// - Started + CAS ok takes unequipped quest items, retains equipped items, resets status to
///   `Created`, and sends `QuestList`. When `has_custom_on_abort` is `true`, non-empty `reward:*`
///   vars and `completions`/`cashouts` counters are kept; otherwise all vars are dropped and
///   counters reset to `0`.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_quest_abort_gate(
    missing_quest: bool,
    started: bool,
    cas_ok: bool,
    has_custom_on_abort: bool,
    held_unequipped: &BTreeMap<i32, i64>,
    equipped_held: &BTreeMap<i32, i64>,
    receipt_vars: &BTreeMap<String, String>,
    state_vars: &BTreeMap<String, String>,
    completions: i64,
    cashouts: i64,
    has_counter_keys: &[String],
) -> QuestAbortOutcome {
    let (should_proceed, action_failed, quest_list_sent) =
        abort_dispatch_decision(!missing_quest, started, cas_ok);
    if !should_proceed {
        return QuestAbortOutcome {
            ok: false,
            action_failed,
            state_unchanged: true,
            quest_list_sent,
            missing_quest,
            handler: if !missing_quest && started {
                if has_custom_on_abort { "custom" } else { "fallback" }
            } else {
                "none"
            },
            status: None,
            taken: BTreeMap::new(),
            equipped_retained: equipped_held
                .iter()
                .filter(|&(_, &n)| n > 0)
                .map(|(&k, &v)| (k, v))
                .collect(),
            kept_receipt_vars: receipt_vars.clone(),
            kept_completions: completions,
            kept_cashouts: cashouts,
            dropped_vars: Vec::new(),
        };
    }
    let kept_receipt_vars: BTreeMap<String, String> = if has_custom_on_abort {
        receipt_vars
            .iter()
            .filter(|(k, v)| k.starts_with("reward:") && !v.is_empty())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    } else {
        BTreeMap::new()
    };
    let (kept_completions, kept_cashouts) = if has_custom_on_abort {
        (completions, cashouts)
    } else {
        (0, 0)
    };
    let mut all_keys: Vec<String> = state_vars
        .keys()
        .chain(receipt_vars.keys())
        .chain(has_counter_keys.iter())
        .cloned()
        .collect();
    all_keys.sort();
    all_keys.dedup();
    let dropped_vars: Vec<String> = all_keys
        .into_iter()
        .filter(|k| {
            if kept_receipt_vars.contains_key(k) {
                return false;
            }
            if has_custom_on_abort && (k == "completions" || k == "cashouts") {
                return false;
            }
            true
        })
        .collect();
    QuestAbortOutcome {
        ok: true,
        action_failed: false,
        state_unchanged: false,
        quest_list_sent: true,
        missing_quest: false,
        handler: if has_custom_on_abort { "custom" } else { "fallback" },
        status: Some(QuestStatus::Created),
        taken: held_unequipped
            .iter()
            .filter(|&(_, &n)| n > 0)
            .map(|(&k, &v)| (k, v))
            .collect(),
        equipped_retained: equipped_held
            .iter()
            .filter(|&(_, &n)| n > 0)
            .map(|(&k, &v)| (k, v))
            .collect(),
        kept_receipt_vars,
        kept_completions,
        kept_cashouts,
        dropped_vars,
    }
}

/// Evaluates whether a quest appears in the client `QuestList` packet and which
/// numeric condition value is sent (handler override takes precedence over `cond`).
#[inline]
pub const fn evaluate_journal_entry(
    started: bool,
    registered: bool,
    client_journal: bool,
    cond: i32,
    client_condition_override: Option<i32>,
) -> JournalEntryOutcome {
    let visible = started && registered && client_journal;
    let condition = match client_condition_override {
        Some(v) => v,
        None => cond,
    };
    JournalEntryOutcome { visible, condition }
}

/// Outcome of a first-profession transfer evaluation (`C4Spec/QuestFlow.lean:223-229`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirstProfessionTransferOutcome {
    pub transferred: bool,
    pub old_class_restored_on_failure: bool,
    pub quest_completion_committed: bool,
    pub refresh_after_transfer: bool,
    pub final_class_id: i64,
}

#[inline]
pub fn evaluate_first_profession_transfer(
    current_class_id: i64,
    target_class_id: i64,
    level: i32,
    target_in_first_profession_map: bool,
    persistence_ok: bool,
) -> FirstProfessionTransferOutcome {
    let eligible = level >= FIRST_PROFESSION_MIN_LEVEL && target_in_first_profession_map;
    let transferred = eligible && persistence_ok;
    FirstProfessionTransferOutcome {
        transferred,
        old_class_restored_on_failure: !persistence_ok,
        quest_completion_committed: transferred,
        refresh_after_transfer: transferred,
        final_class_id: if transferred {
            target_class_id
        } else {
            current_class_id
        },
    }
}

/// Input facts for `quest.hook_dispatch` (`C4Spec/QuestFlow.lean:139-185`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HookFacts {
    pub started: bool,
    pub killer_living: bool,
    pub actor_is_owner: bool,
    pub spawn_owner_matches: bool,
    pub party_eligible: bool,
    pub bot: bool,
    pub distance: Option<i64>,
    pub z_diff: Option<i64>,
    pub resolved_damage_before_death: bool,
    pub foreign_attacker_redirected_to_owner: bool,
    pub landed_spoil: bool,
    pub target_alive: bool,
    pub source_is_actor: bool,
    pub owner_active_quest: bool,
}

/// Evaluates quest hook eligibility and whether rewarded-set controls party credit.
/// Returns `None` for unknown hook names.
pub fn evaluate_hook_dispatch(hook: &str, f: HookFacts) -> Option<(bool, bool)> {
    let kill_ok = f.killer_living
        && f.actor_is_owner
        && f.spawn_owner_matches
        && !f.bot
        && (!f.party_eligible
            || (f.distance.is_some_and(|d| (0..=PARTY_QUEST_MAX_DIST).contains(&d))
                && f.z_diff
                    .is_some_and(|z| z.unsigned_abs() <= PARTY_QUEST_MAX_Z_DIFF as u64)));
    match hook {
        "kill" => Some((f.started && kill_ok, true)),
        "partyKill" => Some((f.started && kill_ok && f.party_eligible, true)),
        "attack" => Some((
            f.started && f.resolved_damage_before_death && f.foreign_attacker_redirected_to_owner,
            false,
        )),
        "skill_see" | "skillSee" => Some((
            f.started && f.landed_spoil && f.target_alive && f.source_is_actor,
            false,
        )),
        "summon_death" | "summonDeath" => Some((f.started && f.owner_active_quest, false)),
        _ => None,
    }
}

/// Candidate quest entry for `quest.talk_selection` (`C4Spec/QuestRuntime.lean:168-203`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TalkCandidate {
    pub id: i64,
    pub started: bool,
    pub completed: bool,
}

/// Outcome of `quest.talk_selection`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TalkSelectionOutcome {
    pub selected: Option<i64>,
    pub alternatives_shown: bool,
    pub state_advanced: bool,
    pub has_talk: bool,
}

/// Pure read-only `hasTalk` query outcome (`C4Spec/QuestRuntime.lean:202-203`).
#[inline]
pub fn talk_has_talk_readonly(has_talk: bool) -> TalkSelectionOutcome {
    TalkSelectionOutcome {
        selected: None,
        alternatives_shown: false,
        state_advanced: false,
        has_talk,
    }
}

/// Three-tier `questForNpc` talk selection (`C4Spec/QuestRuntime.lean:168-203`):
/// 1. First `started` candidate,
/// 2. Else first non-`completed` candidate,
/// 3. Else first candidate.
/// `has_talk` is strictly `!candidates.is_empty()`.
pub fn select_quest_talk(
    candidates: &[TalkCandidate],
    non_completed_override: Option<i64>,
) -> TalkSelectionOutcome {
    let selected = candidates
        .iter()
        .find(|c| c.started)
        .or_else(|| candidates.iter().find(|c| !c.completed))
        .or_else(|| candidates.first());
    let has_talk = !candidates.is_empty();
    let Some(sel) = selected else {
        return TalkSelectionOutcome {
            selected: None,
            alternatives_shown: false,
            state_advanced: false,
            has_talk: false,
        };
    };
    let count = non_completed_override.unwrap_or_else(|| {
        candidates
            .iter()
            .filter(|c| !c.started && !c.completed)
            .count() as i64
    });
    TalkSelectionOutcome {
        selected: Some(sel.id),
        alternatives_shown: !sel.started && count > 1,
        state_advanced: false,
        has_talk,
    }
}

/// Which player interaction initiated an NPC dialog (`quest.talk_selection`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NpcClickKind {
    /// Normal double-click / talk on the NPC.
    DirectTalk,
    /// Explicit click on `<a action="bypass -h html <npcId>-quest">Quest</a>`.
    QuestLink,
}

/// Primary service capabilities that take priority over quest talk on `DirectTalk`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PrimaryServiceFlags {
    pub has_npc_shop: bool,
    pub has_multisell: bool,
    pub is_temple_priest: bool,
    pub is_warehouse: bool,
    pub has_service_html_bypass: bool,
    pub is_blacksmith_service: bool,
}

/// Returns `true` when an NPC exposes any primary non-quest service.
#[inline]
pub const fn has_primary_service(flags: PrimaryServiceFlags) -> bool {
    flags.has_npc_shop
        || flags.has_multisell
        || flags.is_temple_priest
        || flags.is_warehouse
        || flags.has_service_html_bypass
        || flags.is_blacksmith_service
}

/// Pure routing inputs for opening or linking an NPC dialog (`quest.talk_selection`).
///
/// `has_quest_dialog` reflects the caller's click mode:
/// - On `DirectTalk`, populated by `quests::has_started_quest_at_npc` (in-progress
///   `"started"` quests only, so unstarted/ineligible/completed quests never hijack
///   or emit refusal text on a normal NPC click).
/// - On `QuestLink`, populated by `quests::has_talk` (started, completed, or
///   start-NPC candidates).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpcDialogFacts {
    pub click: NpcClickKind,
    pub service: PrimaryServiceFlags,
    pub npc_handles_quest: bool,
    pub has_quest_dialog: bool,
}

/// Deterministic dialog route emitted by `decide_npc_dialog_route`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NpcDialogRoute {
    /// Show warehouse menu, optionally appending a `Quest` link.
    Warehouse { quest_link: bool },
    /// Show the NPC's default greeting / service HTML, optionally appending a `Quest` link.
    DefaultGreeting { quest_link: bool },
    /// Open quest dialog directly.
    QuestDirect,
    /// Emit the C4 `noquest` refusal page (only allowed on explicit `QuestLink`).
    NoQuestRefusal,
}

/// Decides how an NPC click or explicit `Quest` link routes (`C4Spec/QuestRuntime.lean`):
/// - `QuestLink`: opens `QuestDirect` iff `npc_handles_quest && has_quest_dialog`, else `NoQuestRefusal`.
/// - `DirectTalk`:
///   - Warehouse NPCs always route to `Warehouse { quest_link: npc_handles_quest }`.
///   - Any other primary-service NPC always routes to `DefaultGreeting { quest_link: npc_handles_quest }`.
///   - Non-service NPCs route to `QuestDirect` iff `npc_handles_quest && has_quest_dialog`,
///     otherwise `DefaultGreeting { quest_link: npc_handles_quest }` (never `NoQuestRefusal`).
#[inline]
pub const fn decide_npc_dialog_route(facts: NpcDialogFacts) -> NpcDialogRoute {
    match facts.click {
        NpcClickKind::QuestLink => {
            if facts.npc_handles_quest && facts.has_quest_dialog {
                NpcDialogRoute::QuestDirect
            } else {
                NpcDialogRoute::NoQuestRefusal
            }
        }
        NpcClickKind::DirectTalk => {
            if facts.service.is_warehouse {
                NpcDialogRoute::Warehouse {
                    quest_link: facts.npc_handles_quest,
                }
            } else if has_primary_service(facts.service) {
                NpcDialogRoute::DefaultGreeting {
                    quest_link: facts.npc_handles_quest,
                }
            } else if facts.npc_handles_quest && facts.has_quest_dialog {
                NpcDialogRoute::QuestDirect
            } else {
                NpcDialogRoute::DefaultGreeting {
                    quest_link: facts.npc_handles_quest,
                }
            }
        }
    }
}

/// Evaluates personal quest spawn visibility and despawn state (`quest.quest_spawn_ownership`).
/// Returns `None` if `despawn_delay` or `elapsed` is negative.
#[inline]
pub fn evaluate_quest_spawn_ownership(
    owner_actor: i64,
    actor: i64,
    owner_quest: i64,
    quest: i64,
    despawn_delay: Option<i64>,
    elapsed: Option<i64>,
) -> Option<(bool, bool, bool)> {
    if despawn_delay.is_some_and(|d| d < 0) || elapsed.is_some_and(|e| e < 0) {
        return None;
    }
    let despawned = match (despawn_delay, elapsed) {
        (Some(delay), Some(el)) => el >= delay,
        _ => false,
    };
    let visible = !despawned && owner_actor == actor && owner_quest == quest;
    Some((visible, despawned, false))
}

/// Canonical C4 quest drop rate multiplier (`quest.item_rewards`).
pub const QUEST_DROP_RATE: i64 = 1;

/// Expands a quest item grant into `(rows, per_row_amount, total)` based on `stackable`.
/// Returns `None` if `amount < 0`.
#[inline]
pub fn expand_item_give_rows(stackable: bool, amount: i64) -> Option<(i64, i64, i64)> {
    if amount < 0 {
        return None;
    }
    if amount == 0 {
        return Some((0, 0, 0));
    }
    if stackable {
        Some((1, amount, amount))
    } else {
        Some((amount, 1, amount))
    }
}

/// Computes quest drop objective quantity (`authored * quest_drop_rate`).
/// Returns `None` on negative inputs or `i64` overflow.
#[inline]
pub fn quest_drop_objective_quantity(authored: i64, quest_drop_rate: i64) -> Option<i64> {
    if authored < 0 || quest_drop_rate < 0 {
        return None;
    }
    authored.checked_mul(quest_drop_rate)
}

/// Evaluates quest bypass/event gating (`quest.bypass_event_gating`).
#[inline]
pub fn check_quest_bypass_gate(
    npc_in_quest: bool,
    event_permitted: bool,
    talk_candidate: bool,
    personal_allowed: bool,
    spawn_owned: bool,
) -> bool {
    npc_in_quest && event_permitted && talk_candidate && personal_allowed && spawn_owned
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quest_state_cas_exit_and_validation() {
        let st0 = QuestStateRecord {
            status: "created".into(),
            revision: 0,
            variables: BTreeMap::new(),
        };
        let mut v1 = BTreeMap::new();
        v1.insert("cond".into(), "1".into());
        let (applied, st1) = quest_state_cas(&st0, &st0, "started", &v1).unwrap();
        assert!(applied && st1.revision == 1 && st1.status == "started");
        let (applied_stale, unchanged) = quest_state_cas(&st1, &st0, "completed", &v1).unwrap();
        assert!(!applied_stale && unchanged == st1);

        let st_max = QuestStateRecord {
            status: "started".into(),
            revision: i64::MAX,
            variables: BTreeMap::new(),
        };
        assert!(quest_state_cas(&st_max, &st_max, "completed", &v1).is_none());

        let st_bad = QuestStateRecord {
            status: "bogus".into(),
            revision: 0,
            variables: BTreeMap::new(),
        };
        assert!(quest_state_cas(&st_bad, &st_bad, "started", &v1).is_none());
        assert!(quest_state_cas(&st0, &st0, "bogus", &v1).is_none());
        assert!(quest_state_exit(&st_bad, true).is_none());

        let st_neg = QuestStateRecord {
            status: "started".into(),
            revision: -1,
            variables: BTreeMap::new(),
        };
        assert!(quest_state_cas(&st_neg, &st_neg, "completed", &v1).is_none());
        assert!(quest_state_exit(&st_neg, false).is_none());

        let (ex_rep, rep_st) = quest_state_exit(&st1, true).unwrap();
        assert!(ex_rep && rep_st.status == "created" && rep_st.revision == 1 && rep_st.variables.is_empty());
        let (ex_once, once_st) = quest_state_exit(&st1, false).unwrap();
        assert!(ex_once && once_st.status == "completed" && once_st.revision == 1 && once_st.variables == v1);

        assert_eq!(quest_can_start("created"), Some(true));
        assert_eq!(quest_can_start("started"), Some(true));
        assert_eq!(quest_can_start("completed"), Some(false));
        assert_eq!(quest_can_start("bogus"), None);

        assert!(quest_save_matches_session(7, 7));
        assert!(!quest_save_matches_session(7, 8));
    }

    #[test]
    fn first_profession_transfer_matches_lean_spec() {
        let ok = evaluate_first_profession_transfer(0, 1, 20, true, true);
        assert!(ok.transferred && !ok.old_class_restored_on_failure && ok.final_class_id == 1);
        let fail_db = evaluate_first_profession_transfer(0, 1, 20, true, false);
        assert!(!fail_db.transferred && fail_db.old_class_restored_on_failure && fail_db.final_class_id == 0);
        let ineligible_fail_db = evaluate_first_profession_transfer(0, 1, 19, true, false);
        assert!(
            !ineligible_fail_db.transferred
                && ineligible_fail_db.old_class_restored_on_failure
                && !ineligible_fail_db.quest_completion_committed
                && ineligible_fail_db.final_class_id == 0
        );
        let wrong_path = evaluate_first_profession_transfer(0, 99, 20, false, true);
        assert!(!wrong_path.transferred && !wrong_path.old_class_restored_on_failure && wrong_path.final_class_id == 0);
    }

    #[test]
    fn hook_dispatch_boundaries_and_variants() {
        let hk = HookFacts {
            started: true,
            killer_living: true,
            actor_is_owner: true,
            spawn_owner_matches: true,
            party_eligible: true,
            bot: false,
            distance: Some(2500),
            z_diff: Some(-400),
            ..Default::default()
        };
        assert_eq!(evaluate_hook_dispatch("kill", hk), Some((true, true)));
        assert_eq!(evaluate_hook_dispatch("partyKill", hk), Some((true, true)));
        assert_eq!(evaluate_hook_dispatch("kill", HookFacts { bot: true, ..hk }), Some((false, true)));
        assert_eq!(
            evaluate_hook_dispatch("kill", HookFacts { distance: Some(2501), ..hk }),
            Some((false, true))
        );
        assert_eq!(
            evaluate_hook_dispatch("kill", HookFacts { z_diff: Some(401), ..hk }),
            Some((false, true))
        );
        assert_eq!(
            evaluate_hook_dispatch("kill", HookFacts { z_diff: Some(i64::MIN), ..hk }),
            Some((false, true))
        );
        assert_eq!(
            evaluate_hook_dispatch("kill", HookFacts { distance: None, z_diff: None, ..hk }),
            Some((false, true))
        );
        assert_eq!(
            evaluate_hook_dispatch("partyKill", HookFacts { party_eligible: false, ..hk }),
            Some((false, true))
        );
        assert_eq!(
            evaluate_hook_dispatch(
                "attack",
                HookFacts {
                    started: true,
                    resolved_damage_before_death: true,
                    foreign_attacker_redirected_to_owner: true,
                    ..Default::default()
                }
            ),
            Some((true, false))
        );
        assert_eq!(
            evaluate_hook_dispatch(
                "skillSee",
                HookFacts {
                    started: true,
                    landed_spoil: true,
                    target_alive: true,
                    source_is_actor: true,
                    ..Default::default()
                }
            ),
            Some((true, false))
        );
        assert_eq!(
            evaluate_hook_dispatch(
                "summonDeath",
                HookFacts {
                    started: true,
                    owner_active_quest: true,
                    ..Default::default()
                }
            ),
            Some((true, false))
        );
        assert_eq!(evaluate_hook_dispatch("unknown", hk), None);
    }

    #[test]
    fn talk_selection_spawn_ownership_and_bypass_gate() {
        let started_out = select_quest_talk(
            &[
                TalkCandidate { id: 10, started: false, completed: true },
                TalkCandidate { id: 20, started: true, completed: false },
            ],
            None,
        );
        assert_eq!(started_out.selected, Some(20));
        assert!(!started_out.alternatives_shown);
        assert!(started_out.has_talk);

        let unstarted_after_completed = select_quest_talk(
            &[
                TalkCandidate { id: 1, started: false, completed: true },
                TalkCandidate { id: 2, started: false, completed: false },
                TalkCandidate { id: 3, started: false, completed: false },
            ],
            None,
        );
        assert_eq!(unstarted_after_completed.selected, Some(2));
        assert!(unstarted_after_completed.alternatives_shown);
        assert!(unstarted_after_completed.has_talk);

        let all_completed = select_quest_talk(
            &[TalkCandidate { id: 1, started: false, completed: true }],
            None,
        );
        assert_eq!(all_completed.selected, Some(1));
        assert!(!all_completed.alternatives_shown);
        assert!(all_completed.has_talk);

        let empty = select_quest_talk(&[], None);
        assert_eq!(empty.selected, None);
        assert!(!empty.has_talk);

        let ro = talk_has_talk_readonly(true);
        assert!(ro.has_talk && ro.selected.is_none() && !ro.state_advanced);

        assert_eq!(
            evaluate_quest_spawn_ownership(7, 7, 501, 501, Some(60_000), Some(59_999)),
            Some((true, false, false))
        );
        assert_eq!(
            evaluate_quest_spawn_ownership(7, 7, 501, 501, Some(60_000), Some(60_000)),
            Some((false, true, false))
        );
        assert_eq!(
            evaluate_quest_spawn_ownership(7, 8, 501, 501, None, None),
            Some((false, false, false))
        );
        assert_eq!(
            evaluate_quest_spawn_ownership(7, 7, 501, 501, Some(-1), Some(0)),
            None
        );
        assert_eq!(
            evaluate_quest_spawn_ownership(7, 7, 501, 501, Some(10), Some(-1)),
            None
        );

        assert!(check_quest_bypass_gate(true, true, true, true, true));
        assert!(!check_quest_bypass_gate(true, true, false, true, true));
        assert_eq!(expand_item_give_rows(true, 5), Some((1, 5, 5)));
        assert_eq!(expand_item_give_rows(false, 5), Some((5, 1, 5)));
        assert_eq!(expand_item_give_rows(true, 0), Some((0, 0, 0)));
        assert_eq!(expand_item_give_rows(true, -1), None);
        assert_eq!(quest_drop_objective_quantity(7, QUEST_DROP_RATE), Some(7));
        assert_eq!(quest_drop_objective_quantity(-1, QUEST_DROP_RATE), None);
        assert_eq!(quest_drop_objective_quantity(i64::MAX, 2), None);
    }

    #[test]
    fn npc_dialog_route_protects_services_and_avoids_false_noquest() {
        let none = PrimaryServiceFlags::default();
        let shop = PrimaryServiceFlags {
            has_npc_shop: true,
            ..none
        };
        let multisell = PrimaryServiceFlags {
            has_multisell: true,
            ..none
        };
        let priest = PrimaryServiceFlags {
            is_temple_priest: true,
            ..none
        };
        let wh = PrimaryServiceFlags {
            is_warehouse: true,
            ..none
        };
        let html_svc = PrimaryServiceFlags {
            has_service_html_bypass: true,
            ..none
        };
        let smith = PrimaryServiceFlags {
            is_blacksmith_service: true,
            ..none
        };

        assert!(!has_primary_service(none));
        for svc in [shop, multisell, priest, wh, html_svc, smith] {
            assert!(has_primary_service(svc));
        }

        // Service NPCs on DirectTalk are NEVER hijacked by quests, even with active quests.
        for svc in [shop, multisell, priest, html_svc, smith] {
            assert_eq!(
                decide_npc_dialog_route(NpcDialogFacts {
                    click: NpcClickKind::DirectTalk,
                    service: svc,
                    npc_handles_quest: true,
                    has_quest_dialog: true,
                }),
                NpcDialogRoute::DefaultGreeting { quest_link: true }
            );
        }
        // Warehouse always opens Warehouse menu with optional Quest link.
        assert_eq!(
            decide_npc_dialog_route(NpcDialogFacts {
                click: NpcClickKind::DirectTalk,
                service: wh,
                npc_handles_quest: true,
                has_quest_dialog: true,
            }),
            NpcDialogRoute::Warehouse { quest_link: true }
        );
        // Non-service NPC with NO quest dialog ALWAYS returns DefaultGreeting (never NoQuestRefusal).
        assert_eq!(
            decide_npc_dialog_route(NpcDialogFacts {
                click: NpcClickKind::DirectTalk,
                service: none,
                npc_handles_quest: true,
                has_quest_dialog: false,
            }),
            NpcDialogRoute::DefaultGreeting { quest_link: true }
        );
        // Positive control: non-service NPC WITH quest dialog routes to QuestDirect.
        assert_eq!(
            decide_npc_dialog_route(NpcDialogFacts {
                click: NpcClickKind::DirectTalk,
                service: none,
                npc_handles_quest: true,
                has_quest_dialog: true,
            }),
            NpcDialogRoute::QuestDirect
        );
        // Positive controls on explicit QuestLink: handled+eligible -> QuestDirect,
        // unhandled or ineligible -> NoQuestRefusal.
        assert_eq!(
            decide_npc_dialog_route(NpcDialogFacts {
                click: NpcClickKind::QuestLink,
                service: multisell,
                npc_handles_quest: true,
                has_quest_dialog: true,
            }),
            NpcDialogRoute::QuestDirect
        );
        assert_eq!(
            decide_npc_dialog_route(NpcDialogFacts {
                click: NpcClickKind::QuestLink,
                service: multisell,
                npc_handles_quest: false,
                has_quest_dialog: true,
            }),
            NpcDialogRoute::NoQuestRefusal
        );
        assert_eq!(
            decide_npc_dialog_route(NpcDialogFacts {
                click: NpcClickKind::QuestLink,
                service: none,
                npc_handles_quest: false,
                has_quest_dialog: false,
            }),
            NpcDialogRoute::NoQuestRefusal
        );
    }

    #[test]
    fn active_quest_cap_enforces_limit_16_and_allows_progress() {
        assert!(can_start_new_quest(0, false));
        assert!(can_start_new_quest(15, false));
        assert!(!can_start_new_quest(16, false));
        assert!(!can_start_new_quest(17, false));
        assert!(can_start_new_quest(16, true));
        assert!(can_start_new_quest(20, true));
    }
}
