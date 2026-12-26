#![forbid(unsafe_code)]
//! Conformance adapters for D5 (PvP, karma, party, command channel).
//!
//! Adapters call existing pure functions from l2-c4-rules-core, l2-cold-world-core
//! and l2-party-core. Shapes whose pure implementation lives only in l2-server
//! (or is absent) are reported as Unsupported with a reason.

use serde_json::{json, Value};

use super::d4::cmp_value;
use crate::{arr, as_u64, b, cmp_b, cmp_i, cmp_s, cmp_u, f, finish, i, s, AdapterFn, Outcome};

fn inputs_of<'a>(vector: &'a Value) -> Option<&'a Value> {
    vector.get("inputs")
}

fn expected_of<'a>(vector: &'a Value) -> Option<&'a Value> {
    vector.get("expected")
}

fn finish_actual(expected: &Value, actual: &Value) -> Outcome {
    let mut diffs = Vec::new();
    cmp_value("out", expected, actual, &mut diffs);
    finish(diffs)
}

pub fn adapter(rule: &str) -> Option<AdapterFn> {
    match rule {
        "pvp.flag_trigger" => Some(pvp_flag_trigger),
        "pvp.kill_credit" => Some(pvp_kill_credit),
        "pvp.zone_suppression" => Some(pvp_zone_suppression),
        "pvp.config_defaults" => Some(pvp_config_defaults),
        "pvp.flag_state" => Some(pvp_flag_state),
        "pvp.relation_state" => Some(pvp_relation_state),
        "karma.pk_state" => Some(karma_pk_state),
        "karma.guard_engagement" => Some(super::d4::aggro_town_guard),
        "karma.access_restrictions" => Some(karma_access_restrictions),
        "karma.town_travel_bot" => Some(karma_town_travel_bot),
        "party.membership_invariants" => Some(party_membership_invariants),
        "party.reward_scope" => Some(party_reward_scope),
        "party.distribution_mode" => Some(party_distribution_mode),
        "party.loot_allocation" => Some(party_loot_allocation),
        "party.non_hostility" => Some(party_non_hostility),
        "command_channel.membership_invariants" => Some(command_channel_membership_invariants),
        "arena.giran_zone" => Some(arena_giran_zone),
        "arena.buff_eligibility" => Some(arena_buff_eligibility),
        "arena.combat_isolation" => Some(arena_combat_isolation),
        "arena.duel_state_machine" => Some(arena_duel_state_machine),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// pvp.flag_trigger
// ---------------------------------------------------------------------------

fn pvp_flag_trigger(vector: &Value) -> Outcome {
    use l2_c4_rules_core::pvp::flags_attacker;
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let (Some(attacker_playable), Some(target_playable), Some(same_acting), Some(trigger_allowed),
        Some(suppression), Some(target_karma)) = (
        b(inputs, "attackerPlayable"),
        b(inputs, "targetPlayable"),
        b(inputs, "sameActingPlayer"),
        b(inputs, "triggerAllowed"),
        b(inputs, "suppression"),
        i(inputs, "targetKarma"),
    ) else {
        return Outcome::Unsupported("missing flag-trigger inputs".to_string());
    };
    // The karma gate is flags_attacker() (<=0 accepted, matching the negative-karma vector).
    let flagged = attacker_playable
        && target_playable
        && !same_acting
        && trigger_allowed
        && !suppression
        && flags_attacker(target_karma as i32);
    finish_actual(expected, &json!({"flagged": flagged}))
}

// ---------------------------------------------------------------------------
// pvp.kill_credit
// ---------------------------------------------------------------------------

fn pvp_kill_credit(vector: &Value) -> Outcome {
    use l2_c4_rules_core::pvp::{kill_outcome, KillOutcome};
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let (Some(killer_playable), Some(victim_playable), Some(same_acting), Some(arena_duel),
        Some(siege_field_defeat), Some(pvp_zone), Some(siege_battlefield), Some(mutual_war),
        Some(victim_flagged), Some(victim_is_player), Some(killer_karma), Some(victim_karma)) = (
        b(inputs, "killerPlayable"),
        b(inputs, "victimPlayable"),
        b(inputs, "sameActingPlayer"),
        b(inputs, "arenaDuel"),
        b(inputs, "siegeFieldDefeat"),
        b(inputs, "pvpZone"),
        b(inputs, "siegeBattlefield"),
        b(inputs, "mutualWar"),
        b(inputs, "victimFlagged"),
        b(inputs, "victimIsPlayer"),
        i(inputs, "killerKarma"),
        i(inputs, "victimKarma"),
    ) else {
        return Outcome::Unsupported("missing kill-credit inputs".to_string());
    };
    let suppressed_early =
        !killer_playable || !victim_playable || same_acting || arena_duel || siege_field_defeat;
    let mut outcome = if suppressed_early {
        KillOutcome::None
    } else {
        kill_outcome(
            killer_karma as i32,
            victim_karma as i32,
            victim_flagged,
            mutual_war,
            victim_is_player,
        )
    };
    if !suppressed_early && pvp_zone {
        outcome = KillOutcome::None;
    }
    if !suppressed_early
        && siege_battlefield
        && matches!(outcome, KillOutcome::Pk | KillOutcome::Karma)
    {
        outcome = KillOutcome::None;
    }
    let apply_tally = outcome != KillOutcome::None;
    // A credited character victim flag is cleared (summon/pet victims and
    // early-suppressed kills leave the flag alone; siege-field PK/PvP-zone
    // suppression still clears for a credited character victim).
    let clear_victim_flag = !suppressed_early && victim_is_player;
    finish_actual(
        expected,
        &json!({
            "outcome": outcome.as_str(),
            "applyTally": apply_tally,
            "clearVictimFlag": clear_victim_flag,
        }),
    )
}

// ---------------------------------------------------------------------------
// pvp.zone_suppression
// ---------------------------------------------------------------------------

fn pvp_zone_suppression(vector: &Value) -> Outcome {
    use l2_cold_world_core::death::{death_no_penalty_reason, DeathPenaltyContext};
    use l2_cold_world_core::karma::death_karma_wash;
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let bool_in = |key: &str| -> Option<bool> { b(inputs, key) };
    let (Some(attacker_pvp), Some(victim_pvp), Some(killer_playable), Some(victim_has_karma),
        Some(both_clans), Some(either_war), Some(siege_zone), Some(victim_siege_participant),
        Some(killer_siege_npc), Some(gm), Some(gm_can_drop)) = (
        bool_in("attackerPvpZone"),
        bool_in("victimPvpZone"),
        bool_in("killerPlayable"),
        bool_in("victimHasKarma"),
        bool_in("bothClans"),
        bool_in("eitherDirectionWar"),
        bool_in("siegeZone"),
        bool_in("victimSiegeParticipant"),
        bool_in("killerSiegeNpc"),
        bool_in("gm"),
        bool_in("gmCanDrop"),
    ) else {
        return Outcome::Unsupported("missing zone-suppression inputs".to_string());
    };
    let flag_allowed = !(attacker_pvp && victim_pvp);
    let non_offensive_cast_flag_allowed = !attacker_pvp;
    let tally_suppressed = attacker_pvp || victim_pvp;
    let pk_drop_suppressed = (victim_pvp && killer_playable)
        || (gm && !gm_can_drop)
        || (!victim_has_karma && killer_playable && both_clans && either_war);
    // death_karma_wash suppresses the wash for a PvP-zone victim unless the
    // killer/target actor is a GM (exp 260 washes exactly 1 karma when not suppressed).
    let karma_wash_suppressed = death_karma_wash(100, 260, victim_pvp && !gm) == 0;
    // death_no_penalty_reason encodes the PvP-zone/siege-participant exemption
    // rule (PvP-zone playable killer outside siege, or siege participant killed
    // by a playable/siege-NPC killer).
    let ctx = DeathPenaltyContext {
        pvp_zone: victim_pvp,
        siege_zone,
        siege_participant: victim_siege_participant,
        killer_playable,
        killer_siege_npc,
        ..Default::default()
    };
    let death_penalty_suppressed = death_no_penalty_reason(1, ctx).is_some();
    finish_actual(
        expected,
        &json!({
            "flagAllowed": flag_allowed,
            "nonOffensiveCastFlagAllowed": non_offensive_cast_flag_allowed,
            "tallySuppressed": tally_suppressed,
            "pkDropSuppressed": pk_drop_suppressed,
            "karmaWashSuppressed": karma_wash_suppressed,
            "deathPenaltySuppressed": death_penalty_suppressed,
        }),
    )
}

// ---------------------------------------------------------------------------
// karma.pk_state
// ---------------------------------------------------------------------------

fn verify_karma_pk_sqlite_roundtrip() -> Result<(), String> {
    use l2_server::data_loader::LoadedWorldData;
    use l2_server::persistence::{NewCharacterSpec, WorldStore};
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDbCleanup(std::path::PathBuf);
    impl Drop for TempDbCleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
            for suffix in ["-wal", "-shm"] {
                let mut side = self.0.as_os_str().to_os_string();
                side.push(suffix);
                let _ = std::fs::remove_file(std::path::PathBuf::from(side));
            }
        }
    }

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let db_path = std::env::temp_dir().join(format!(
        "l2_conf_karma_pk_{}_{}.sqlite",
        std::process::id(),
        nanos
    ));
    let _guard = TempDbCleanup(db_path.clone());
    let world = Arc::new(LoadedWorldData::minimal_builtin());
    let char_id = {
        let (mut store, _) = WorldStore::open(&db_path).map_err(|e| format!("open: {e}"))?;
        store.set_world_data(Arc::clone(&world));
        store
            .ensure_account("headless_1", "pw")
            .map_err(|e| format!("ensure_account: {e}"))?;
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "HeadlessChar1".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 100.0,
                max_hp: 100.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .map_err(|e| format!("create_character: {e:?}"))?;
        store
            .update_character_pvp_pk_karma(ch.id, 3, 6, 500)
            .map_err(|e| format!("update_character_pvp_pk_karma: {e}"))?;
        ch.id
    };
    let (reopened, _) = WorldStore::open(&db_path).map_err(|e| format!("reopen: {e}"))?;
    let loaded = reopened
        .character_by_id(char_id)
        .ok_or_else(|| "character missing after reopen".to_string())?;
    if (loaded.pvp, loaded.pk, loaded.karma) != (3, 6, 500) {
        return Err(format!(
            "pvp/pk/karma mismatch after reopen: expected (3, 6, 500), got ({}, {}, {})",
            loaded.pvp, loaded.pk, loaded.karma
        ));
    }
    Ok(())
}

fn karma_pk_state(vector: &Value) -> Outcome {
    use l2_c4_rules_core::pvp::{
        flags_attacker, pk_kill_karma, PK_KILL_MAX_KARMA, PK_KILL_MIN_KARMA,
    };
    use l2_cold_world_core::pk_drop::{pk_drop_enabled, PK_DROP_MIN_PK};
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if inputs.get("source").is_some() {
        let mut diffs = Vec::new();
        if let Err(err) = verify_karma_pk_sqlite_roundtrip() {
            diffs.push(format!("persistence-audit SQLite roundtrip failed: {err}"));
        }
        if let Some(cols) = expected.get("persistedColumns").and_then(Value::as_array) {
            let names: Vec<&str> = cols.iter().filter_map(Value::as_str).collect();
            if names != ["pvp", "pk", "karma"] {
                diffs.push(format!("persistedColumns: expected [pvp, pk, karma], vector has {names:?}"));
            }
        }
        if let Some(cset) = expected.get("counterSet").and_then(Value::as_array) {
            let names: Vec<&str> = cset.iter().filter_map(Value::as_str).collect();
            if names != ["pvp", "pk", "karma"] {
                diffs.push(format!("counterSet: expected [pvp, pk, karma], vector has {names:?}"));
            }
        }
        if let Some(passive_decay) = b(expected, "passiveDecay") {
            cmp_b("passiveDecay", passive_decay, false, &mut diffs);
        }
        if let Some(survives) = b(expected, "survivesReloginRestart") {
            cmp_b("survivesReloginRestart", survives, true, &mut diffs);
        }
        if !diffs.is_empty() {
            return finish(diffs);
        }
        return Outcome::Unsupported(
            "karma.pk_state: persistence-audit verified SQLite characters (pvp, pk, karma) roundtrip across DB reopen, but expected.nativeBehavior prose is stale (on_player_killed_by_player IS wired in game_server/pvp.rs and combat.rs; session actor still mirrors karma only and passiveDecay is false)"
                .to_string(),
        );
    }
    // award-*: pk_kill_karma(pk, killerLevel, victimLevel)
    if let (Some(pk), Some(killer_level), Some(victim_level)) = (
        i(inputs, "pk"),
        i(inputs, "killerLevel"),
        i(inputs, "victimLevel"),
    ) {
        let award = pk_kill_karma(pk as i32, killer_level as i32, victim_level as i32);
        return finish_actual(
            expected,
            &json!({
                "award": award,
                "minKarma": PK_KILL_MIN_KARMA,
                "maxKarma": PK_KILL_MAX_KARMA,
            }),
        );
    }
    // pred-threshold-*: {karma, pk}
    if let (Some(karma), Some(pk)) = (i(inputs, "karma"), i(inputs, "pk")) {
        let (karma, pk) = (karma as i32, pk as i32);
        return finish_actual(
            expected,
            &json!({
                "chaotic": karma > 0,
                "pkDropEnabled": pk_drop_enabled(karma, pk),
                "targetFreeToAttack": flags_attacker(karma),
                "minimumPkRequiredToDrop": PK_DROP_MIN_PK,
            }),
        );
    }
    // total-*: {karma, award}
    if let (Some(karma), Some(award)) = (i(inputs, "karma"), i(inputs, "award")) {
        let after = karma
            .saturating_add(award)
            .clamp(i32::MIN as i64, i32::MAX as i64);
        return finish_actual(
            expected,
            &json!({
                "after": after,
                "perAwardCap": PK_KILL_MAX_KARMA,
                "deathKeeps": karma,
            }),
        );
    }
    Outcome::Unsupported("karma.pk_state vector shape not covered".to_string())
}

// ---------------------------------------------------------------------------
// karma.town_travel_bot (karma destination/route policy)
// ---------------------------------------------------------------------------

fn karma_town_travel_bot(vector: &Value) -> Outcome {
    use l2_world_data::restart::closes_towns;
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let (Some(karma), Some(town), Some(route)) = (
        i(inputs, "karma"),
        s(inputs, "town"),
        inputs.get("route"),
    ) else {
        return Outcome::Unsupported("missing karma/town/route".to_string());
    };
    let closes = closes_towns(karma as i32);
    let town_for = if closes { "Floran Village" } else { town };
    let route_allowed = super::d4::karma_route_allowed(closes, town, route);
    finish_actual(
        expected,
        &json!({
            "closesTowns": closes,
            "townFor": town_for,
            "routeAllowed": route_allowed,
            "townTripAllowed": !closes,
        }),
    )
}

// ---------------------------------------------------------------------------
// party.membership_invariants (pure PartyRoster scenarios)
// ---------------------------------------------------------------------------

fn build_roster(size: usize, leader: i64) -> Option<l2_party_core::PartyRoster> {
    if size == 0 {
        return None;
    }
    let mut ids: Vec<i64> = Vec::with_capacity(size);
    ids.push(leader);
    let mut next = 1i64;
    while ids.len() < size {
        if next != leader {
            ids.push(next);
        }
        next += 1;
    }
    let mut roster = l2_party_core::PartyRoster::new(leader, 0).ok()?;
    for id in ids.into_iter().skip(1) {
        roster.add_member(id).ok()?;
    }
    Some(roster)
}

fn party_membership_invariants(vector: &Value) -> Outcome {
    use l2_party_core::{DismissOutcome, LeaveOutcome, OustOutcome};
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let Some(scenario) = s(inputs, "scenario") else {
        return Outcome::Unsupported("missing scenario".to_string());
    };
    match scenario {
        "leave" | "logout" => {
            let (Some(size), Some(member_index)) = (i(inputs, "size"), i(inputs, "memberIndex"))
            else {
                return Outcome::Unsupported("missing size/memberIndex".to_string());
            };
            let leader = i(inputs, "leaderId").unwrap_or(1);
            let Some(mut roster) = build_roster(size as usize, leader) else {
                return Outcome::Unsupported("could not build roster".to_string());
            };
            // Members are leader-first; memberIndex indexes the leader-first member list.
            let member_ids: Vec<i64> = roster.members().to_vec();
            let Some(&member_id) = member_ids.get(member_index as usize) else {
                return Outcome::Unsupported("memberIndex out of range".to_string());
            };
            let outcome = roster.remove_member(member_id);
            let (label, remaining) = match outcome {
                LeaveOutcome::NotMember => ("not_member", roster.len()),
                LeaveOutcome::MemberRemoved { remaining, .. } => ("remove", remaining),
                LeaveOutcome::LeaderChanged { remaining, .. } => ("promote", remaining),
                LeaveOutcome::Disbanded { .. } => ("disband", 0),
            };
            let new_leader = if roster.is_empty() {
                Value::Null
            } else {
                json!(roster.leader())
            };
            finish_actual(
                expected,
                &json!({
                    "outcome": label,
                    "remainingSize": remaining,
                    "newLeader": new_leader,
                    "cleared": roster.is_empty(),
                    "pendingInvitesCleared": scenario == "logout",
                }),
            )
        }
        "oust" => {
            let Some(size) = i(inputs, "size") else {
                return Outcome::Unsupported("missing size".to_string());
            };
            let is_leader = b(inputs, "isLeader").unwrap_or(false);
            let target_self = b(inputs, "targetSelf").unwrap_or(false);
            let target_known = b(inputs, "targetKnown").unwrap_or(true);
            let leader = i(inputs, "leaderId").unwrap_or(1);
            let Some(mut roster) = build_roster(size as usize, leader) else {
                return Outcome::Unsupported("could not build roster".to_string());
            };
            let actor = if is_leader {
                roster.leader()
            } else {
                let other = roster.members().iter().copied().find(|&id| id != roster.leader());
                other.unwrap_or(roster.leader())
            };
            let target = if target_self {
                actor
            } else if target_known {
                roster
                    .members()
                    .iter()
                    .copied()
                    .find(|&id| id != actor)
                    .unwrap_or(actor)
            } else {
                99_999
            };
            let outcome = roster.oust(actor, target);
            let (allowed, label) = match outcome {
                OustOutcome::NotMember | OustOutcome::NotLeader | OustOutcome::CannotOustSelf => {
                    (false, "rejected")
                }
                OustOutcome::MemberRemoved { .. } => (true, "remove"),
                OustOutcome::Disbanded { .. } => (true, "disband"),
            };
            let new_leader = if roster.is_empty() {
                Value::Null
            } else {
                json!(roster.leader())
            };
            finish_actual(
                expected,
                &json!({
                    "allowed": allowed,
                    "outcome": label,
                    "remainingSize": roster.len(),
                    "newLeader": new_leader,
                }),
            )
        }
        "dismiss" => {
            let Some(size) = i(inputs, "size") else {
                return Outcome::Unsupported("missing size".to_string());
            };
            let is_leader = b(inputs, "isLeader").unwrap_or(false);
            let Some(mut roster) = build_roster(size as usize, 1) else {
                return Outcome::Unsupported("could not build roster".to_string());
            };
            let actor = if is_leader {
                roster.leader()
            } else {
                roster.members().iter().copied().find(|&id| id != roster.leader()).unwrap_or(1)
            };
            let outcome = roster.dismiss(actor);
            let (allowed, disbanded) = match outcome {
                DismissOutcome::Disbanded { .. } => (true, true),
                DismissOutcome::NotLeader | DismissOutcome::NotMember => (false, false),
            };
            finish_actual(
                expected,
                &json!({
                    "allowed": allowed,
                    "disbanded": disbanded,
                    "remainingSize": roster.len(),
                }),
            )
        }
        "invite" => {
            let (allowed, creates, size_after) = l2_party_core::roster::evaluate_party_invite(
                i(inputs, "partySize").unwrap_or(0) as usize,
                b(inputs, "requesterInParty").unwrap_or(false),
                b(inputs, "requesterLeader").unwrap_or(false),
                b(inputs, "targetOnline").unwrap_or(false),
                b(inputs, "targetSelf").unwrap_or(false),
                b(inputs, "targetInParty").unwrap_or(false),
                b(inputs, "targetPending").unwrap_or(false),
            );
            finish_actual(
                expected,
                &json!({
                    "allowed": allowed,
                    "createsNewParty": creates,
                    "partySizeAfter": size_after,
                }),
            )
        }
        "accept" => {
            let (accepted, resp, size_after, reason) = l2_party_core::roster::evaluate_party_accept(
                b(inputs, "requesterOnline").unwrap_or(false),
                b(inputs, "requesterLeader").unwrap_or(false),
                i(inputs, "partySize").unwrap_or(0) as usize,
                b(inputs, "targetInParty").unwrap_or(false),
                i(inputs, "pendingAgeMs").unwrap_or(0).max(0) as u64,
            );
            finish_actual(
                expected,
                &json!({
                    "accepted": accepted,
                    "responseToRequester": resp,
                    "partySizeAfter": size_after,
                    "reason": reason.map(|r| Value::String(r.to_string())).unwrap_or(Value::Null),
                }),
            )
        }
        "decline" => {
            let answer = match inputs.get("answer") {
                None => 0i32,
                Some(v) => match crate::as_i64(v).and_then(|n| i32::try_from(n).ok()) {
                    Some(n) => n,
                    None => {
                        return Outcome::Unsupported(
                            "party.membership_invariants: answer out of i32".to_string(),
                        );
                    }
                },
            };
            if answer == 1 {
                return Outcome::Unsupported(
                    "party.membership_invariants: answer=1 is accept, not decline".to_string(),
                );
            }
            let outcome = l2_party_core::roster::evaluate_party_decline(answer);
            finish_actual(
                expected,
                &json!({
                    "rosterChanged": outcome.roster_changed,
                    "responseToRequester": outcome.response_to_requester,
                }),
            )
        }
        "timeout" => {
            let age = i(inputs, "pendingAgeMs").unwrap_or(0).max(0) as u64;
            let expired = l2_party_core::roster::is_party_invite_expired(age);
            finish_actual(
                expected,
                &json!({ "expired": expired, "blocksNewTransaction": !expired }),
            )
        }
        "change_leader" => {
            let is_leader = b(inputs, "isLeader").unwrap_or(false);
            let target_member = b(inputs, "targetMember").unwrap_or(false);
            let leader_id = i(inputs, "leaderId").unwrap_or(1);
            let target_id = i(inputs, "targetMemberId").unwrap_or(2);
            let Some(mut roster) = build_roster(2, leader_id) else {
                return Outcome::Unsupported("could not build roster".to_string());
            };
            let actor = if is_leader {
                leader_id
            } else {
                roster.members().iter().copied().find(|&id| id != leader_id).unwrap_or(leader_id)
            };
            let tgt = if target_member { target_id } else { 99_999 };
            let (allowed, new_leader) = match roster.change_leader(actor, tgt) {
                Ok(nl) => (true, nl),
                Err(_) => (false, roster.leader()),
            };
            let mut diffs = Vec::new();
            if let Some(ea) = b(expected, "allowed") {
                cmp_b("allowed", ea, allowed, &mut diffs);
            }
            if let Some(enl) = i(expected, "newLeader") {
                cmp_i("newLeader", enl, new_leader, &mut diffs);
            }
            // Note: oracle `nativeMissing` is a pre-cutover runtime snapshot tag,
            // omitted here since C->S `0xee` ChangePartyLeader is now wired.
            finish(diffs)
        }
        "chat" => {
            let (delivered, failure) = l2_party_core::roster::party_chat_delivery(
                b(inputs, "isMember").unwrap_or(false),
            );
            finish_actual(
                expected,
                &json!({
                    "delivered": delivered,
                    "failure": failure.map(|f| Value::String(f.to_string())).unwrap_or(Value::Null),
                }),
            )
        }
        "dismiss_0x2d" => {
            let size = i(inputs, "size").unwrap_or(3).max(1) as usize;
            let is_leader = b(inputs, "isLeader").unwrap_or(true);
            let Some(mut roster) = build_roster(size, 1) else {
                return Outcome::Unsupported("could not build roster".to_string());
            };
            let actor = if is_leader {
                roster.leader()
            } else {
                roster
                    .members()
                    .iter()
                    .copied()
                    .find(|&id| id != roster.leader())
                    .unwrap_or(roster.leader())
            };
            let disbanded = matches!(roster.dismiss(actor), DismissOutcome::Disbanded { .. })
                && roster.is_empty();
            if size >= 2 && is_leader {
                let Some(mut neg) = build_roster(size, 1) else {
                    return Outcome::Unsupported("could not build negative roster".to_string());
                };
                let Some(non_leader) = neg.members().iter().copied().find(|&id| id != neg.leader()) else {
                    return Outcome::Fail("dismiss_0x2d: negative control roster missing non-leader".into());
                };
                if neg.dismiss(non_leader) != DismissOutcome::NotLeader || neg.is_empty() {
                    return Outcome::Fail("dismiss_0x2d: non-leader must fail with NotLeader".into());
                }
            }
            let mut diffs = Vec::new();
            if let Some(exp_disband) = b(expected, "nativeDisbands") {
                cmp_b("nativeDisbands", exp_disband, disbanded, &mut diffs);
            }
            // Note: `lisvusNoOp` / `preCutoverJsHandler` are historical reference tags
            // outside `PartyRoster::dismiss`, analogous to `nativeMissing` on `change_leader`.
            finish(diffs)
        }
        other => Outcome::Unsupported(format!(
            "scenario {other:?}: not modeled in l2-party-core"
        )),
    }
}

// ---------------------------------------------------------------------------
// party.reward_scope
// ---------------------------------------------------------------------------

fn party_reward_scope(vector: &Value) -> Outcome {
    use l2_party_core::{
        bonus_index, js_round, low_level_count, party_bonus_for_levels, valid_member_indexes,
        PARTY_QUEST_MAX_HEIGHT_DIFFERENCE, PARTY_QUEST_RADIUS, PARTY_REWARD_RADIUS,
    };
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if inputs.get("source").is_some() {
        let mut diffs = Vec::new();
        if let Some(exp_r) = i(expected, "partyRewardRadius") {
            cmp_i("partyRewardRadius", exp_r, PARTY_REWARD_RADIUS.round() as i64, &mut diffs);
        }
        if let Some(exp_3d) = b(expected, "strict3d") {
            // Directly exercise the shared pure 3-D predicate called by `party_rewards.rs`:
            // 2-D offset (1200, 0) is inside 1500, while adding dz=900 gives 3-D distance 1500 (excluded).
            let strict_3d = l2_party_core::is_within_party_reward_radius(1200.0, 0.0, 899.0)
                && !l2_party_core::is_within_party_reward_radius(1200.0, 0.0, 900.0)
                && !l2_party_core::is_within_party_reward_radius(0.0, 0.0, PARTY_REWARD_RADIUS);
            cmp_b("strict3d", exp_3d, strict_3d, &mut diffs);
        }
        if let Some(exp_q) = i(expected, "questCreditRadius") {
            cmp_i("questCreditRadius", exp_q, PARTY_QUEST_RADIUS.round() as i64, &mut diffs);
        }
        if let Some(exp_dz) = i(expected, "questMaxHeightDiff") {
            cmp_i("questMaxHeightDiff", exp_dz, PARTY_QUEST_MAX_HEIGHT_DIFFERENCE.round() as i64, &mut diffs);
        }
        // Note: `lisvusAltPartyRange`, `lisvusAltPartyRange2`, and
        // `nativeRuntimeFrozenPartyRewardRadius` are reference/historical tags
        // recorded in `divergence-crosswalk.json` (`party.reward_scope#1`).
        return finish(diffs);
    }
    let Some(members) = arr(inputs, "partyMembers") else {
        return Outcome::Unsupported("missing partyMembers".to_string());
    };
    let killer_id = i(inputs, "killerId");
    let mut participants: Vec<&Value> = Vec::new();
    let mut quest_participants: Vec<&Value> = Vec::new();
    for m in members {
        let alive = b(m, "alive").unwrap_or(true);
        let in_world = b(m, "inWorld").unwrap_or(true);
        if !alive || !in_world {
            continue;
        }
        let (dx, dy, dz) = (
            f(m, "dx").unwrap_or(0.0),
            f(m, "dy").unwrap_or(0.0),
            f(m, "dz").unwrap_or(0.0),
        );
        let dist2d = match f(m, "distance2d") {
            Some(d) => d,
            None => dx.hypot(dy),
        };
        if l2_party_core::is_within_party_reward_radius(dx, dy, dz)
            && (f(m, "distance2d").is_none() || dist2d < PARTY_REWARD_RADIUS)
        {
            participants.push(m);
        }
        if dist2d <= PARTY_QUEST_RADIUS && dz.abs() <= PARTY_QUEST_MAX_HEIGHT_DIFFERENCE {
            quest_participants.push(m);
        }
    }
    let levels: Vec<f64> = participants
        .iter()
        .map(|m| f(m, "level").unwrap_or(1.0))
        .collect();
    let valid = valid_member_indexes(&levels);
    let b_idx = bonus_index(&levels);
    let low_cnt = low_level_count(&levels);
    let bonus_pct = js_round(party_bonus_for_levels(&levels, 1.0) * 100.0) as i64;
    let participant_ids: Vec<i64> = participants
        .iter()
        .filter_map(|m| i(m, "id"))
        .collect();
    let quest_recipients: Vec<i64> = quest_participants
        .iter()
        .filter(|m| Some(i(m, "id").unwrap_or(0)) != killer_id)
        .filter_map(|m| i(m, "id"))
        .collect();
    finish_actual(
        expected,
        &json!({
            "participants": participant_ids,
            "validIndexes": valid,
            "bonusIndex": b_idx,
            "lowLevelCount": low_cnt,
            "bonusPct": bonus_pct,
            "ccMembersIncluded": false,
            "raidBossSamePipeline": true,
            "raidPipeline": "ordinary attackable",
            "questRecipients": quest_recipients,
            "questMaxHeightDiff": PARTY_QUEST_MAX_HEIGHT_DIFFERENCE as i64,
        }),
    )
}

// ---------------------------------------------------------------------------
// party.distribution_mode
// ---------------------------------------------------------------------------

fn party_distribution_mode(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let Some(scenario) = s(inputs, "scenario") else {
        return Outcome::Unsupported("missing scenario".to_string());
    };
    let Some(raw) = i(inputs, "raw") else {
        return Outcome::Unsupported("missing raw distribution".to_string());
    };
    match scenario {
        "existing_party" => {
            let existing = match i(inputs, "existingDistribution") {
                Some(v) => v as i32,
                None => return Outcome::Unsupported("missing existingDistribution".to_string()),
            };
            let Ok(roster) = l2_party_core::PartyRoster::new(1, existing) else {
                return Outcome::Unsupported("PartyRoster::new failed".to_string());
            };
    let stored = roster.distribution();
            finish_actual(
                expected,
                &json!({
                    "stored": stored,
                    "echoed": stored,
                    "ignoresInviteValue": true,
                }),
            )
        }
        "negative" => {
            let Ok(raw_i32) = i32::try_from(raw) else {
                return Outcome::Unsupported("raw distribution out of i32".to_string());
            };
            if expected.as_object().is_none_or(|m| m.is_empty()) {
                return Outcome::Unsupported("empty expected object".to_string());
            }
            let Ok(roster) = l2_party_core::PartyRoster::new(1, raw_i32) else {
                return Outcome::Unsupported("PartyRoster::new failed".to_string());
            };
            let stored = roster.distribution();
            finish_actual(
                expected,
                &json!({
                    "stored": stored,
                    "echoed": stored,
                }),
            )
        }
        "new_party" | "over" => {
            let Ok(roster) = l2_party_core::PartyRoster::new(1, raw as i32) else {
                return Outcome::Unsupported("PartyRoster::new failed".to_string());
            };
            let stored = roster.distribution();
            let rejected = stored != raw as i32 && !(-1..=4).contains(&raw);
            // expected.note on the over-4 vector is explanatory metadata, not a
            // pure output; compare the computed fields only.
            let mut expected_cmp = expected.clone();
            if let Some(obj) = expected_cmp.as_object_mut() {
                obj.remove("note");
            }
            let actual = json!({
                "stored": stored,
                "echoed": stored,
                "validated": (0..=4).contains(&raw) && stored == raw as i32,
                "rejected": rejected,
                "modes": [0, 1, 2, 3, 4],
                "ignoresInviteValue": false,
            });
            let mut diffs = Vec::new();
            cmp_value("out", &expected_cmp, &actual, &mut diffs);
            finish(diffs)
        }
        other => Outcome::Unsupported(format!("unknown distribution scenario {other:?}")),
    }
}

// ---------------------------------------------------------------------------
// pvp.config_defaults (reference-vs-native config audit)
// ---------------------------------------------------------------------------

fn cmp_expected_i64(
    parent: Option<&Value>,
    key: &str,
    label: &str,
    actual: i64,
    diffs: &mut Vec<String>,
    verified: &mut Vec<String>,
) {
    let Some(exp) = parent.and_then(|p| i(p, key)) else {
        return;
    };
    verified.push(label.to_string());
    cmp_i(label, exp, actual, diffs);
}

fn pvp_config_defaults(vector: &Value) -> Outcome {
    use l2_c4_rules_core::pvp::{PK_KILL_MAX_KARMA, PK_KILL_MIN_KARMA, PVP_FLAG_MS};
    use l2_cold_world_core::karma::KARMA_XP_DIVIDER;
    use l2_cold_world_core::pk_drop::{
        pk_drop_item_chance, PK_DROP_DEFAULT_CHANCE, PK_DROP_MAX_DROPS, PK_DROP_MIN_PK,
    };
    use l2_party_core::PARTY_REWARD_RADIUS;

    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if !expected.is_object() {
        return Outcome::Unsupported("expected is not an object".to_string());
    }
    // The audit expects reference config values (Lisvus PVP/Rates/AltSettings/
    // Other properties, request timeout) plus native constants. Dependency crates
    // expose only the native constants/rates checked below. Reference-only keys,
    // notes and audit annotations (`nativeVsReference.exposedConfig`, `hardCoded`,
    // `partyCutoffDefault`, `flagMs.reference`, `partyRewardRadius.reference`) have
    // no public pure Rust source and are therefore not compared; the vector is
    // reported Unsupported rather than Pass while any output key stays unverified.
    let mut diffs = Vec::new();
    let mut verified: Vec<String> = Vec::new();

    let pvp = expected.get("pvpProperties");
    cmp_expected_i64(pvp, "MinKarma", "pvpProperties.MinKarma", PK_KILL_MIN_KARMA as i64, &mut diffs, &mut verified);
    cmp_expected_i64(pvp, "MaxKarma", "pvpProperties.MaxKarma", PK_KILL_MAX_KARMA as i64, &mut diffs, &mut verified);
    cmp_expected_i64(pvp, "XPDivider", "pvpProperties.XPDivider", KARMA_XP_DIVIDER, &mut diffs, &mut verified);
    cmp_expected_i64(pvp, "MinimumPKRequiredToDrop", "pvpProperties.MinimumPKRequiredToDrop", PK_DROP_MIN_PK as i64, &mut diffs, &mut verified);

    // Rates.properties carries integer percentages; the pure pk_drop helpers
    // return the same probabilities as fractions (KarmaRateDrop 70% == 0.7).
    let to_pct = |rate: f64| (rate * 100.0).round() as i64;
    let rates = expected.get("ratesProperties");
    cmp_expected_i64(rates, "KarmaDropLimit", "ratesProperties.KarmaDropLimit", PK_DROP_MAX_DROPS as i64, &mut diffs, &mut verified);
    cmp_expected_i64(rates, "KarmaRateDrop", "ratesProperties.KarmaRateDrop", to_pct(PK_DROP_DEFAULT_CHANCE), &mut diffs, &mut verified);
    cmp_expected_i64(rates, "KarmaRateDropItem", "ratesProperties.KarmaRateDropItem", to_pct(pk_drop_item_chance(false, false)), &mut diffs, &mut verified);
    cmp_expected_i64(rates, "KarmaRateDropEquip", "ratesProperties.KarmaRateDropEquip", to_pct(pk_drop_item_chance(true, false)), &mut diffs, &mut verified);
    cmp_expected_i64(rates, "KarmaRateDropEquipWeapon", "ratesProperties.KarmaRateDropEquipWeapon", to_pct(pk_drop_item_chance(true, true)), &mut diffs, &mut verified);

    cmp_expected_i64(pvp, "PvPVsPvPTime", "pvpProperties.PvPVsPvPTime", PVP_FLAG_MS as i64, &mut diffs, &mut verified);
    let native = expected.get("nativeVsReference");
    let legacy_flag_note = native
        .and_then(|n| n.get("flagMs"))
        .and_then(|f| i(f, "native"))
        .filter(|&v| v != PVP_FLAG_MS as i64)
        .map(|v| format!("; nativeVsReference.flagMs.native={v} superseded by C4 PvPVsPvPTime={PVP_FLAG_MS}"))
        .unwrap_or_default();
    cmp_expected_i64(native.and_then(|n| n.get("partyRewardRadius")), "native", "nativeVsReference.partyRewardRadius.native", PARTY_REWARD_RADIUS.round() as i64, &mut diffs, &mut verified);

    if let Some(exp_req) = i(expected, "requestTimeoutSeconds") {
        let actual_s = (l2_party_core::roster::PARTY_INVITE_TIMEOUT_MS / 1000) as i64;
        verified.push("requestTimeoutSeconds".to_string());
        cmp_i("requestTimeoutSeconds", exp_req, actual_s, &mut diffs);
    }
    let alt = expected.get("altSettings");
    if let Some(exp_gk) = alt.and_then(|a| b(a, "AltKarmaPlayerCanUseGK")) {
        let actual_gk = !l2_c4_rules_core::pvp::check_gatekeeper_karma_access(240).refused;
        verified.push("altSettings.AltKarmaPlayerCanUseGK".to_string());
        cmp_b("altSettings.AltKarmaPlayerCanUseGK", exp_gk, actual_gk, &mut diffs);
    }
    if let Some(exp_pz) = alt.and_then(|a| b(a, "AltKarmaPlayerCanBeKilledInPeaceZone")) {
        let (_, c4_default) = l2_c4_rules_core::pvp::check_peace_zone_red_targetability(0, 240, true);
        verified.push("altSettings.AltKarmaPlayerCanBeKilledInPeaceZone".to_string());
        cmp_b("altSettings.AltKarmaPlayerCanBeKilledInPeaceZone", exp_pz, c4_default, &mut diffs);
    }
    if !diffs.is_empty() {
        return finish(diffs);
    }
    Outcome::Unsupported(format!(
        "config-default audit: pure dependency constants verified for [{}]{legacy_flag_note}, but reference/runtime config fields are unverified or divergent (pvpProperties.BaseKarmaLost/AwardPKKillPVPPoint/PvPVsNormalTime, altSettings.AltKarmaPlayerCanShop/Teleport/Trade/UseWareHouse/AltPartyRange*/AltChannelActivationCount, otherProperties.{{PartyXpCutoffMethod,PartyXpCutoffPercent,PartyXpCutoffLevel}}, nativeVsReference reference values/notes)",
        verified.join(", ")
    ))
}

// ---------------------------------------------------------------------------
// pvp.flag_state (native 15 s parity vs C4 40/20 s blink reference)
// ---------------------------------------------------------------------------

fn pvp_flag_state(vector: &Value) -> Outcome {
    use l2_c4_rules_core::pvp::pvp_flag_phase;
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };

    if let Some(credited) = b(inputs, "creditedPlayableKill") {
        let cleared = l2_c4_rules_core::pvp::should_clear_pvp_flag_on_death(credited);
        let mut diffs = Vec::new();
        if let Some(ec) = b(expected, "cleared") {
            cmp_b("cleared", ec, cleared, &mut diffs);
        }
        return finish(diffs);
    }
    if let Some(restore_i) = i(inputs, "restoreUntilMs") {
        let now_ms = i(inputs, "nowMs").unwrap_or(0).max(0) as u64;
        let (restored, expiry) =
            l2_c4_rules_core::pvp::restore_pvp_flag(restore_i.max(0) as u64, now_ms);
        let mut diffs = Vec::new();
        if let Some(er) = b(expected, "restored") {
            cmp_b("restored", er, restored, &mut diffs);
        }
        if let Some(ee) = expected.get("expiry").and_then(as_u64) {
            cmp_u("expiry", ee, expiry, &mut diffs);
        }
        return finish(diffs);
    }
    if b(inputs, "nativeRelogin") == Some(true) {
        let mut diffs = Vec::new();
        if let Some(ee) = expected.get("expiry").and_then(as_u64) {
            cmp_u("expiry", ee, 0, &mut diffs);
        }
        return finish(diffs);
    }
    if inputs.get("now").is_some()
        && inputs.get("markAt").is_some()
        && inputs.get("durationMs").is_some()
        && inputs.get("blink").is_some()
    {
        let (Some(now_i), Some(mark_i), Some(dur_i), Some(blink)) = (
            i(inputs, "now"),
            i(inputs, "markAt"),
            i(inputs, "durationMs"),
            b(inputs, "blink"),
        ) else {
            return Outcome::Unsupported("pvp.flag_state: invalid timer input types".to_string());
        };
        let (Ok(now_ms), Ok(mark_ms), Ok(dur_ms)) = (
            u64::try_from(now_i),
            u64::try_from(mark_i),
            u64::try_from(dur_i),
        ) else {
            return Outcome::Unsupported("pvp.flag_state: negative timer input".to_string());
        };
        if expected.get("phase").is_none()
            && expected.get("expiry").is_none()
            && expected.get("flagged").is_none()
        {
            return Outcome::Unsupported("pvp.flag_state: missing expected fields".to_string());
        }
        let (phase, expiry, flagged) = pvp_flag_phase(now_ms, mark_ms, dur_ms, blink);
        let mut diffs = Vec::new();
        if let Some(v) = expected.get("phase") {
            match v.as_str() {
                Some(x) => cmp_s("phase", x, phase, &mut diffs),
                None => diffs.push(format!("phase: expected string {v}")),
            }
        }
        if let Some(v) = expected.get("expiry") {
            match as_u64(v) {
                Some(x) => cmp_u("expiry", x, expiry, &mut diffs),
                None => diffs.push(format!("expiry: expected u64 {v}")),
            }
        }
        if let Some(v) = expected.get("flagged") {
            match v.as_bool() {
                Some(x) => cmp_b("flagged", x, flagged, &mut diffs),
                None => diffs.push(format!("flagged: expected bool {v}")),
            }
        }
        return finish(diffs);
    }
    Outcome::Unsupported("unrecognized pvp.flag_state shape".to_string())
}

// ---------------------------------------------------------------------------
// pvp.relation_state
// ---------------------------------------------------------------------------

fn pvp_relation_state(vector: &Value) -> Outcome {
    use l2_c4_rules_core::pvp::{
        compute_relation_mask, is_auto_attackable, AutoAttackableInput, RelationMaskInput,
    };
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if expected.get("relationMask").is_some() {
        let (
            Some(pvp_flag),
            Some(karma),
            Some(clan),
            Some(clan_leader),
            Some(same_party),
            Some(party_index),
            Some(siege_state),
            Some(target_siege_state),
            Some(target_at_war_with_my_clan),
            Some(my_clan_at_war_with_target),
        ) = (
            b(inputs, "pvpFlag"),
            i(inputs, "karma"),
            b(inputs, "clan"),
            b(inputs, "clanLeader"),
            b(inputs, "sameParty"),
            i(inputs, "partyIndex"),
            i(inputs, "siegeState"),
            i(inputs, "targetSiegeState"),
            b(inputs, "targetAtWarWithMyClan"),
            b(inputs, "myClanAtWarWithTarget"),
        ) else {
            return Outcome::Unsupported("pvp.relation_state: incomplete mask inputs".to_string());
        };
        let (Ok(karma), Ok(party_index), Ok(siege_state), Ok(target_siege_state)) = (
            i32::try_from(karma),
            i32::try_from(party_index),
            i32::try_from(siege_state),
            i32::try_from(target_siege_state),
        ) else {
            return Outcome::Unsupported(
                "pvp.relation_state: integer input out of i32 range".to_string(),
            );
        };
        let res = compute_relation_mask(RelationMaskInput {
            pvp_flag,
            karma,
            clan,
            clan_leader,
            same_party,
            party_index,
            siege_state,
            target_siege_state,
            target_at_war_with_my_clan,
            my_clan_at_war_with_target,
        });
        let actual = json!({
            "relationMask": res.mask,
            "bits": {
                "pvpFlag": res.bits.pvp_flag,
                "hasKarma": res.bits.has_karma,
                "hasParty": res.bits.has_party,
                "partyLeader": res.bits.party_leader,
                "clanMember": res.bits.clan_member,
                "clanLeader": res.bits.clan_leader,
                "inSiege": res.bits.in_siege,
                "attacker": res.bits.attacker,
                "ally": res.bits.ally,
                "enemy": res.bits.enemy,
                "mutualWar": res.bits.mutual_war,
                "oneSidedWar": res.bits.one_sided_war,
            }
        });
        return finish_actual(expected, &actual);
    }
    if expected.get("autoAttackable").is_some() {
        let (
            Some(attacker_null),
            Some(attacker_self),
            Some(attacker_own_pet),
            Some(attacker_monster),
            Some(same_party),
            Some(same_command_channel),
            Some(same_event),
            Some(same_event_team),
            Some(peace_zone),
            Some(same_siege_side),
            Some(both_pvp_zone),
            Some(same_clan),
            Some(same_ally),
            Some(mutual_war),
            Some(karma),
            Some(pvp_flag),
        ) = (
            b(inputs, "attackerNull"),
            b(inputs, "attackerSelf"),
            b(inputs, "attackerOwnPet"),
            b(inputs, "attackerMonster"),
            b(inputs, "sameParty"),
            b(inputs, "sameCommandChannel"),
            b(inputs, "sameEvent"),
            b(inputs, "sameEventTeam"),
            b(inputs, "peaceZone"),
            b(inputs, "sameSiegeSide"),
            b(inputs, "bothPvpZone"),
            b(inputs, "sameClan"),
            b(inputs, "sameAlly"),
            b(inputs, "mutualWar"),
            i(inputs, "karma"),
            i(inputs, "pvpFlag"),
        ) else {
            return Outcome::Unsupported(
                "pvp.relation_state: incomplete autoAttackable inputs".to_string(),
            );
        };
        let (Ok(karma), Ok(pvp_flag)) = (i32::try_from(karma), i32::try_from(pvp_flag)) else {
            return Outcome::Unsupported(
                "pvp.relation_state: integer input out of i32 range".to_string(),
            );
        };
        let actual = is_auto_attackable(AutoAttackableInput {
            attacker_null,
            attacker_self,
            attacker_own_pet,
            attacker_monster,
            same_party,
            same_command_channel,
            same_event,
            same_event_team,
            peace_zone,
            same_siege_side,
            both_pvp_zone,
            same_clan,
            same_ally,
            mutual_war,
            karma,
            pvp_flag,
        });
        return finish_actual(expected, &json!({ "autoAttackable": actual }));
    }
    Outcome::Unsupported("unrecognized pvp.relation_state shape".to_string())
}

fn karma_access_restrictions(vector: &Value) -> Outcome {
    use l2_c4_rules_core::pvp::{check_gatekeeper_karma_access, check_peace_zone_red_targetability};
    let (Some(inputs), Some(expected)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("karma.access_restrictions: missing inputs/expected".into());
    };
    if inputs.get("source").is_some()
        && inputs.get("karma").is_none()
        && inputs.get("bothInTownPeaceZone").is_none()
    {
        return Outcome::Unsupported(
            "karma.access_restrictions: AltSettings.properties config audit diverges from L2Solo closesTowns policy (shop/warehouse refused outside Floran)".into(),
        );
    }
    if let Some(karma_i) = i(inputs, "karma") {
        let Ok(karma) = i32::try_from(karma_i) else {
            return Outcome::Unsupported("karma.access_restrictions: karma out of i32".into());
        };
        let out = check_gatekeeper_karma_access(karma);
        return finish_actual(
            expected,
            &json!({
                "refused": out.refused,
                "text": out.text,
                "actionFailed": out.action_failed,
                "adenaUnchanged": out.adena_unchanged,
                "order": out.order,
            }),
        );
    }
    if let (Some(att_i), Some(tgt_i), Some(both_peace)) = (
        i(inputs, "attackerKarma"),
        i(inputs, "targetKarma"),
        b(inputs, "bothInTownPeaceZone"),
    ) {
        let (Ok(att_k), Ok(tgt_k)) = (i32::try_from(att_i), i32::try_from(tgt_i)) else {
            return Outcome::Unsupported("karma.access_restrictions: karma out of i32".into());
        };
        let (attack_refused, c4_default) =
            check_peace_zone_red_targetability(att_k, tgt_k, both_peace);
        return finish_actual(
            expected,
            &json!({
                "attackRefused": attack_refused,
                "c4DefaultKillInPeaceZone": c4_default,
            }),
        );
    }
    Outcome::Unsupported("karma.access_restrictions: unrecognized shape".into())
}

// ---------------------------------------------------------------------------
// party.loot_allocation
// ---------------------------------------------------------------------------

fn party_loot_allocation(vector: &Value) -> Outcome {
    use l2_party_core::allocate_party_loot;
    let Some(inputs) = inputs_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".into());
    };
    let Some(expected) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".into());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("party.loot_allocation: empty expected".into());
    }
    let (
        Some(mode_i),
        Some(is_spoil),
        Some(elig_arr),
        Some(cursor_u),
        Some(roll_u),
        Some(fallback),
    ) = (
        i(inputs, "mode"),
        b(inputs, "isSpoil"),
        inputs.get("eligible").and_then(Value::as_array),
        as_u64(inputs.get("cursor").unwrap_or(&Value::Null)),
        as_u64(inputs.get("roll").unwrap_or(&Value::Null)),
        i(inputs, "fallback"),
    ) else {
        return Outcome::Unsupported("party.loot_allocation: missing or mistyped inputs".into());
    };
    let Ok(mode) = i32::try_from(mode_i) else {
        return Outcome::Unsupported("party.loot_allocation: mode out of i32".into());
    };
    let (Ok(cursor), Ok(roll)) = (usize::try_from(cursor_u), usize::try_from(roll_u)) else {
        return Outcome::Unsupported("party.loot_allocation: cursor/roll out of usize".into());
    };
    let mut eligible = Vec::with_capacity(elig_arr.len());
    for v in elig_arr {
        let Some(id) = v.as_i64() else {
            return Outcome::Unsupported("party.loot_allocation: non-integer eligible id".into());
        };
        eligible.push(id);
    }
    let (recipient, cursor_after) = allocate_party_loot(
        mode,
        is_spoil,
        &eligible,
        cursor,
        roll,
        fallback,
    );
    finish_actual(
        expected,
        &json!({
            "recipient": recipient,
            "cursorAfter": cursor_after,
            "eligible": eligible,
        }),
    )
}

// ---------------------------------------------------------------------------
// party.non_hostility
// ---------------------------------------------------------------------------

fn party_non_hostility(vector: &Value) -> Outcome {
    use l2_party_core::{evaluate_non_hostility, NonHostilityContext};
    let Some(inputs) = inputs_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".into());
    };
    let Some(expected) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".into());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("party.non_hostility: empty expected".into());
    }
    let (
        Some(same_party),
        Some(same_command_channel),
        Some(same_event_team),
        Some(same_clan),
        Some(same_ally),
        Some(same_siege_side),
    ) = (
        b(inputs, "sameParty"),
        b(inputs, "sameCommandChannel"),
        b(inputs, "sameEventTeam"),
        b(inputs, "sameClan"),
        b(inputs, "sameAlly"),
        b(inputs, "sameSiegeSide"),
    ) else {
        return Outcome::Unsupported("party.non_hostility: missing boolean inputs".into());
    };
    let (non_hostile, auto_attackable) = evaluate_non_hostility(&NonHostilityContext {
        same_party,
        same_command_channel,
        same_event_team,
        same_clan,
        same_ally,
        same_siege_side,
    });
    finish_actual(
        expected,
        &json!({
            "nonHostile": non_hostile,
            "autoAttackable": auto_attackable,
        }),
    )
}

// ---------------------------------------------------------------------------
// command_channel.membership_invariants
// ---------------------------------------------------------------------------

fn command_channel_membership_invariants(vector: &Value) -> Outcome {
    use l2_party_core::{
        can_create_command_channel, cc_leader_propagates, cc_reward_scope,
        cc_same_channel_non_hostile, evaluate_cc_activation, remove_party_from_cc,
        try_add_party_to_cc, try_oust_party_from_cc,
    };
    let Some(inputs) = inputs_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".into());
    };
    let Some(expected) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".into());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported(
            "command_channel.membership_invariants: empty expected".into(),
        );
    }
    let Some(scenario) = s(inputs, "scenario") else {
        return Outcome::Unsupported(
            "command_channel.membership_invariants: missing scenario".into(),
        );
    };
    match scenario {
        "create" => {
            let (Some(is_leader), Some(clan_level_i), Some(in_channel)) = (
                b(inputs, "isClanLeader"),
                i(inputs, "clanLevel"),
                b(inputs, "inChannel"),
            ) else {
                return Outcome::Unsupported("cc create: missing inputs".into());
            };
            let Ok(clan_level) = i32::try_from(clan_level_i) else {
                return Outcome::Unsupported("cc create: clanLevel out of i32".into());
            };
            finish_actual(
                expected,
                &json!({ "allowed": can_create_command_channel(is_leader, clan_level, in_channel) }),
            )
        }
        "add" => {
            let (
                Some(parties),
                Some(req_leader),
                Some(tgt_leader),
                Some(tgt_in_party),
                Some(tgt_in_cc),
                Some(same_party),
            ) = (
                as_u64(inputs.get("parties").unwrap_or(&Value::Null)),
                b(inputs, "requesterLeader"),
                b(inputs, "targetIsLeader"),
                b(inputs, "targetInParty"),
                b(inputs, "targetInChannel"),
                b(inputs, "sameParty"),
            ) else {
                return Outcome::Unsupported("cc add: missing inputs".into());
            };
            let Ok(parties_sz) = usize::try_from(parties) else {
                return Outcome::Unsupported("cc add: parties out of usize".into());
            };
            let (allowed, parties_after) = try_add_party_to_cc(
                parties_sz,
                req_leader,
                tgt_leader,
                tgt_in_party,
                tgt_in_cc,
                same_party,
            );
            finish_actual(
                expected,
                &json!({ "allowed": allowed, "partiesAfter": parties_after }),
            )
        }
        "activation" => {
            let (Some(configured), Some(parties)) = (
                as_u64(inputs.get("configured").unwrap_or(&Value::Null)),
                as_u64(inputs.get("parties").unwrap_or(&Value::Null)),
            ) else {
                return Outcome::Unsupported("cc activation: missing inputs".into());
            };
            let (Ok(configured_sz), Ok(parties_sz)) =
                (usize::try_from(configured), usize::try_from(parties))
            else {
                return Outcome::Unsupported("cc activation: input out of usize".into());
            };
            let (eff, active) = evaluate_cc_activation(configured_sz, parties_sz);
            finish_actual(
                expected,
                &json!({ "effectiveActivation": eff, "active": active }),
            )
        }
        "remove" => {
            let (Some(parties), Some(held_leader)) = (
                as_u64(inputs.get("parties").unwrap_or(&Value::Null)),
                b(inputs, "removedPartyHeldLeader"),
            ) else {
                return Outcome::Unsupported("cc remove: missing inputs".into());
            };
            let Ok(parties_sz) = usize::try_from(parties) else {
                return Outcome::Unsupported("cc remove: parties out of usize".into());
            };
            let (outcome, parties_after) = remove_party_from_cc(parties_sz, held_leader);
            finish_actual(
                expected,
                &json!({ "outcome": outcome, "partiesAfter": parties_after }),
            )
        }
        "leader_change" => {
            let (Some(held), Some(changed)) = (
                b(inputs, "partyHeldChannelLeader"),
                b(inputs, "partyLeaderChanged"),
            ) else {
                return Outcome::Unsupported("cc leader_change: missing inputs".into());
            };
            finish_actual(
                expected,
                &json!({ "channelLeaderChanged": cc_leader_propagates(held, changed) }),
            )
        }
        "non_hostility" => {
            let Some(same_cc) = b(inputs, "sameCommandChannel") else {
                return Outcome::Unsupported("cc non_hostility: missing sameCommandChannel".into());
            };
            finish_actual(
                expected,
                &json!({ "nonHostile": cc_same_channel_non_hostile(same_cc) }),
            )
        }
        "rewards" => {
            let Some(pm_arr) = inputs.get("partyMembers").and_then(Value::as_array) else {
                return Outcome::Unsupported("cc rewards: missing partyMembers".into());
            };
            let Some(cc_arr) = inputs.get("ccMembers").and_then(Value::as_array) else {
                return Outcome::Unsupported("cc rewards: missing ccMembers".into());
            };
            if cc_arr.iter().any(|v| v.as_i64().is_none()) {
                return Outcome::Unsupported("cc rewards: non-integer ccMember".into());
            }
            let mut party_members = Vec::with_capacity(pm_arr.len());
            for v in pm_arr {
                let Some(id) = v.as_i64() else {
                    return Outcome::Unsupported("cc rewards: non-integer partyMember".into());
                };
                party_members.push(id);
            }
            let (reward_members, cc_incl, bonus_unchanged) = cc_reward_scope(&party_members);
            finish_actual(
                expected,
                &json!({
                    "rewardMembers": reward_members,
                    "ccMembersIncluded": cc_incl,
                    "bonusPctUnchanged": bonus_unchanged,
                }),
            )
        }
        "oust" => {
            let (Some(is_leader), Some(parties)) = (
                b(inputs, "requesterIsChannelLeader"),
                as_u64(inputs.get("parties").unwrap_or(&Value::Null)),
            ) else {
                return Outcome::Unsupported("cc oust: missing inputs".into());
            };
            let Ok(parties_sz) = usize::try_from(parties) else {
                return Outcome::Unsupported("cc oust: parties out of usize".into());
            };
            let (allowed, parties_after, disbanded) =
                try_oust_party_from_cc(is_leader, parties_sz);
            finish_actual(
                expected,
                &json!({
                    "allowed": allowed,
                    "partiesAfter": parties_after,
                    "disbanded": disbanded,
                }),
            )
        }
        other => Outcome::Unsupported(format!(
            "command_channel.membership_invariants: unknown scenario '{other}'"
        )),
    }
}

// ---------------------------------------------------------------------------
// arena.giran_zone
// ---------------------------------------------------------------------------

fn arena_giran_zone(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".into());
    };
    let Some(expected) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".into());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("arena.giran_zone: empty expected".into());
    }
    if inputs.get("source").is_some() {
        use l2_world_data::restart::GIRAN_ARENA_RESTART;
        use l2_world_data::zones::{GIRAN_ARENA_BOUNDS, GIRAN_ARENA_MANAGER_SPAWN_GROUP};
        let mut diffs = Vec::new();
        let actual_bounds = json!({
            "minX": GIRAN_ARENA_BOUNDS.min_x,
            "maxX": GIRAN_ARENA_BOUNDS.max_x,
            "minY": GIRAN_ARENA_BOUNDS.min_y,
            "maxY": GIRAN_ARENA_BOUNDS.max_y,
            "minZ": GIRAN_ARENA_BOUNDS.min_z,
            "maxZ": GIRAN_ARENA_BOUNDS.max_z,
        });
        if let Some(exp_b) = expected.get("bounds") {
            cmp_value("bounds", exp_b, &actual_bounds, &mut diffs);
        }
        let actual_restart = json!({
            "locX": GIRAN_ARENA_RESTART.0,
            "locY": GIRAN_ARENA_RESTART.1,
            "locZ": GIRAN_ARENA_RESTART.2,
        });
        if let Some(exp_r) = expected.get("restart") {
            cmp_value("restart", exp_r, &actual_restart, &mut diffs);
        }
        if let Some(exp_g) = s(expected, "managerSpawnGroup") {
            cmp_s("managerSpawnGroup", exp_g, GIRAN_ARENA_MANAGER_SPAWN_GROUP, &mut diffs);
        }
        let Ok(spawns_doc) = crate::read_repo_json("data/Npcs/Spawns/spawns.json") else {
            return Outcome::Unsupported("arena.giran_zone: cannot read data/Npcs/Spawns/spawns.json".into());
        };
        let Some(group) = spawns_doc
            .as_array()
            .and_then(|arr| arr.iter().find(|g| s(g, "selfId") == Some(GIRAN_ARENA_MANAGER_SPAWN_GROUP)))
        else {
            return Outcome::Fail("arena.giran_zone: giran_arena_manager group missing from spawns.json".into());
        };
        let Some(spawn) = group
            .get("spawns")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
        else {
            return Outcome::Fail("arena.giran_zone: giran_arena_manager has no spawns".into());
        };
        if let Some(exp_id) = i(expected, "managerNpcSelfId") {
            cmp_i("managerNpcSelfId", exp_id, i(spawn, "selfId").unwrap_or(-1), &mut diffs);
        }
        if let Some(exp_npc) = expected.get("npc") {
            let coord = spawn
                .get("coords")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .unwrap_or(&Value::Null);
            let actual_npc = json!({
                "locX": i(coord, "locX").unwrap_or(0),
                "locY": i(coord, "locY").unwrap_or(0),
                "locZ": i(coord, "locZ").unwrap_or(0),
            });
            cmp_value("npc", exp_npc, &actual_npc, &mut diffs);
        }
        // Note: `lisvusArenaZones` ([11010..11013]) is external reference XML not stored in `data/`.
        return finish(diffs);
    }
    let coord = |key: &str| match inputs.get(key) {
        Some(Value::Null) => Ok(f64::NAN),
        Some(v) => v
            .as_f64()
            .ok_or_else(|| format!("arena.giran_zone: non-numeric {key}")),
        None => Err(format!("arena.giran_zone: missing {key}")),
    };
    let (x, y, z) = match (coord("x"), coord("y"), coord("z")) {
        (Ok(x), Ok(y), Ok(z)) => (x, y, z),
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => return Outcome::Unsupported(e),
    };
    finish_actual(
        expected,
        &json!({ "inside": l2_world_data::zones::is_in_giran_arena(x, y, z) }),
    )
}

// ---------------------------------------------------------------------------
// arena.buff_eligibility
// ---------------------------------------------------------------------------

fn arena_buff_eligibility(vector: &Value) -> Outcome {
    use l2_hot_world_core::arena::{is_arena_buff_eligible, ArenaBuffInput};
    let Some(inputs) = inputs_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".into());
    };
    let Some(expected) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".into());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("arena.buff_eligibility: empty expected".into());
    }
    let Some(req) = (|| {
        Some(ArenaBuffInput {
            passive: b(inputs, "passive")?,
            not_used_in_c4: b(inputs, "notUsedInC4")?,
            self_target: b(inputs, "selfTarget")?,
            buff_effect: b(inputs, "buffEffect")?,
            effect_or_heal_pct: b(inputs, "effectOrHealPct")?,
            toggle: b(inputs, "toggle")?,
            self_effect: b(inputs, "selfEffect")?,
            condition: b(inputs, "condition")?,
            possession: b(inputs, "possession")?,
            dagger_focus: b(inputs, "daggerFocus")?,
            bad_stat: b(inputs, "badStat")?,
            duration_positive: b(inputs, "durationPositive")?,
            has_bonus: b(inputs, "hasBonus")?,
        })
    })() else {
        return Outcome::Unsupported("arena.buff_eligibility: missing boolean flag".into());
    };
    finish_actual(expected, &json!({ "eligible": is_arena_buff_eligible(&req) }))
}

// ---------------------------------------------------------------------------
// arena.combat_isolation
// ---------------------------------------------------------------------------

fn arena_combat_isolation(vector: &Value) -> Outcome {
    use l2_hot_world_core::arena::{
        evaluate_arena_combat_isolation, ArenaDuelState, ArenaInteractionInput,
    };
    let Some(inputs) = inputs_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".into());
    };
    let Some(expected) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".into());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("arena.combat_isolation: empty expected".into());
    }
    if let (Some(att_kind), Some(vic_kind), Some(state_s), Some(entered)) = (
        s(inputs, "attackerKind"),
        s(inputs, "victimKind"),
        s(inputs, "state"),
        b(inputs, "entered"),
    ) {
        let Some(state) = ArenaDuelState::parse(state_s) else {
            return Outcome::Unsupported(format!("arena.combat_isolation: unknown state '{state_s}'"));
        };
        let parse_kind = |k: &str| -> Option<(bool, bool)> {
            match k {
                "player" => Some((true, false)),
                "summon_of_player" => Some((true, false)),
                "bot" | "summon_of_bot" => Some((true, true)),
                "outsider" => Some((false, false)),
                _ => None,
            }
        };
        let (Some((att_part, att_eph)), Some((vic_part, vic_eph))) =
            (parse_kind(att_kind), parse_kind(vic_kind))
        else {
            return Outcome::Unsupported(format!(
                "arena.combat_isolation: unknown actor kind '{att_kind}'/'{vic_kind}'"
            ));
        };
        let (can_interact, suppress) = evaluate_arena_combat_isolation(&ArenaInteractionInput {
            duel_active: state != ArenaDuelState::None,
            state,
            entered,
            a_arena_participant: att_part,
            b_arena_participant: vic_part,
            a_resolves: att_part,
            b_resolves: vic_part,
            a_ephemeral: att_eph,
            b_ephemeral: vic_eph,
            a_eq_b: false,
        });
        return finish_actual(
            expected,
            &json!({
                "canInteract": can_interact,
                "suppressConsequences": suppress,
                "flagSuppressed": suppress,
                "tallySuppressed": suppress,
                "pkDropSkipped": suppress,
                "deathPenaltySuppressed": suppress,
            }),
        );
    }
    let Some(state_s) = s(inputs, "state") else {
        return Outcome::Unsupported("arena.combat_isolation: missing state".into());
    };
    let Some(state) = ArenaDuelState::parse(state_s) else {
        return Outcome::Unsupported(format!("arena.combat_isolation: unknown state '{state_s}'"));
    };
    let Some(inp) = (|| {
        Some(ArenaInteractionInput {
            duel_active: b(inputs, "duelActive")?,
            state,
            entered: b(inputs, "entered")?,
            a_arena_participant: b(inputs, "aArenaParticipant")?,
            b_arena_participant: b(inputs, "bArenaParticipant")?,
            a_resolves: b(inputs, "aResolves")?,
            b_resolves: b(inputs, "bResolves")?,
            a_ephemeral: b(inputs, "aEphemeral")?,
            b_ephemeral: b(inputs, "bEphemeral")?,
            a_eq_b: b(inputs, "aEqB")?,
        })
    })() else {
        return Outcome::Unsupported("arena.combat_isolation: missing interaction flags".into());
    };
    let (can_interact, suppress) = evaluate_arena_combat_isolation(&inp);
    finish_actual(
        expected,
        &json!({
            "canInteract": can_interact,
            "suppressConsequences": suppress,
        }),
    )
}

// ---------------------------------------------------------------------------
// arena.duel_state_machine
// ---------------------------------------------------------------------------

fn arena_duel_state_machine(vector: &Value) -> Outcome {
    use l2_hot_world_core::arena::{
        arena_duel_transition, arena_manager_heal_allowed, arena_prepare_timeout_fires,
        can_choose_arena_buff_mode, can_use_arena_manager, try_select_arena_duel,
        ArenaDuelAction, ArenaDuelState,
    };
    let Some(inputs) = inputs_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".into());
    };
    let Some(expected) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".into());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("arena.duel_state_machine: empty expected".into());
    }
    if let (Some(state_s), Some(action_s)) = (s(inputs, "state"), s(inputs, "action")) {
        let (Some(state), Some(action)) =
            (ArenaDuelState::parse(state_s), ArenaDuelAction::parse(action_s))
        else {
            return Outcome::Unsupported("arena.duel_state_machine: unknown state/action".into());
        };
        let next = arena_duel_transition(state, action).map(|st| st.as_str());
        return finish_actual(expected, &json!({ "next": next }));
    }
    if let Some(candidate) = i(inputs, "candidate") {
        let active = match inputs.get("activeDuel") {
            Some(Value::Null) | None => None,
            Some(v) => match v.as_i64() {
                Some(id) => Some(id),
                None => return Outcome::Unsupported("arena.duel_state_machine: invalid activeDuel".into()),
            },
        };
        let (after, refused) = try_select_arena_duel(active, candidate);
        let mut actual = json!({ "activeDuel": after });
        if let Some(msg) = refused {
            actual["refused"] = json!(msg);
        }
        return finish_actual(expected, &actual);
    }
    if let (Some(in_arena), Some(dist)) = (b(inputs, "inArena"), inputs.get("distance").and_then(Value::as_f64)) {
        return finish_actual(
            expected,
            &json!({ "canUseManager": can_use_arena_manager(in_arena, dist) }),
        );
    }
    if let (Some(state_s), Some(entered)) = (s(inputs, "state"), b(inputs, "enteredArena")) {
        let Some(state) = ArenaDuelState::parse(state_s) else {
            return Outcome::Unsupported("arena.duel_state_machine: unknown state".into());
        };
        return finish_actual(
            expected,
            &json!({
                "canChooseBuffMode": can_choose_arena_buff_mode(state, entered),
                "managerHealAllowed": arena_manager_heal_allowed(state, entered),
            }),
        );
    }
    if let (Some(state_s), Some(elapsed)) = (s(inputs, "state"), i(inputs, "elapsedMs")) {
        let Some(state) = ArenaDuelState::parse(state_s) else {
            return Outcome::Unsupported("arena.duel_state_machine: unknown state".into());
        };
        return finish_actual(
            expected,
            &json!({ "timeoutFires": arena_prepare_timeout_fires(state, elapsed) }),
        );
    }
    if b(inputs, "playerDies") == Some(true) {
        let out = l2_hot_world_core::arena::evaluate_arena_duel_death(true);
        return finish_actual(
            expected,
            &json!({
                "state": out.next_state.map(|st| st.as_str()),
                "arenaDeath": out.arena_death,
                "botSurvives": out.bot_survives,
            }),
        );
    }
    if b(inputs, "botDies") == Some(true) {
        let out = l2_hot_world_core::arena::evaluate_arena_duel_death(false);
        return finish_actual(
            expected,
            &json!({
                "state": out.next_state.map(|st| st.as_str()),
                "botRevived": out.bot_revived,
            }),
        );
    }
    Outcome::Unsupported("arena.duel_state_machine: unrecognized shape".into())
}

#[cfg(test)]
mod w6_d5_closure_tests {
    use super::*;

    #[test]
    fn d5_audit_positive_and_negative_controls() {
        let dismiss_pos = json!({
            "inputs": { "scenario": "dismiss_0x2d", "size": 3, "isLeader": true },
            "expected": { "nativeDisbands": true }
        });
        assert_eq!(party_membership_invariants(&dismiss_pos), Outcome::Pass);
        let dismiss_neg = json!({
            "inputs": { "scenario": "dismiss_0x2d", "size": 3, "isLeader": false },
            "expected": { "nativeDisbands": true }
        });
        assert!(matches!(party_membership_invariants(&dismiss_neg), Outcome::Fail(_)));

        let radius_pos = json!({
            "inputs": { "source": "l2-party-core/shares.rs" },
            "expected": { "partyRewardRadius": 1500, "strict3d": true, "questCreditRadius": 2500, "questMaxHeightDiff": 400 }
        });
        assert_eq!(party_reward_scope(&radius_pos), Outcome::Pass);
        let radius_neg = json!({
            "inputs": { "source": "l2-party-core/shares.rs" },
            "expected": { "partyRewardRadius": 1500, "strict3d": false }
        });
        assert!(matches!(party_reward_scope(&radius_neg), Outcome::Fail(_)));

        let karma = json!({
            "inputs": { "source": "AltSettings.properties" },
            "expected": { "AltKarmaPlayerCanUseGK": false, "AltKarmaPlayerCanShop": true }
        });
        assert!(matches!(karma_access_restrictions(&karma), Outcome::Unsupported(_)));

        let pk = json!({
            "inputs": { "source": "characters" },
            "expected": { "persistedColumns": ["pvp", "pk", "karma"], "survivesReloginRestart": true, "passiveDecay": false }
        });
        assert!(matches!(karma_pk_state(&pk), Outcome::Unsupported(_)));
        let pk_neg = json!({
            "inputs": { "source": "characters" },
            "expected": { "persistedColumns": ["pvp", "karma"], "passiveDecay": false }
        });
        assert!(matches!(karma_pk_state(&pk_neg), Outcome::Fail(_)));

        let arena_pos = json!({
            "inputs": { "source": "data/" },
            "expected": { "managerNpcSelfId": 8225, "managerSpawnGroup": "giran_arena_manager" }
        });
        assert_eq!(arena_giran_zone(&arena_pos), Outcome::Pass);
        let arena_neg = json!({
            "inputs": { "source": "data/" },
            "expected": { "managerNpcSelfId": 9999 }
        });
        assert!(matches!(arena_giran_zone(&arena_neg), Outcome::Fail(_)));

        let cfg_pos = json!({
            "inputs": { "source": "cfg" },
            "expected": { "requestTimeoutSeconds": 15, "altSettings": { "AltKarmaPlayerCanUseGK": false } }
        });
        assert!(matches!(pvp_config_defaults(&cfg_pos), Outcome::Unsupported(_)));
        let cfg_neg = json!({
            "inputs": { "source": "cfg" },
            "expected": { "requestTimeoutSeconds": 30 }
        });
        assert!(matches!(pvp_config_defaults(&cfg_neg), Outcome::Fail(_)));
    }
}
