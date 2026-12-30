#![forbid(unsafe_code)]

//! Consumers for the C4 death-context, karma-wash and PK-drop oracle vectors in
//! `verification/c4/oracle-vectors/` (generated from pre-cutover JS and public
//! C4 references, never from Rust). These tests compare production pure helpers
//! with the committed vectors; expected values are never recomputed with Rust.

use std::fs;
use std::path::PathBuf;

use l2_cold_world_core::death::{
    death_no_penalty_reason, death_penalty, derive_death_penalty_context, DeathContextInputs,
    DeathPenaltyContext, DeathSourceKind,
};
use l2_cold_world_core::karma::death_karma_wash;
use l2_cold_world_core::pk_drop::{
    c4_pk_drop_configured_chance, pk_death_drop_allowed, pk_drop_enabled,
    pk_drop_karma_item_chance, roll_pk_drop_plan_for_karma, PkDeathDropContext, PkDropCandidate,
    PkDropItemInfo,
};
use l2_cold_world_core::rng::SliceRng;
use serde_json::Value;

fn vectors(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../verification/c4/oracle-vectors")
        .join(name);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    serde_json::from_str(&text).expect("parse oracle vectors")
}

// Option A frozen-runtime parity fixtures: the v2.1 canonical death taper and
// enemy/war context model live in verification/c4/oracle-vectors, while the
// frozen Rust runtime still implements the pre-v2.1 bracket/context model.
// These two fixtures are the exact pre-v2.1 (develop 7776d3061) oracle vectors,
// so the frozen-runtime parity assertions keep their original breadth.
fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    serde_json::from_str(&text).expect("parse frozen-runtime fixture")
}

fn arr<'a>(value: &'a Value, key: &str) -> &'a Vec<Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("missing array {key}"))
}

fn b(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn i(value: &Value, key: &str) -> i64 {
    value
        .get(key)
        .and_then(Value::as_i64)
        .unwrap_or_else(|| panic!("missing integer {key} in {value}"))
}

fn leak(text: &str) -> &'static str {
    Box::leak(text.to_string().into_boxed_str())
}

fn death_table(provenance: &Value, key: &str) -> Vec<u64> {
    provenance
        .get("deathTables")
        .and_then(|tables| tables.get(key))
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("missing death table {key}"))
        .iter()
        .map(|v| v.as_u64().expect("u64 threshold"))
        .collect()
}

fn context_from_vector(ctx: &Value) -> DeathPenaltyContext {
    DeathPenaltyContext {
        explicit_no_penalty: b(ctx, "noPenalty"),
        explicit_reason: ctx.get("reason").and_then(Value::as_str).map(leak),
        arena: b(ctx, "arena"),
        event: b(ctx, "event"),
        duel: b(ctx, "duel"),
        pvp_zone: b(ctx, "pvpZone"),
        siege_zone: b(ctx, "siegeZone"),
        siege_participant: b(ctx, "siegeParticipant"),
        killer_playable: b(ctx, "killerPlayable"),
        killer_siege_npc: b(ctx, "killerSiegeNpc"),
        clan_war: b(ctx, "clanWar"),
        festival: b(ctx, "festival"),
        lucky: b(ctx, "lucky"),
        lucky_skill: b(ctx, "knowsLuckySkill"),
        ..Default::default()
    }
}

fn expected_context_from_vector(ctx: &Value) -> DeathPenaltyContext {
    DeathPenaltyContext {
        explicit_no_penalty: b(ctx, "explicitNoPenalty"),
        explicit_reason: ctx.get("explicitReason").and_then(Value::as_str).map(leak),
        arena: b(ctx, "arena"),
        event: b(ctx, "event"),
        duel: b(ctx, "duel"),
        pvp_zone: b(ctx, "pvpZone"),
        siege_zone: b(ctx, "siegeZone"),
        siege_participant: b(ctx, "siegeParticipant"),
        killer_playable: b(ctx, "killerPlayable"),
        killer_siege_npc: b(ctx, "killerSiegeNpc"),
        clan_war: b(ctx, "clanWar"),
        festival: b(ctx, "festival"),
        lucky: b(ctx, "lucky"),
        lucky_skill: b(ctx, "luckySkill"),
        ..Default::default()
    }
}

fn source_from_vector(name: &str) -> DeathSourceKind {
    match name {
        "none" => DeathSourceKind::None,
        "self" => DeathSourceKind::SelfSource,
        "player" => DeathSourceKind::Playable,
        "owned_summon" => DeathSourceKind::OwnedSummon,
        "npc" => DeathSourceKind::Npc,
        "siege_guard" => DeathSourceKind::SiegeGuard,
        other => panic!("unknown source kind {other}"),
    }
}

fn inputs_from_vector(inputs: &Value) -> DeathContextInputs {
    DeathContextInputs {
        source: source_from_vector(inputs.get("source").and_then(Value::as_str).unwrap_or("none")),
        victim_clan_id: inputs.get("victimClanId").and_then(Value::as_i64).unwrap_or(0),
        killer_clan_id: inputs.get("killerClanId").and_then(Value::as_i64).unwrap_or(0),
        clan_war_outgoing: b(inputs, "clanWarOutgoing"),
        active_siege_participant: b(inputs, "activeSiegeParticipant"),
        arena: b(inputs, "arena"),
        explicit_duel: b(inputs, "explicitDuel"),
        event: b(inputs, "event"),
        festival: b(inputs, "festival"),
        pvp_zone: b(inputs, "pvpZone"),
        explicit_clan_war: b(inputs, "explicitClanWar"),
        explicit_siege_zone: b(inputs, "explicitSiegeZone"),
        explicit_siege_participant: b(inputs, "explicitSiegeParticipant"),
        explicit_killer_siege_npc: b(inputs, "explicitKillerSiegeNpc"),
        explicit_no_penalty: b(inputs, "explicitNoPenalty"),
        explicit_reason: inputs
            .get("explicitReason")
            .and_then(Value::as_str)
            .map(leak),
        lucky: b(inputs, "lucky"),
        lucky_skill: b(inputs, "luckySkill"),
        ..Default::default()
    }
}

#[test]
fn death_no_penalty_vectors_match_rust() {
    let root = fixture("c4_death_no_penalty_frozen.json");
    let table = death_table(root.get("provenance").unwrap(), "flat1000");
    for v in arr(&root, "vectors") {
        let id = v["id"].as_str().expect("vector id");
        let inputs = &v["inputs"];
        let expected = &v["expected"];
        let level = i(inputs, "level") as i32;
        let exp_before = i(inputs, "expBefore");
        let max_level = i(inputs, "maxLevel") as u32;
        let ctx = context_from_vector(&inputs["context"]);
        let outcome = death_penalty(exp_before, level, max_level, &table, ctx);
        assert_eq!(outcome.eligible, expected["eligible"].as_bool().unwrap(), "{id}: eligible");
        assert_eq!(outcome.reason, expected["reason"].as_str().unwrap(), "{id}: reason");
        assert_eq!(outcome.exp_lost, i(expected, "expLost"), "{id}: expLost");
        assert_eq!(outcome.exp_after, i(expected, "expAfter"), "{id}: expAfter");
        let actual_no_penalty = death_no_penalty_reason(level, ctx);
        let expected_no_penalty = expected["noPenaltyReason"].as_str();
        assert_eq!(
            actual_no_penalty.map(str::to_string).as_deref(),
            expected_no_penalty,
            "{id}: noPenaltyReason"
        );
    }
}

#[test]
fn death_context_derivation_vectors_match_rust() {
    let root = fixture("c4_death_context_derivation_frozen.json");
    let table = death_table(root.get("provenance").unwrap(), "flat1000");
    for v in arr(&root, "vectors") {
        let id = v["id"].as_str().expect("vector id");
        let inputs = &v["inputs"];
        let expected = &v["expected"];
        let derived = derive_death_penalty_context(inputs_from_vector(inputs));
        let expected_ctx = expected_context_from_vector(&expected["context"]);
        assert_eq!(derived.context, expected_ctx, "{id}: derived context");
        assert_eq!(
            derived.pk_drop_suppressed,
            expected["pkDropSuppressed"].as_bool().unwrap(),
            "{id}: pkDropSuppressed"
        );
        let level = i(inputs, "level") as i32;
        let exp_before = i(inputs, "expBefore");
        let outcome = death_penalty(exp_before, level, 78, &table, derived.context);
        assert_eq!(outcome.eligible, expected["eligible"].as_bool().unwrap(), "{id}: eligible");
        assert_eq!(outcome.reason, expected["reason"].as_str().unwrap(), "{id}: reason");
        assert_eq!(outcome.exp_lost, i(expected, "expLost"), "{id}: expLost");
        assert_eq!(outcome.exp_after, i(expected, "expAfter"), "{id}: expAfter");
        let actual_no_penalty = death_no_penalty_reason(level, derived.context);
        let expected_no_penalty = expected["noPenaltyReason"].as_str();
        assert_eq!(
            actual_no_penalty.map(str::to_string).as_deref(),
            expected_no_penalty,
            "{id}: noPenaltyReason"
        );
    }
}

#[test]
fn pk_item_drop_vectors_match_rust() {
    let root = vectors("pk-item-drop.json");
    for v in arr(&root, "vectors") {
        let id = v["id"].as_str().expect("vector id");
        let inputs = &v["inputs"];
        let expected = &v["expected"];
        match inputs["kind"].as_str().expect("kind") {
            "enabled" => {
                assert_eq!(
                    pk_drop_enabled(i(inputs, "karma") as i32, i(inputs, "pk") as i32),
                    expected["enabled"].as_bool().unwrap(),
                    "{id}: enabled"
                );
            }
            "dropChance" => {
                let actual = c4_pk_drop_configured_chance(inputs["configured"].as_f64().unwrap());
                let wanted = expected["dropChance"].as_f64().unwrap();
                assert!((actual - wanted).abs() < 1e-12, "{id}: dropChance {actual} != {wanted}");
            }
            "itemChance" => {
                let karma = inputs.get("karma").and_then(Value::as_i64).unwrap_or(3000) as i32;
                let battlefield = inputs.get("battlefield").and_then(Value::as_bool).unwrap_or(false);
                let actual = pk_drop_karma_item_chance(
                    karma,
                    b(inputs, "equipped"),
                    b(inputs, "isWeapon"),
                    battlefield,
                );
                let wanted = expected["chance"].as_f64().unwrap();
                assert!((actual - wanted).abs() < 1e-12, "{id}: itemChance {actual} != {wanted}");
            }
            "eligible" => {
                let item = &inputs["item"];
                let info = PkDropItemInfo {
                    self_id: item["selfId"].as_u64().unwrap() as u32,
                    kind: item["kind"].as_str().unwrap(),
                    amount: item["amount"].as_i64().unwrap(),
                    is_quest: b(item, "isQuest"),
                    is_shadow: b(item, "isShadow"),
                    is_hero: b(item, "isHero"),
                    is_starter: b(item, "isStarter"),
                    is_newbie: b(item, "isNewbie"),
                    droppable: item.get("droppable").and_then(Value::as_bool).unwrap_or(true),
                    pet_locked: b(item, "petLocked"),
                };
                assert_eq!(info.eligible(), expected["eligible"].as_bool().unwrap(), "{id}: eligible");
            }
            "allowed" => {
                let guards = &inputs["guards"];
                let ctx = PkDeathDropContext {
                    siege_or_arena: b(guards, "siegeOrArena"),
                    pvp_zone_with_playable_killer: b(guards, "pvpZoneWithPlayableKiller"),
                    clan_war_either_direction: b(guards, "clanWarEitherDirection"),
                };
                assert_eq!(
                    pk_death_drop_allowed(i(inputs, "karma") as i32, i(inputs, "pk") as i32, ctx),
                    expected["allowed"].as_bool().unwrap(),
                    "{id}: allowed"
                );
            }
            "rollPlan" => {
                let candidates: Vec<PkDropCandidate> = inputs["candidates"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|c| PkDropCandidate {
                        equipped: b(c, "equipped"),
                        is_weapon: b(c, "isWeapon"),
                    })
                    .collect();
                let rolls: Vec<f64> = inputs["rolls"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| r.as_f64().unwrap())
                    .collect();
                let karma = inputs.get("karma").and_then(Value::as_i64).unwrap_or(3000) as i32;
                let battlefield = inputs.get("battlefield").and_then(Value::as_bool).unwrap_or(false);
                let mut rng = SliceRng::new(&rolls, 0.0);
                let picks = roll_pk_drop_plan_for_karma(
                    &candidates,
                    karma,
                    battlefield,
                    inputs["dropChance"].as_f64().unwrap(),
                    &mut rng,
                );
                let expected_picks: Vec<usize> = expected["picks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|p| p.as_u64().unwrap() as usize)
                    .collect();
                assert_eq!(picks, expected_picks, "{id}: picks");
                assert_eq!(rng.used(), i(expected, "draws") as usize, "{id}: draws");
            }
            other => panic!("{id}: unknown vector kind {other}"),
        }
    }
}

#[test]
fn karma_death_wash_vectors_match_rust() {
    let root = vectors("karma-exp-wash.json");
    for v in arr(&root, "vectors") {
        let inputs = &v["inputs"];
        if inputs["path"].as_str() != Some("death_exp_loss") {
            continue;
        }
        let id = v["id"].as_str().expect("vector id");
        let expected = &v["expected"];
        let pvp_zone = inputs
            .get("context")
            .and_then(|c| c.get("pvpZone"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let karma = i(inputs, "karmaHeld") as i32;
        let exp = i(inputs, "exp");
        let level = inputs.get("level").and_then(Value::as_i64).unwrap_or(1) as i32;
        let applied = death_karma_wash(karma, exp, level, pvp_zone);
        assert_eq!(applied, i(expected, "appliedKarmaLost") as i32, "{id}: appliedKarmaLost");
        let after = (i64::from(karma) - i64::from(applied)).max(0);
        assert_eq!(after, i(expected, "karmaAfter"), "{id}: karmaAfter");
    }
}
