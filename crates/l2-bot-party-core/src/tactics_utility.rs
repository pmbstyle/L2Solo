//! Pure-safe domain rules and utilities for bot loot etiquette, PvP risk,
//! starter population seed planning, party buff loadout, and rest policy.

use crate::{clamp, f64_cmp_asc, f64_cmp_desc, js_max, js_round};
use std::collections::{HashMap, HashSet};

// ---------------------------------------------------------------------------
// 1. BotLootEtiquette
// ---------------------------------------------------------------------------

pub const LOOT_ADENA_ID: i32 = 57;
pub const LOOT_REQUEST_RANGE: f64 = 1600.0;
pub const LOOT_REQUEST_TTL_MS: f64 = 180_000.0;
pub const LOOT_REQUEST_COOLDOWN_MS: f64 = 120_000.0;
pub const LOOT_PLAYER_REQUEST_COOLDOWN_MS: f64 = 90_000.0;
pub const LOOT_IGNORE_PENALTY_RANGE: f64 = LOOT_REQUEST_RANGE * 1.5;
pub const LOOT_MAX_PENDING_REQUESTS: u32 = 1;
pub const LOOT_MIN_DEMAND_SCORE: f64 = 3.0;

#[derive(Debug, Clone, PartialEq)]
pub struct LootConstants {
    pub adena_id: i32,
    pub request_range: f64,
    pub request_ttl_ms: f64,
    pub request_cooldown_ms: f64,
    pub player_request_cooldown_ms: f64,
    pub ignore_penalty_range: f64,
    pub max_pending_requests: u32,
    pub min_demand_score: f64,
}

pub fn loot_constants() -> LootConstants {
    LootConstants {
        adena_id: LOOT_ADENA_ID,
        request_range: LOOT_REQUEST_RANGE,
        request_ttl_ms: LOOT_REQUEST_TTL_MS,
        request_cooldown_ms: LOOT_REQUEST_COOLDOWN_MS,
        player_request_cooldown_ms: LOOT_PLAYER_REQUEST_COOLDOWN_MS,
        ignore_penalty_range: LOOT_IGNORE_PENALTY_RANGE,
        max_pending_requests: LOOT_MAX_PENDING_REQUESTS,
        min_demand_score: LOOT_MIN_DEMAND_SCORE,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LootItemInfo {
    pub self_id: i32,
    pub name: String,
    pub kind: String,
    pub price: f64,
    pub rank: String,
    pub p_atk: f64,
    pub m_atk: f64,
    pub stackable: bool,
    pub weapon: bool,
    pub armor: bool,
    pub material: bool,
    pub recipe: bool,
    pub shot: bool,
    pub potion: bool,
    pub scroll: bool,
    pub equipment: bool,
    pub consumable: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn loot_build_item_info(
    self_id: i32,
    name: Option<&str>,
    kind: Option<&str>,
    price: f64,
    rank: Option<&str>,
    p_atk: f64,
    m_atk: f64,
    stackable: bool,
    consumable_flag: bool,
) -> LootItemInfo {
    let kind_str = kind.unwrap_or("").to_string();
    let name_str = match name {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => format!("item {self_id}"),
    };
    let rank_str = match rank {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => "none".to_string(),
    };
    let weapon = kind_str.starts_with("Weapon.");
    let armor = kind_str.starts_with("Armor.");
    let material = kind_str == "Other.Material";
    let recipe = kind_str == "Other.Recipe";
    let shot = kind_str == "Other.Shot";
    let potion = kind_str == "Other.Potion";
    let scroll = kind_str == "Other.Scroll";
    let equipment = weapon || armor;
    let consumable =
        consumable_flag || kind_str.contains("Potion") || kind_str.contains("Shot");
    LootItemInfo {
        self_id,
        name: name_str,
        kind: kind_str,
        price: if price.is_finite() { price } else { 0.0 },
        rank: rank_str,
        p_atk: if p_atk.is_finite() { p_atk } else { 0.0 },
        m_atk: if m_atk.is_finite() { m_atk } else { 0.0 },
        stackable,
        weapon,
        armor,
        material,
        recipe,
        shot,
        potion,
        scroll,
        equipment,
        consumable,
    }
}

pub fn loot_is_notable(
    self_id: i32,
    kind: &str,
    equipment: bool,
    price: f64,
    amount: f64,
) -> bool {
    if self_id == LOOT_ADENA_ID || kind == "Other.Arrow" {
        return false;
    }
    if equipment || price >= 75.0 || (amount > 1.0 && price >= 10.0) {
        return true;
    }
    false
}

#[derive(Debug, Clone)]
pub struct LootDemandInput<'a> {
    pub role: &'a str,
    pub caster_role: bool,
    pub caster_weapon: bool,
    pub armor_kind: &'a str,
    pub suitable_weapon: bool,
    pub is_fist_class: bool,
    pub uses_shield: bool,
    pub candidate_weapon_score: f64,
    pub current_weapon_score: f64,
    pub item_name: &'a str,
    pub item_kind: &'a str,
    pub price: f64,
    pub weapon: bool,
    pub armor: bool,
    pub shot: bool,
    pub potion: bool,
    pub scroll: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LootDemandOutput {
    pub score: f64,
    pub reasons: Vec<String>,
    pub reason: String,
}

fn push_demand(score_acc: &mut f64, reasons: &mut Vec<String>, delta: f64, reason: &str) {
    *score_acc += delta;
    if !reason.is_empty() && !reasons.iter().any(|r| r == reason) {
        reasons.push(reason.to_string());
    }
}

pub fn loot_item_demand(input: &LootDemandInput<'_>) -> LootDemandOutput {
    let mut score = 0.0;
    let mut reasons = Vec::new();
    let name = input.item_name.to_lowercase();
    let weapon_type = input.item_kind.replacen("Weapon.", "", 1);
    let armor_type = input.item_kind.replacen("Armor.", "", 1);
    let armor_kind = input.armor_kind.replacen("Armor.", "", 1);
    let weapon_upgrade = input.candidate_weapon_score > input.current_weapon_score;

    if input.weapon {
        if input.role == "archer"
            && input.suitable_weapon
            && weapon_upgrade
            && weapon_type == "Bow"
        {
            push_demand(&mut score, &mut reasons, 6.0, "archer weapon");
        } else if input.role == "dagger"
            && input.suitable_weapon
            && weapon_upgrade
            && weapon_type == "Knife"
        {
            push_demand(&mut score, &mut reasons, 6.0, "dagger weapon");
        } else if input.is_fist_class
            && input.suitable_weapon
            && weapon_upgrade
            && matches!(weapon_type.as_str(), "Fist" | "DualFist")
        {
            push_demand(&mut score, &mut reasons, 6.0, "fist weapon");
        } else if input.caster_role && input.caster_weapon && weapon_upgrade {
            push_demand(&mut score, &mut reasons, 6.0, "caster weapon");
        } else if input.role == "tank"
            && input.suitable_weapon
            && weapon_upgrade
            && matches!(weapon_type.as_str(), "Sword" | "Blunt")
        {
            push_demand(&mut score, &mut reasons, 4.0, "frontline weapon");
        } else if !input.caster_role
            && input.suitable_weapon
            && weapon_upgrade
            && matches!(
                weapon_type.as_str(),
                "Knife" | "Sword" | "GreatSword" | "Pole" | "Blunt" | "Dual"
            )
        {
            push_demand(&mut score, &mut reasons, 4.0, "damage weapon");
        }
    }

    if input.armor {
        if armor_type == "Shield" && input.uses_shield {
            let pts = if input.role == "tank" { 6.0 } else { 4.0 };
            let rsn = if input.role == "tank" {
                "tank gear"
            } else {
                "combat gear"
            };
            push_demand(&mut score, &mut reasons, pts, rsn);
        } else if armor_type == armor_kind || armor_type == "Wear" || armor_type == "Jewel" {
            let pts = if input.role == "tank" { 6.0 } else { 4.0 };
            let rsn = if input.caster_role {
                "caster gear"
            } else {
                "combat gear"
            };
            push_demand(&mut score, &mut reasons, pts, rsn);
        }
    }

    if input.shot {
        if name.contains("spiritshot") && input.caster_role {
            push_demand(&mut score, &mut reasons, 5.0, "caster shots");
        } else if name.contains("soulshot") && !input.caster_role {
            push_demand(&mut score, &mut reasons, 4.0, "weapon shots");
        }
    }

    if input.potion && matches!(input.role, "healer" | "buffer" | "tank") {
        push_demand(&mut score, &mut reasons, 3.0, "survival supplies");
    }

    if input.scroll && name.contains("enchant") {
        push_demand(&mut score, &mut reasons, 3.0, "enchant scroll");
    }

    if input.price >= 250_000.0 {
        push_demand(&mut score, &mut reasons, 3.0, "valuable drop");
    } else if input.price >= 10_000.0 {
        push_demand(&mut score, &mut reasons, 1.0, "valuable drop");
    }

    let reason = reasons
        .first()
        .cloned()
        .unwrap_or_else(|| "useful item".to_string());
    LootDemandOutput {
        score,
        reasons,
        reason,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LootExistingRequest {
    pub bot_id: f64,
    pub self_id: i32,
    pub expires_at: f64,
    pub fulfilled: bool,
}

pub fn loot_can_player_receive_request(
    requests: &[LootExistingRequest],
    player_last_request_at: f64,
    now: f64,
) -> bool {
    let active_count = requests
        .iter()
        .filter(|r| !r.fulfilled && r.expires_at > now)
        .count();
    if active_count >= LOOT_MAX_PENDING_REQUESTS as usize {
        return false;
    }
    !(now - player_last_request_at < LOOT_PLAYER_REQUEST_COOLDOWN_MS)
}

#[allow(clippy::too_many_arguments)]
pub fn loot_is_candidate_eligible(
    bot_id: f64,
    self_id: i32,
    bot_last_request_at: f64,
    now: f64,
    bx: f64,
    by: f64,
    bz: f64,
    nx: f64,
    ny: f64,
    nz: f64,
    requests: &[LootExistingRequest],
) -> bool {
    let dx = bx - nx;
    let dy = by - ny;
    let dz = bz - nz;
    let dist = (dx * dx + dy * dy + dz * dz).sqrt();
    if !(dist <= LOOT_REQUEST_RANGE) {
        return false;
    }
    if !(now - bot_last_request_at >= LOOT_REQUEST_COOLDOWN_MS) {
        return false;
    }
    !requests
        .iter()
        .any(|r| !r.fulfilled && r.expires_at > now && r.bot_id == bot_id && r.self_id == self_id)
}

pub fn loot_pick_best_candidate(scores: &[f64]) -> Option<usize> {
    let mut eligible: Vec<(usize, f64)> = scores
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, s)| s >= LOOT_MIN_DEMAND_SCORE)
        .collect();
    eligible.sort_by(|a, b| f64_cmp_desc(a.1, b.1).then_with(|| a.0.cmp(&b.0)));
    eligible.first().map(|&(idx, _)| idx)
}

#[allow(clippy::too_many_arguments)]
pub fn loot_should_record_ignored_request(
    valid_actors: bool,
    same_follow_session: bool,
    party_companion: bool,
    bot_dead: bool,
    px: f64,
    py: f64,
    pz: f64,
    bx: f64,
    by: f64,
    bz: f64,
) -> bool {
    if !valid_actors || !same_follow_session || !party_companion || bot_dead {
        return false;
    }
    let dx = px - bx;
    let dy = py - by;
    let dz = pz - bz;
    (dx * dx + dy * dy + dz * dz).sqrt() <= LOOT_IGNORE_PENALTY_RANGE
}

pub fn loot_match_trade_request(
    requests: &[LootExistingRequest],
    bot_id: f64,
    moved_items: &[(i32, f64)],
    now: f64,
) -> Option<usize> {
    requests.iter().position(|r| {
        !r.fulfilled
            && r.expires_at > now
            && r.bot_id == bot_id
            && moved_items
                .iter()
                .any(|&(sid, cnt)| sid == r.self_id && cnt > 0.0)
    })
}

// ---------------------------------------------------------------------------
// 2. BotPvpRisk
// ---------------------------------------------------------------------------

pub const PVP_VISIBLE_GAP: f64 = 3.0 * 1.25;

#[inline]
fn js_num_or_zero(v: f64) -> f64 {
    if v.is_nan() || v == 0.0 {
        0.0
    } else {
        v
    }
}

pub fn pvp_same_clan(a_clan_id: f64, b_clan_id: f64) -> bool {
    let a = js_num_or_zero(a_clan_id);
    let b = js_num_or_zero(b_clan_id);
    a > 0.0 && a == b
}

pub fn pvp_same_party(
    both_present: bool,
    same_leader: bool,
    a_companion: bool,
    b_companion: bool,
    a_party_id: Option<&str>,
    b_party_id: Option<&str>,
) -> bool {
    if !both_present {
        return false;
    }
    if same_leader {
        return true;
    }
    if a_companion || b_companion {
        return false;
    }
    match (a_party_id, b_party_id) {
        (Some(a), Some(b)) if !a.is_empty() && a != "forming" && a == b => true,
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn pvp_is_combat_ally(
    actors_valid: bool,
    same_actor: bool,
    other_id: f64,
    threat_id: f64,
    other_online: bool,
    other_dead: bool,
    same_clan_or_party: bool,
    other_target_id: f64,
) -> bool {
    if !actors_valid || same_actor || js_num_or_zero(other_id) == js_num_or_zero(threat_id) {
        return false;
    }
    if !other_online || other_dead {
        return false;
    }
    if same_clan_or_party {
        return true;
    }
    js_num_or_zero(other_target_id) == js_num_or_zero(threat_id)
}

#[derive(Debug, Clone)]
pub struct PvpEvaluateInput<'a> {
    pub hp_ratio: f64,
    pub mp_ratio: f64,
    pub allies: f64,
    pub role: &'a str,
    pub targeted_by_threat: bool,
    pub willing: bool,
    pub verdict: &'a str,
    pub aggression: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PvpEvaluateOutput {
    pub action: String,
    pub score: f64,
    pub reasons: Vec<String>,
}

fn format_js_number(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    format!("{v}")
}

pub fn pvp_evaluate(input: &PvpEvaluateInput<'_>) -> PvpEvaluateOutput {
    let hp_ratio = clamp(js_num_or_zero(input.hp_ratio), 0.0, 1.0);
    let mp_ratio = clamp(js_num_or_zero(input.mp_ratio), 0.0, 1.0);
    let allies = js_max(0.0, js_num_or_zero(input.allies));
    let mut reasons = Vec::new();
    let visible_term = if !input.willing {
        -PVP_VISIBLE_GAP
    } else if input.verdict == "stronger" {
        PVP_VISIBLE_GAP
    } else {
        0.0
    };
    let mut score = visible_term + allies * 1.4;

    if input.targeted_by_threat {
        score += 0.75;
        reasons.push("self_defense".to_string());
    }
    if hp_ratio < 0.25 {
        score -= 3.5;
        reasons.push("critical_hp".to_string());
    } else if hp_ratio < 0.45 {
        score -= 1.75;
        reasons.push("low_hp".to_string());
    }
    if matches!(input.role, "mage" | "healer" | "buffer") && mp_ratio < 0.20 {
        score -= 1.25;
        reasons.push("low_mp".to_string());
    }
    if matches!(input.role, "healer" | "buffer") {
        score -= 0.35;
        reasons.push("support_role".to_string());
    }
    if allies > 0.0 {
        reasons.push(format!("allies:{}", format_js_number(allies)));
    }
    reasons.push(format!("visible:{}", input.verdict));
    score += (input.aggression - 0.5) * 1.5;
    let no_initiation = input.aggression == 0.0 && !input.targeted_by_threat;
    if no_initiation {
        reasons.push("passive_pvp".to_string());
    }
    let fight = !no_initiation && score >= 0.0;
    PvpEvaluateOutput {
        action: if fight { "fight" } else { "flee" }.to_string(),
        score: js_round(score * 100.0) / 100.0,
        reasons,
    }
}

#[derive(Debug, Clone)]
pub struct PvpCombatStrengthInput {
    pub level: f64,
    pub gear_value: f64,
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub cp: f64,
    pub max_cp: f64,
    pub resources: f64,
    pub offense: f64,
    pub speed: f64,
    pub p_def: f64,
    pub m_def: f64,
    pub potion_stock: f64,
    pub summon_power: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PvpCombatStrengthOutput {
    pub level: f64,
    pub gear_value: f64,
    pub hp_ratio: f64,
    pub mp_ratio: f64,
    pub cp_ratio: f64,
    pub combat_factor: f64,
    pub supply_factor: f64,
    pub summon_power: f64,
    pub power: f64,
}

#[inline]
pub fn pvp_ratio(value: f64, max: f64, fallback: f64) -> f64 {
    if max > 0.0 {
        clamp(js_num_or_zero(value) / max, 0.0, 1.0)
    } else {
        fallback
    }
}

#[inline]
fn pvp_relative(value: f64, baseline: f64) -> f64 {
    if value > 0.0 {
        clamp(value / baseline, 0.5, 2.0)
    } else {
        1.0
    }
}

pub fn pvp_combat_strength(input: &PvpCombatStrengthInput) -> PvpCombatStrengthOutput {
    let level = js_max(1.0, js_num_or_zero(input.level));
    let gear_value = js_num_or_zero(input.gear_value);
    let hp_ratio = pvp_ratio(input.hp, input.max_hp, 1.0);
    let mp_ratio = pvp_ratio(input.mp, input.max_mp, 1.0);
    let cp_ratio = pvp_ratio(input.cp, input.max_cp, 0.0);
    let gear_factor = 1.0 + (gear_value / js_max(1000.0, level * level * 50.0)).ln_1p();
    let defense = (pvp_relative(input.p_def, level * 8.0)
        * pvp_relative(input.m_def, level * 6.0))
    .sqrt();
    let combat_factor = (pvp_relative(input.offense, level * 5.0)
        * pvp_relative(input.speed, 333.0)
        * defense)
        .sqrt();
    let supply_factor =
        1.0 + crate::js_min(0.25, input.potion_stock / js_max(1.0, js_num_or_zero(input.max_hp)) * 0.15);
    let summon_power = js_num_or_zero(input.summon_power);
    let power = (level + 5.0).powf(2.3)
        * gear_factor
        * input.resources
        * combat_factor
        * supply_factor
        + summon_power;
    PvpCombatStrengthOutput {
        level,
        gear_value,
        hp_ratio,
        mp_ratio,
        cp_ratio,
        combat_factor,
        supply_factor,
        summon_power,
        power,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PvpDefenseOutput {
    pub action: String,
    pub reasons: Vec<String>,
    pub base_retreat_chance: f64,
}

pub fn pvp_defense_decision(fight: bool, caution: f64, resilience: f64) -> PvpDefenseOutput {
    PvpDefenseOutput {
        action: if fight { "fight" } else { "flee" }.to_string(),
        reasons: vec![
            if fight { "can_win" } else { "outmatched" }.to_string(),
            "self_defense".to_string(),
        ],
        base_retreat_chance: 0.15 + 0.45 * caution + 0.25 * (1.0 - resilience),
    }
}

// ---------------------------------------------------------------------------
// 3. PopulationSeedPlanner
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StarterRegionDef {
    pub id: &'static str,
    pub loc_x: f64,
    pub loc_y: f64,
    pub radius: f64,
}

pub const STARTER_REGIONS: [StarterRegionDef; 5] = [
    StarterRegionDef {
        id: "human",
        loc_x: -80_000.0,
        loc_y: 250_000.0,
        radius: 30_000.0,
    },
    StarterRegionDef {
        id: "elf",
        loc_x: 46_000.0,
        loc_y: 40_000.0,
        radius: 30_000.0,
    },
    StarterRegionDef {
        id: "dark_elf",
        loc_x: 27_000.0,
        loc_y: 11_000.0,
        radius: 30_000.0,
    },
    StarterRegionDef {
        id: "orc",
        loc_x: -57_000.0,
        loc_y: -113_000.0,
        radius: 30_000.0,
    },
    StarterRegionDef {
        id: "dwarf",
        loc_x: 108_000.0,
        loc_y: -175_000.0,
        radius: 30_000.0,
    },
];

#[inline]
fn seed_number(value: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        fallback
    }
}

#[inline]
fn seed_distance_sq(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let dx = seed_number(ax, 0.0) - seed_number(bx, 0.0);
    let dy = seed_number(ay, 0.0) - seed_number(by, 0.0);
    dx * dx + dy * dy
}

pub fn seed_is_playing(activity: Option<&str>) -> bool {
    !matches!(activity, Some("merchant" | "crafting"))
}

pub fn seed_wave_level_threshold(multiplier: f64) -> f64 {
    if seed_number(multiplier, 1.0) >= 50.0 {
        10.0
    } else {
        5.0
    }
}

pub fn seed_next_wave(
    has_population_seed: bool,
    latest_wave: f64,
    latest_cohort_average_level: f64,
    level_threshold: f64,
) -> f64 {
    if !has_population_seed || js_num_or_zero(latest_wave) == 0.0 {
        return 1.0;
    }
    if latest_cohort_average_level >= level_threshold {
        latest_wave + 1.0
    } else {
        latest_wave
    }
}

pub fn seed_batch_size(new_bots_needed: f64, missing_len: f64, configured_batch: f64) -> f64 {
    let normal_batch = js_max(1.0, seed_number(configured_batch, 1.0));
    let n1 = js_num_or_zero(new_bots_needed);
    let needed = if n1 != 0.0 {
        n1
    } else {
        js_num_or_zero(missing_len)
    };
    js_max(normal_batch, needed)
}

pub fn seed_regional_target_counts(
    target_population: f64,
    shares: &[f64],
) -> Vec<(String, u32)> {
    let total = js_max(0.0, seed_number(target_population, 0.0).floor());
    let mut exact = [0.0; 5];
    let mut counts = [0.0; 5];
    let mut sum_counts = 0.0;
    for i in 0..5 {
        let share = shares.get(i).copied().unwrap_or(f64::NAN);
        exact[i] = total * share;
        counts[i] = exact[i].floor();
        sum_counts += counts[i];
    }
    let mut left = total - sum_counts;
    let mut order: [usize; 5] = [0, 1, 2, 3, 4];
    order.sort_by(|&a, &b| {
        let ra = exact[a] - counts[a];
        let rb = exact[b] - counts[b];
        f64_cmp_desc(ra, rb).then_with(|| a.cmp(&b))
    });
    for idx in order {
        if !(left > 0.0) {
            break;
        }
        counts[idx] += 1.0;
        left -= 1.0;
    }
    STARTER_REGIONS
        .iter()
        .enumerate()
        .map(|(i, region)| {
            let c = if counts[i].is_finite() && counts[i] >= 0.0 {
                counts[i].min(u32::MAX as f64) as u32
            } else {
                0
            };
            (region.id.to_string(), c)
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct SeedStateInput {
    pub activity: Option<String>,
    pub account_name: String,
    pub level: f64,
    pub spot_id: String,
    pub population_wave: f64,
    pub starter_region: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SeedSnapshotOutput {
    pub playing: u32,
    pub playing_population: u32,
    pub average_level: f64,
    pub population: u32,
    pub latest_wave: f64,
    pub latest_cohort_average_level: f64,
    pub population_by_starter_region: Vec<(String, u32)>,
    pub has_regional_population: bool,
    pub spots: Vec<(String, u32)>,
    pub has_population_seed: bool,
}

fn is_generated_population(state: &SeedStateInput) -> bool {
    if state.account_name.starts_with("bot_craft_") {
        return false;
    }
    state.account_name.starts_with("bot_pop_") || state.population_wave > 0.0
}

pub fn seed_snapshot(states: &[SeedStateInput]) -> SeedSnapshotOutput {
    let mut playing: u32 = 0;
    let mut playing_population: u32 = 0;
    let mut population: u32 = 0;
    let mut latest_wave: f64 = 0.0;
    let mut level_total: f64 = 0.0;

    let mut region_counts: Vec<(String, u32)> = Vec::new();
    let mut region_idx: HashMap<&str, usize> = HashMap::new();
    let mut spot_counts: Vec<(String, u32)> = Vec::new();
    let mut spot_idx: HashMap<&str, usize> = HashMap::new();

    for state in states {
        let is_play = seed_is_playing(state.activity.as_deref());
        let is_pop = is_generated_population(state);
        if is_play {
            playing += 1;
            level_total += js_max(1.0, seed_number(state.level, 1.0));
            if !state.spot_id.is_empty() {
                if let Some(&idx) = spot_idx.get(state.spot_id.as_str()) {
                    spot_counts[idx].1 += 1;
                } else {
                    spot_idx.insert(state.spot_id.as_str(), spot_counts.len());
                    spot_counts.push((state.spot_id.clone(), 1));
                }
            }
        }
        if is_pop {
            population += 1;
            let wave = if state.population_wave.is_finite() {
                state.population_wave
            } else {
                0.0
            };
            if wave > latest_wave {
                latest_wave = wave;
            }
        }
        if is_play && is_pop {
            playing_population += 1;
            if STARTER_REGIONS
                .iter()
                .any(|entry| entry.id == state.starter_region)
            {
                if let Some(&idx) = region_idx.get(state.starter_region.as_str()) {
                    region_counts[idx].1 += 1;
                } else {
                    region_idx.insert(state.starter_region.as_str(), region_counts.len());
                    region_counts.push((state.starter_region.clone(), 1));
                }
            }
        }
    }

    let mut latest_cohort_count: u32 = 0;
    let mut latest_cohort_level_total: f64 = 0.0;
    for state in states {
        if seed_is_playing(state.activity.as_deref()) && is_generated_population(state) {
            let wave = if state.population_wave.is_finite() {
                state.population_wave
            } else {
                0.0
            };
            if wave == latest_wave {
                latest_cohort_count += 1;
                latest_cohort_level_total += js_max(1.0, seed_number(state.level, 1.0));
            }
        }
    }

    SeedSnapshotOutput {
        playing,
        playing_population,
        average_level: if playing > 0 {
            level_total / (playing as f64)
        } else {
            0.0
        },
        population,
        latest_wave,
        latest_cohort_average_level: if latest_cohort_count > 0 {
            latest_cohort_level_total / (latest_cohort_count as f64)
        } else {
            0.0
        },
        has_regional_population: !region_counts.is_empty(),
        population_by_starter_region: region_counts,
        spots: spot_counts,
        has_population_seed: population > 0,
    }
}

#[derive(Debug, Clone)]
pub struct SeedSpotInput {
    pub orig_idx: u32,
    pub id: String,
    pub id_locale_rank: u32,
    pub min_level: f64,
    pub avg_level: f64,
    pub raid_boss: bool,
    pub loc_x: f64,
    pub loc_y: f64,
}

pub fn seed_eligible_spots(profiles: &[SeedSpotInput], max_mob_level: f64) -> Vec<u32> {
    let max_lv = seed_number(max_mob_level, 1.0);
    let mut filtered: Vec<&SeedSpotInput> = profiles
        .iter()
        .filter(|spot| {
            !spot.raid_boss && {
                let min_lv = seed_number(spot.min_level, 0.0);
                min_lv >= 1.0 && min_lv <= max_lv
            }
        })
        .collect();
    filtered.sort_by(|left, right| {
        f64_cmp_asc(
            seed_number(left.min_level, 0.0),
            seed_number(right.min_level, 0.0),
        )
        .then_with(|| {
            f64_cmp_asc(
                seed_number(left.avg_level, 0.0),
                seed_number(right.avg_level, 0.0),
            )
        })
        .then_with(|| left.id_locale_rank.cmp(&right.id_locale_rank))
        .then_with(|| left.id.cmp(&right.id))
    });
    filtered.into_iter().map(|s| s.orig_idx).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct SeedSlotRef {
    pub orig_idx: u32,
    pub starter_region: String,
}

pub fn seed_starter_slots(
    spots: &[SeedSpotInput],
    bots_per_race: f64,
    waves: f64,
    shares: &[f64],
) -> Vec<SeedSlotRef> {
    let non_raid: Vec<&SeedSpotInput> = spots.iter().filter(|s| !s.raid_boss).collect();
    let starters: Vec<&SeedSpotInput> = non_raid
        .iter()
        .copied()
        .filter(|s| seed_number(s.min_level, 0.0) == 1.0)
        .collect();
    let total_target = (STARTER_REGIONS.len() as f64)
        * js_max(0.0, seed_number(bots_per_race, 30.0))
        * js_max(1.0, seed_number(waves, 1.0));
    let per_region = seed_regional_target_counts(total_target, shares);
    let slots_per_race = per_region.iter().map(|(_, c)| *c).max().unwrap_or(0);
    let fallback: Vec<&SeedSpotInput> = if starters.is_empty() {
        non_raid
    } else {
        starters
    };

    // Precompute sorted candidates once per starter region.
    let mut region_candidates: Vec<Vec<&SeedSpotInput>> = Vec::with_capacity(5);
    for region in &STARTER_REGIONS {
        let max_dist_sq = region.radius * region.radius;
        let mut cands: Vec<(&SeedSpotInput, f64)> = fallback
            .iter()
            .filter_map(|&spot| {
                let dist = seed_distance_sq(spot.loc_x, spot.loc_y, region.loc_x, region.loc_y);
                if dist <= max_dist_sq {
                    Some((spot, dist))
                } else {
                    None
                }
            })
            .collect();
        cands.sort_by(|left, right| {
            f64_cmp_asc(left.1, right.1)
                .then_with(|| left.0.id_locale_rank.cmp(&right.0.id_locale_rank))
                .then_with(|| left.0.id.cmp(&right.0.id))
        });
        region_candidates.push(cands.into_iter().map(|(s, _)| s).collect());
    }

    let mut out = Vec::new();
    for slot in 0..(slots_per_race as usize) {
        for (r_idx, region) in STARTER_REGIONS.iter().enumerate() {
            if slot < (per_region[r_idx].1 as usize) {
                let cands = &region_candidates[r_idx];
                if !cands.is_empty() {
                    let selected = cands[slot % cands.len()];
                    out.push(SeedSlotRef {
                        orig_idx: selected.orig_idx,
                        starter_region: region.id.to_string(),
                    });
                }
            }
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct SeedPlanOutput {
    pub snapshot: SeedSnapshotOutput,
    pub max_population: f64,
    pub level_threshold: f64,
    pub wave: f64,
    pub target_population: f64,
    pub new_bots_needed: u32,
    pub regional_targets: Vec<(String, u32)>,
    pub regional_missing: Vec<(String, u32)>,
    pub eligible_indices: Vec<u32>,
    pub planned_slots: Vec<SeedSlotRef>,
    pub missing_slots: Vec<SeedSlotRef>,
}

pub fn seed_plan(
    profiles: &[SeedSpotInput],
    states: &[SeedStateInput],
    max_population: f64,
    bots_per_race: f64,
    progression_multiplier: f64,
    shares: &[f64],
) -> SeedPlanOutput {
    let current = seed_snapshot(states);
    let limit = js_max(0.0, seed_number(max_population, 0.0));
    let level_threshold = seed_wave_level_threshold(progression_multiplier);
    let wave = seed_next_wave(
        current.has_population_seed,
        current.latest_wave,
        current.latest_cohort_average_level,
        level_threshold,
    );
    let eligible_indices = seed_eligible_spots(profiles, 1.0);
    let eligible_spots: Vec<SeedSpotInput> = eligible_indices
        .iter()
        .filter_map(|&idx| profiles.get(idx as usize).cloned())
        .collect();
    let available = js_max(0.0, limit - (current.population as f64));
    let planned_slots = seed_starter_slots(&eligible_spots, bots_per_race, wave, shares);
    let raw_target =
        (STARTER_REGIONS.len() as f64) * js_max(0.0, seed_number(bots_per_race, 30.0)) * wave;
    let target_population = crate::js_min(limit, raw_target);
    let regional_targets = seed_regional_target_counts(target_population, shares);

    let mut regional_missing: Vec<(String, u32)> = STARTER_REGIONS
        .iter()
        .enumerate()
        .map(|(i, region)| {
            let target = regional_targets[i].1;
            let have = current
                .population_by_starter_region
                .iter()
                .find(|(r, _)| r == region.id)
                .map(|(_, c)| *c)
                .unwrap_or(0);
            (region.id.to_string(), target.saturating_sub(have))
        })
        .collect();

    let new_bots_needed: u32 = if current.has_regional_population {
        regional_missing.iter().map(|(_, c)| *c).sum()
    } else {
        let diff = js_max(0.0, target_population - (current.population as f64));
        if diff.is_finite() {
            diff.min(u32::MAX as f64) as u32
        } else {
            0
        }
    };

    let mut planned_by_id: HashMap<&str, u32> = HashMap::new();
    for slot in &planned_slots {
        if let Some(p) = profiles.get(slot.orig_idx as usize) {
            *planned_by_id.entry(p.id.as_str()).or_insert(0) += 1;
        }
    }
    let mut occupied: HashMap<&str, u32> = HashMap::new();
    for (id, cnt) in &current.spots {
        occupied.insert(id.as_str(), *cnt);
    }

    let max_missing = if available.is_finite() {
        (available.min(new_bots_needed as f64)).max(0.0) as usize
    } else {
        0
    };

    let mut missing_slots = Vec::new();
    for slot in &planned_slots {
        if current.has_regional_population {
            let rem = regional_missing
                .iter()
                .find(|(r, _)| r == &slot.starter_region)
                .map(|(_, c)| *c)
                .unwrap_or(0);
            if rem == 0 {
                continue;
            }
        }
        let Some(spot) = profiles.get(slot.orig_idx as usize) else {
            continue;
        };
        let spot_id = spot.id.as_str();
        let count = occupied.get(spot_id).copied().unwrap_or(0);
        occupied.insert(spot_id, count + 1);
        let cap = planned_by_id.get(spot_id).copied().unwrap_or(0);
        if count < cap {
            if current.has_regional_population {
                if let Some((_, c)) = regional_missing
                    .iter_mut()
                    .find(|(r, _)| r == &slot.starter_region)
                {
                    *c = c.saturating_sub(1);
                }
            }
            if missing_slots.len() < max_missing {
                missing_slots.push(slot.clone());
            }
        }
    }

    SeedPlanOutput {
        snapshot: current,
        max_population: limit,
        level_threshold,
        wave,
        target_population,
        new_bots_needed,
        regional_targets,
        regional_missing,
        eligible_indices,
        planned_slots,
        missing_slots,
    }
}

// ---------------------------------------------------------------------------
// 4. PartyBuffLoadout
// ---------------------------------------------------------------------------

pub const BUFF_ALIASES: &[(&str, &str)] = &[
    ("chant_of_battle", "might"),
    ("power_of_paagrio", "might"),
    ("soul_shield", "shield"),
    ("chant_of_shielding", "shield"),
    ("chant_of_flame", "acumen"),
    ("chant_of_fire", "magic_barrier"),
    ("chant_of_fury", "haste"),
    ("chant_of_rage", "death_whisper"),
    ("chant_of_eagle", "guidance"),
    ("chant_of_vampire", "vampiric_rage"),
    ("chant_of_predator", "focus"),
    ("chant_of_evasion", "agility"),
    ("soul_of_paagrio", "empower"),
    ("wisdom_of_paagrio", "acumen"),
    ("eye_of_paagrio", "death_whisper"),
    ("vision_of_paagrio", "guidance"),
    ("protection_of_paagrio", "bless_shield"),
    ("blessing_of_paagrio", "shield"),
    ("glory_of_paagrio", "magic_barrier"),
    ("tact_of_paagrio", "agility"),
    ("rage_of_paagrio", "berserker_spirit"),
    ("body_of_avatar", "blessed_body"),
    ("prophecy_of_water", "prophecy"),
    ("prophecy_of_fire", "prophecy"),
    ("prophecy_of_wind", "prophecy"),
    ("chant_of_victory", "prophecy"),
    ("warrior_servitor", "prophecy"),
    ("wizard_servitor", "prophecy"),
    ("assassin_servitor", "prophecy"),
    ("final_servitor", "prophecy"),
];

pub const BUFF_STACK_FAMILIES: &[(&str, &str)] = &[
    ("pAtk", "might"),
    ("pDef", "shield"),
    ("SpeedUp", "wind_walk"),
    ("pAtkSpeedUp", "haste"),
    ("mAtkSpeedUp", "acumen"),
    ("mAtk", "empower"),
    ("MagicDefUp", "magic_barrier"),
    ("MaxHPUp", "blessed_body"),
    ("CoV", "prophecy"),
    ("accuracyUp", "guidance"),
    ("cAtk", "death_whisper"),
    ("rCrit", "focus"),
    ("vampRage", "vampiric_rage"),
    ("rEvas", "agility"),
    ("berserk", "berserker_spirit"),
    ("shieldProbUp", "bless_shield"),
    ("max_mp_up", "blessed_soul"),
];

pub const BUFF_PRIORITIES: &[(&str, f64)] = &[
    ("wind_walk", 100.0),
    ("shield", 95.0),
    ("magic_barrier", 90.0),
    ("blessed_body", 90.0),
    ("might", 90.0),
    ("haste", 90.0),
    ("acumen", 90.0),
    ("empower", 85.0),
    ("concentration", 80.0),
    ("focus", 80.0),
    ("death_whisper", 80.0),
    ("vampiric_rage", 80.0),
    ("bless_shield", 75.0),
    ("blessed_soul", 75.0),
    ("guidance", 65.0),
    ("agility", 60.0),
    ("wild_magic", 65.0),
    ("regeneration", 15.0),
    ("song_of_earth", 88.0),
    ("song_of_warding", 88.0),
    ("song_of_hunter", 88.0),
    ("dance_of_warrior", 88.0),
    ("dance_of_fire", 88.0),
    ("dance_of_fury", 88.0),
    ("dance_of_mystic", 88.0),
    ("dance_of_concentration", 88.0),
    ("song_of_wind", 40.0),
    ("song_of_water", 40.0),
    ("song_of_life", 15.0),
    ("dance_of_inspiration", 40.0),
];

pub const BUFF_SITUATIONAL: &[(&str, &str)] = &[
    ("holy_weapon", "undead"),
    ("dance_of_light", "undead"),
    ("song_of_invocation", "undead"),
    ("resist_poison", "poison"),
    ("invigor", "bleed"),
    ("mental_shield", "mental"),
    ("resist_fire", "fire"),
    ("song_of_flame_guard", "fire"),
    ("resist_aqua", "water"),
    ("resist_wind", "wind"),
    ("dance_of_earth_guard", "earth"),
    ("elemental_protection", "elemental"),
    ("resist_shock", "stun"),
];

pub fn buff_normalize(value: &str) -> String {
    let mut split = String::with_capacity(value.len() + 8);
    let mut prev_alnum = false;
    for ch in value.chars() {
        if prev_alnum && ch.is_ascii_uppercase() {
            split.push('_');
        }
        split.push(ch);
        prev_alnum = ch.is_ascii_lowercase() || ch.is_ascii_digit();
    }
    let trimmed = split.trim().to_lowercase();
    let mut out = String::with_capacity(trimmed.len());
    let mut in_ws = false;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            if !in_ws {
                out.push('_');
                in_ws = true;
            }
        } else {
            out.push(ch);
            in_ws = false;
        }
    }
    out
}

pub fn buff_alias(normalized_key: &str) -> &str {
    for &(k, v) in BUFF_ALIASES {
        if k == normalized_key {
            return v;
        }
    }
    normalized_key
}

pub fn buff_stack_family(stack_family: &str) -> Option<&'static str> {
    for &(k, v) in BUFF_STACK_FAMILIES {
        if k == stack_family {
            return Some(v);
        }
    }
    None
}

pub fn buff_family(key: &str, stack_family: Option<&str>) -> String {
    if let Some(sf) = stack_family {
        if !sf.is_empty() {
            return match buff_stack_family(sf) {
                Some(mapped) => mapped.to_string(),
                None => format!("stack:{sf}"),
            };
        }
    }
    let norm = buff_normalize(key);
    buff_alias(&norm).to_string()
}

pub fn buff_priority(group: &str) -> f64 {
    for &(k, p) in BUFF_PRIORITIES {
        if k == group {
            return p;
        }
    }
    if buff_situational_tag(group).is_some() {
        92.0
    } else {
        50.0
    }
}

pub fn buff_situational_tag(key: &str) -> Option<&'static str> {
    for &(k, tag) in BUFF_SITUATIONAL {
        if k == key {
            return Some(tag);
        }
    }
    None
}

pub fn buff_raid_recovery_families(uses_caster_weapon_combat: bool) -> [&'static str; 2] {
    if uses_caster_weapon_combat {
        ["acumen", "empower"]
    } else {
        ["haste", "might"]
    }
}

pub fn buff_can_target(effect: &str, has_shield: Option<bool>) -> bool {
    if effect != "advanced_block" && effect != "bless_shield" {
        return true;
    }
    match has_shield {
        Some(v) => v,
        None => effect != "advanced_block",
    }
}

#[derive(Debug, Clone)]
pub struct BuffUsefulInput<'a> {
    pub effect_raw: &'a str,
    pub can_target_ok: bool,
    pub context_tags: &'a [String],
    pub role: &'a str,
    pub role_class_id: Option<i32>,
    pub uses_caster_weapon_combat: bool,
    pub has_equipped_weapon: bool,
    pub has_melee_weapon: bool,
    pub class_policy_might: Option<bool>,
    pub class_policy_key: Option<bool>,
}

pub fn buff_is_useful(input: &BuffUsefulInput<'_>) -> bool {
    let effect = buff_normalize(input.effect_raw);
    let key = buff_alias(&effect);
    if !input.can_target_ok {
        return false;
    }
    if let Some(tag) = buff_situational_tag(key) {
        if !input.context_tags.iter().any(|t| t == tag) {
            return false;
        }
    }
    if key == "decrease_weight"
        || key == "kiss_of_eva"
        || effect == "dance_of_shadow"
        || effect == "touch_of_life"
    {
        return false;
    }
    if key == "berserker_spirit" {
        return matches!(
            input.role,
            "dagger" | "archer" | "dps" | "spoiler" | "crafter"
        );
    }
    let caster = input.uses_caster_weapon_combat
        || (matches!(input.role_class_id, Some(49 | 50 | 51 | 52))
            && input.has_equipped_weapon
            && !input.has_melee_weapon);
    if matches!(
        key,
        "might" | "haste" | "focus" | "death_whisper" | "guidance" | "vampiric_rage"
    ) && matches!(input.role, "healer" | "buffer")
        && caster
    {
        return false;
    }
    if matches!(
        key,
        "dance_of_warrior"
            | "dance_of_fire"
            | "dance_of_fury"
            | "dance_of_inspiration"
            | "song_of_hunter"
            | "dance_of_light"
    ) {
        return input.class_policy_might == Some(true) && !caster;
    }
    if effect == "prophecy_of_fire" || effect == "prophecy_of_wind" {
        return input.class_policy_might == Some(true) && !caster;
    }
    if effect == "prophecy_of_water" {
        return caster;
    }
    if key == "dance_of_mystic" || effect == "dance_of_siren" {
        return input.role == "mage";
    }
    if key == "dance_of_concentration" {
        return caster;
    }
    if key == "wild_magic" {
        return input.role == "mage";
    }
    input.class_policy_key != Some(false)
}

#[derive(Debug, Clone)]
pub struct BuffEffectInput {
    pub key: String,
    pub stack_family: Option<String>,
    pub included_in_buff_count: bool,
    pub dispellable: bool,
    pub is_buff: bool,
    pub is_debuff: bool,
}

#[derive(Debug, Clone)]
pub struct BuffActorInput {
    pub in_party_actors: bool,
    pub effects: Vec<BuffEffectInput>,
}

#[derive(Debug, Clone)]
pub struct BuffCandidateInput {
    pub skill_idx: u32,
    pub group_idx: u32,
    pub is_aura: bool,
    pub effect_raw: String,
    pub stack_family: Option<String>,
    pub group_locale_rank: u32,
    pub stack_order: f64,
    pub level: f64,
    pub consumed_mp: f64,
    pub provider_id: f64,
    pub skill_self_id: f64,
    pub recipients: Vec<u32>,
    pub beneficiaries_count: u32,
}

#[derive(Debug, Clone)]
pub struct BuffSkillRef {
    pub is_aura: bool,
    pub effect_raw: String,
    pub stack_family: Option<String>,
    pub aura_actors: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BuffChosenOutput {
    pub skill_idx: u32,
    pub group_idx: u32,
    pub key: String,
    pub group: String,
    pub priority: f64,
    pub efficiency: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BuffBuildOutput {
    pub chosen: Vec<BuffChosenOutput>,
    pub selected: Vec<(u32, Vec<String>)>,
}

pub fn buff_build(
    party_actor_count: usize,
    actors: &[BuffActorInput],
    skills: &[BuffSkillRef],
    candidates: &[BuffCandidateInput],
    prefer_group_buffs: bool,
    buff_limit: u32,
    debuff_reserved_slots: u32,
) -> BuffBuildOutput {
    let skill_families: Vec<String> = skills
        .iter()
        .map(|s| buff_family(&s.effect_raw, s.stack_family.as_deref()))
        .collect();

    let n_actors = actors.len();
    let mut used: Vec<u32> = vec![0; n_actors];
    let mut limits: Vec<u32> = vec![0; n_actors];
    let mut selected: Vec<Vec<String>> = vec![Vec::new(); n_actors];
    let mut selected_sets: Vec<HashSet<String>> = vec![HashSet::new(); n_actors];
    let mut selected_families: Vec<HashSet<String>> = vec![HashSet::new(); n_actors];

    for (actor_idx, actor) in actors.iter().enumerate() {
        let mut actor_managed: HashSet<&str> = HashSet::new();
        if actor.in_party_actors {
            let actor_u32 = actor_idx as u32;
            for (s_idx, s) in skills.iter().enumerate() {
                let applies = if s.is_aura {
                    s.aura_actors.contains(&actor_u32)
                } else {
                    actor_idx < party_actor_count
                };
                if applies {
                    actor_managed.insert(skill_families[s_idx].as_str());
                }
            }
        }
        let mut debuff_count: u32 = 0;
        let mut protected_count: u32 = 0;
        for e in &actor.effects {
            if e.is_debuff {
                debuff_count += 1;
            }
            if !e.included_in_buff_count {
                continue;
            }
            let ef = buff_family(&e.key, e.stack_family.as_deref());
            if !actor_managed.contains(ef.as_str()) || !e.dispellable || !e.is_buff {
                protected_count += 1;
                let nk = buff_normalize(&e.key);
                if selected_sets[actor_idx].insert(nk.clone()) {
                    selected[actor_idx].push(nk);
                }
                selected_families[actor_idx].insert(ef);
            }
        }
        used[actor_idx] = protected_count;
        let excess_debuffs = debuff_count.saturating_sub(debuff_reserved_slots);
        limits[actor_idx] = buff_limit.saturating_sub(excess_debuffs);
    }

    struct ResolvedCand<'a> {
        orig_pos: usize,
        cand: &'a BuffCandidateInput,
        key: String,
        group: String,
        priority: f64,
        efficiency: f64,
    }

    let mut resolved: Vec<ResolvedCand<'_>> = candidates
        .iter()
        .enumerate()
        .map(|(orig_pos, cand)| {
            let key = buff_normalize(&cand.effect_raw);
            let group = buff_family(&cand.effect_raw, cand.stack_family.as_deref());
            let priority = buff_priority(&group);
            let efficiency = if cand.recipients.is_empty() {
                0.0
            } else {
                (cand.beneficiaries_count as f64) / (cand.recipients.len() as f64)
            };
            ResolvedCand {
                orig_pos,
                cand,
                key,
                group,
                priority,
                efficiency,
            }
        })
        .collect();

    resolved.sort_by(|a, b| {
        f64_cmp_desc(a.priority, b.priority)
            .then_with(|| a.cand.group_locale_rank.cmp(&b.cand.group_locale_rank))
            .then_with(|| f64_cmp_desc(a.cand.stack_order, b.cand.stack_order))
            .then_with(|| f64_cmp_desc(a.cand.level, b.cand.level))
            .then_with(|| {
                if prefer_group_buffs {
                    b.cand
                        .beneficiaries_count
                        .cmp(&a.cand.beneficiaries_count)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| f64_cmp_desc(a.efficiency, b.efficiency))
            .then_with(|| {
                b.cand
                    .beneficiaries_count
                    .cmp(&a.cand.beneficiaries_count)
            })
            .then_with(|| f64_cmp_asc(a.cand.consumed_mp, b.cand.consumed_mp))
            .then_with(|| f64_cmp_asc(a.cand.provider_id, b.cand.provider_id))
            .then_with(|| f64_cmp_asc(a.cand.skill_self_id, b.cand.skill_self_id))
            .then_with(|| a.orig_pos.cmp(&b.orig_pos))
    });

    let mut chosen = Vec::new();
    for c in resolved {
        let blocked = c.cand.recipients.iter().any(|&a| {
            let idx = a as usize;
            idx >= n_actors
                || selected_families[idx].contains(&c.group)
                || used[idx] >= limits[idx]
        });
        if blocked {
            continue;
        }
        for &a in &c.cand.recipients {
            let idx = a as usize;
            used[idx] += 1;
            if selected_sets[idx].insert(c.key.clone()) {
                selected[idx].push(c.key.clone());
            }
            selected_families[idx].insert(c.group.clone());
        }
        chosen.push(BuffChosenOutput {
            skill_idx: c.cand.skill_idx,
            group_idx: c.cand.group_idx,
            key: c.key,
            group: c.group,
            priority: c.priority,
            efficiency: c.efficiency,
        });
    }

    let selected_out = selected
        .into_iter()
        .enumerate()
        .map(|(i, keys)| (i as u32, keys))
        .collect();

    BuffBuildOutput {
        chosen,
        selected: selected_out,
    }
}

// ---------------------------------------------------------------------------
// 5. RestPolicy
// ---------------------------------------------------------------------------

pub const REST_SOLO_HP: f64 = 0.35;
pub const REST_SOLO_MP: f64 = 0.20;
pub const REST_PARTY_HP: f64 = 0.30;
pub const REST_PARTY_MP: f64 = 0.18;
pub const REST_LOCKED_HP: f64 = 0.95;
pub const REST_LOCKED_MP: f64 = 0.95;
pub const REST_RESTED_HP: f64 = 0.95;
pub const REST_RESTED_MP: f64 = 0.95;
pub const RESTED_CAUTION_SPREAD: f64 = 0.03;
pub const REST_HUNT_MP: f64 = 0.75;
pub const REST_HEALER_MP: f64 = 0.85;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RestLine {
    pub hp: f64,
    pub mp: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RestThresholds {
    pub solo: RestLine,
    pub party: RestLine,
    pub locked: RestLine,
    pub rested: RestLine,
}

pub fn rest_thresholds() -> RestThresholds {
    RestThresholds {
        solo: RestLine {
            hp: REST_SOLO_HP,
            mp: REST_SOLO_MP,
        },
        party: RestLine {
            hp: REST_PARTY_HP,
            mp: REST_PARTY_MP,
        },
        locked: RestLine {
            hp: REST_LOCKED_HP,
            mp: REST_LOCKED_MP,
        },
        rested: RestLine {
            hp: REST_RESTED_HP,
            mp: REST_RESTED_MP,
        },
    }
}

pub fn rest_pet_needs_rest(has_pet: bool, pet_healable: bool, pet_ratio: f64, line: f64) -> bool {
    has_pet && !pet_healable && pet_ratio < line
}

pub fn rest_pet_rested(has_pet: bool, pet_healable: bool, pet_ratio: f64) -> bool {
    !rest_pet_needs_rest(has_pet, pet_healable, pet_ratio, REST_LOCKED_HP)
}

#[allow(clippy::too_many_arguments)]
pub fn rest_below_lines(
    hp_ratio: f64,
    mp_ratio: f64,
    mana_rule: bool,
    party: bool,
    locked: bool,
    has_pet: bool,
    pet_healable: bool,
    pet_ratio: f64,
) -> bool {
    let (hp_lim, mp_lim) = if locked {
        (REST_LOCKED_HP, REST_LOCKED_MP)
    } else if party {
        (REST_PARTY_HP, REST_PARTY_MP)
    } else {
        (REST_SOLO_HP, REST_SOLO_MP)
    };
    hp_ratio < hp_lim
        || (mp_ratio < mp_lim && mana_rule)
        || rest_pet_needs_rest(has_pet, pet_healable, pet_ratio, hp_lim)
}

pub fn rest_rested_line(caution: f64) -> RestLine {
    let shift = if caution.is_finite() {
        (clamp(caution, 0.0, 1.0) - 0.5) * 2.0 * RESTED_CAUTION_SPREAD
    } else {
        0.0
    };
    RestLine {
        hp: REST_RESTED_HP + shift,
        mp: REST_RESTED_MP + shift,
    }
}

pub fn rest_party_hunt_line(is_healer: bool) -> RestLine {
    RestLine {
        hp: REST_LOCKED_HP,
        mp: if is_healer {
            REST_HEALER_MP
        } else {
            REST_HUNT_MP
        },
    }
}

#[allow(clippy::too_many_arguments)]
pub fn rest_over(
    vitals_hp: f64,
    vitals_max_hp: f64,
    vitals_mp: f64,
    vitals_max_mp: f64,
    mana: bool,
    party: bool,
    whole: bool,
    caution: f64,
    line_hp: Option<f64>,
    line_mp: Option<f64>,
    has_pet: bool,
    pet_healable: bool,
    pet_ratio: f64,
) -> bool {
    if !rest_pet_rested(has_pet, pet_healable, pet_ratio) {
        return false;
    }
    let hp = js_num_or_zero(vitals_hp);
    let mp = js_num_or_zero(vitals_mp);
    let max_hp = js_max(1.0, js_num_or_zero(vitals_max_hp));
    let max_mp = js_max(1.0, js_num_or_zero(vitals_max_mp));
    if whole {
        return hp >= max_hp && mp >= max_mp;
    }
    let line = match (line_hp, line_mp) {
        (Some(lhp), Some(lmp)) => RestLine { hp: lhp, mp: lmp },
        _ if party => RestLine {
            hp: REST_LOCKED_HP,
            mp: REST_LOCKED_MP,
        },
        _ => rest_rested_line(caution),
    };
    hp / max_hp >= line.hp && (!mana || mp / max_mp >= line.mp)
}

pub fn rest_raid_ready(
    vitals_hp: f64,
    vitals_max_hp: f64,
    vitals_mp: f64,
    vitals_max_mp: f64,
    paid_hp: f64,
    paid_mp: f64,
    rests_for_mana_party: bool,
) -> bool {
    let hp = vitals_hp + js_max(0.0, js_num_or_zero(paid_hp));
    let mp = vitals_mp + js_max(0.0, js_num_or_zero(paid_mp));
    if !hp.is_finite() || !vitals_max_hp.is_finite() || vitals_max_hp <= 0.0 {
        return false;
    }
    if rests_for_mana_party
        && (!mp.is_finite() || !vitals_max_mp.is_finite() || vitals_max_mp <= 0.0)
    {
        return false;
    }
    !rest_below_lines(
        hp / vitals_max_hp,
        mp / vitals_max_mp,
        rests_for_mana_party,
        true,
        true,
        false,
        false,
        0.0,
    )
}

pub fn rest_sits_to_rest(
    seated_hp: f64,
    seated_mp: f64,
    standing_hp: f64,
    standing_mp: f64,
    missing_hp: f64,
    missing_mp: f64,
    mana: bool,
) -> bool {
    let ticks = |hp_regen: f64, mp_regen: f64| {
        let hp_ticks = js_max(0.0, missing_hp) / js_max(0.01, js_num_or_zero(hp_regen));
        let mp_ticks = if mana {
            js_max(0.0, missing_mp) / js_max(0.01, js_num_or_zero(mp_regen))
        } else {
            0.0
        };
        js_max(hp_ticks, mp_ticks)
    };
    ticks(seated_hp, seated_mp) <= ticks(standing_hp, standing_mp)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_loot_notable_and_demand() {
        assert!(!loot_is_notable(57, "Other.Adena", false, 1000.0, 100.0));
        assert!(!loot_is_notable(17, "Other.Arrow", false, 1000.0, 100.0));
        assert!(loot_is_notable(148, "Weapon.Sword", true, 0.0, 1.0));
        assert!(loot_is_notable(1800, "Other.Material", false, 75.0, 1.0));
        assert!(loot_is_notable(1801, "Other.Material", false, 10.0, 2.0));
        assert!(!loot_is_notable(1801, "Other.Material", false, 10.0, 1.0));

        let d = loot_item_demand(&LootDemandInput {
            role: "healer",
            caster_role: true,
            caster_weapon: true,
            armor_kind: "Armor.Magic",
            suitable_weapon: false,
            is_fist_class: false,
            uses_shield: false,
            candidate_weapon_score: 66.0,
            current_weapon_score: 0.0,
            item_name: "Demon Fangs",
            item_kind: "Weapon.Etc",
            price: 1_520_000.0,
            weapon: true,
            armor: false,
            shot: false,
            potion: false,
            scroll: false,
        });
        assert_eq!(d.score, 9.0);
        assert_eq!(d.reasons, vec!["caster weapon", "valuable drop"]);
        assert_eq!(d.reason, "caster weapon");
    }

    #[test]
    fn test_loot_pick_best_candidate_nan_safe() {
        assert_eq!(loot_pick_best_candidate(&[f64::NAN, 2.5, 4.0, 6.0, 6.0]), Some(3));
        assert_eq!(loot_pick_best_candidate(&[2.9, f64::NAN]), None);
    }

    #[test]
    fn test_loot_ignored_and_trade_match() {
        assert!(loot_should_record_ignored_request(
            true, true, true, false, 0.0, 0.0, 0.0, 1000.0, 0.0, 0.0
        ));
        assert!(!loot_should_record_ignored_request(
            true, true, true, true, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0
        ));
        assert!(!loot_should_record_ignored_request(
            true, true, true, false, 0.0, 0.0, 0.0, 2500.0, 0.0, 0.0
        ));

        let reqs = vec![LootExistingRequest {
            bot_id: 2.0,
            self_id: 148,
            expires_at: 2000.0,
            fulfilled: false,
        }];
        assert_eq!(loot_match_trade_request(&reqs, 2.0, &[(148, 1.0)], 1000.0), Some(0));
        assert_eq!(loot_match_trade_request(&reqs, 2.0, &[(148, 0.0)], 1000.0), None);
    }

    #[test]
    fn test_pvp_risk_evaluate_and_allies() {
        assert!(!pvp_same_clan(0.0, 0.0));
        assert!(pvp_same_clan(10.0, 10.0));
        assert!(pvp_is_combat_ally(
            true, false, 4.0, 2.0, true, false, true, 0.0
        ));
        assert!(!pvp_is_combat_ally(
            true, false, 2.0, 2.0, true, false, true, 0.0
        ));

        let fight = pvp_evaluate(&PvpEvaluateInput {
            hp_ratio: 1.0,
            mp_ratio: 1.0,
            allies: 0.0,
            role: "dps",
            targeted_by_threat: false,
            willing: true,
            verdict: "even",
            aggression: 0.5,
        });
        assert_eq!(fight.action, "fight");
        assert_eq!(fight.score, 0.0);

        let flee_crit = pvp_evaluate(&PvpEvaluateInput {
            hp_ratio: 0.2,
            mp_ratio: 1.0,
            allies: 0.0,
            role: "dps",
            targeted_by_threat: false,
            willing: true,
            verdict: "even",
            aggression: 0.5,
        });
        assert_eq!(flee_crit.action, "flee");
        assert!(flee_crit.reasons.contains(&"critical_hp".to_string()));

        let passive = pvp_evaluate(&PvpEvaluateInput {
            hp_ratio: 1.0,
            mp_ratio: 1.0,
            allies: 2.0,
            role: "dps",
            targeted_by_threat: false,
            willing: true,
            verdict: "stronger",
            aggression: 0.0,
        });
        assert_eq!(passive.action, "flee");
        assert!(passive.reasons.contains(&"passive_pvp".to_string()));
    }

    #[test]
    fn test_seed_planner_largest_remainder_and_waves() {
        // Default raceShares from PopulationIntakePolicy: human 22/100, elf 22/100, dark_elf 23/100, orc 21/100, dwarf 12/100
        let shares = [0.22, 0.22, 0.23, 0.21, 0.12];
        let counts = seed_regional_target_counts(150.0, &shares);
        assert_eq!(
            counts,
            vec![
                ("human".to_string(), 33),
                ("elf".to_string(), 33),
                ("dark_elf".to_string(), 35),
                ("orc".to_string(), 31),
                ("dwarf".to_string(), 18),
            ]
        );
        assert_eq!(seed_wave_level_threshold(1.0), 5.0);
        assert_eq!(seed_wave_level_threshold(50.0), 10.0);
        assert_eq!(seed_next_wave(false, 0.0, 0.0, 5.0), 1.0);
        assert_eq!(seed_next_wave(true, 1.0, 5.0, 5.0), 2.0);
        assert_eq!(seed_next_wave(true, 1.0, 4.9, 5.0), 1.0);

        let spots: Vec<SeedSpotInput> = STARTER_REGIONS
            .iter()
            .enumerate()
            .map(|(i, r)| SeedSpotInput {
                orig_idx: i as u32,
                id: format!("starter_{}", r.id),
                id_locale_rank: i as u32,
                min_level: 1.0,
                avg_level: 1.0,
                raid_boss: false,
                loc_x: r.loc_x,
                loc_y: r.loc_y,
            })
            .collect();
        let plan = seed_plan(&spots, &[], 1700.0, 30.0, 1.0, &shares);
        assert_eq!(plan.wave, 1.0);
        assert_eq!(plan.missing_slots.len(), 150);
    }

    #[test]
    fn test_party_buff_normalize_and_loadout() {
        assert_eq!(buff_normalize("SpeedUp"), "speed_up");
        assert_eq!(buff_normalize("pAtkSpeedUp"), "p_atk_speed_up");
        assert_eq!(buff_normalize("  Holy  Weapon "), "holy_weapon");
        assert_eq!(buff_family("chant_of_battle", None), "might");
        assert_eq!(buff_family("anything", Some("CoV")), "prophecy");
        assert_eq!(buff_family("anything", Some("CustomStack")), "stack:CustomStack");

        assert!(buff_can_target("might", None));
        assert!(!buff_can_target("advanced_block", None));
        assert!(buff_can_target("bless_shield", None));
        assert!(!buff_can_target("bless_shield", Some(false)));

        let tags = vec!["fire".to_string()];
        assert!(buff_is_useful(&BuffUsefulInput {
            effect_raw: "resist_fire",
            can_target_ok: true,
            context_tags: &tags,
            role: "dps",
            role_class_id: Some(0),
            uses_caster_weapon_combat: false,
            has_equipped_weapon: true,
            has_melee_weapon: true,
            class_policy_might: Some(true),
            class_policy_key: None,
        }));
        assert!(!buff_is_useful(&BuffUsefulInput {
            effect_raw: "resist_aqua",
            can_target_ok: true,
            context_tags: &tags,
            role: "dps",
            role_class_id: Some(0),
            uses_caster_weapon_combat: false,
            has_equipped_weapon: true,
            has_melee_weapon: true,
            class_policy_might: Some(true),
            class_policy_key: None,
        }));
    }

    #[test]
    fn test_rest_policy_rules() {
        let line = rest_rested_line(0.0);
        assert!((line.hp - 0.92).abs() < 1e-12);
        let line_high = rest_rested_line(1.0);
        assert!((line_high.hp - 0.98).abs() < 1e-12);
        let line_nan = rest_rested_line(f64::NAN);
        assert!((line_nan.hp - 0.95).abs() < 1e-12);

        assert!(rest_below_lines(0.34, 1.0, false, false, false, false, false, 1.0));
        assert!(!rest_below_lines(0.35, 0.19, false, false, false, false, false, 1.0));
        assert!(rest_below_lines(0.35, 0.19, true, false, false, false, false, 1.0));
        assert!(rest_below_lines(1.0, 1.0, false, false, false, true, false, 0.34));
        assert!(!rest_below_lines(1.0, 1.0, false, false, false, true, true, 0.10));

        assert!(!rest_raid_ready(90.0, 100.0, 100.0, 100.0, 0.0, 0.0, false));
        assert!(rest_raid_ready(90.0, 100.0, 100.0, 100.0, 5.0, 0.0, false));
        assert!(rest_sits_to_rest(10.0, 10.0, 5.0, 11.0, 100.0, 100.0, true));
        assert!(!rest_sits_to_rest(10.0, 10.0, 5.0, 11.0, 0.0, 100.0, true));
    }
}
