//! Pure-safe Rust domain kernels for `BackgroundResolver.js` cold simulation:
//! - Travel interpolation & arrival (`resolve_travel`)
//! - Death recovery & PvP recovery (`resolve_death_recovery`)
//! - Solo pre-round lifecycle gate (`solo_pre_gate`)
//! - Solo round planning & finalization (`solo_round_plan`, `solo_round_finalize`)
//! - Buff planning, held checks, and stack replacement (`plan_buffs`, `buff_due_any`, `replace_cold_buff`)
//! - Music / dance selection & solo MP payout (`choose_music`, `solo_music_gain`)
//!
//! Zero external dependencies, zero `napi` dependencies, `#![forbid(unsafe_code)]`
//! inherited from crate root, deterministic across platforms, safe for `worker_threads`.

use crate::{clamp, f64_cmp_asc, f64_cmp_desc, js_max, js_min, js_round};
use std::collections::HashSet;

pub const BUFF_LIMIT: i32 = 20;
pub const DEBUFF_RESERVED_SLOTS: i32 = 10;
pub const BUFF_RECAST_SHARE: f64 = 0.25;
pub const BUFF_RECAST_MAX_MS: f64 = 120_000.0;
pub const SPOT_CELL_SIZE_SQ: f64 = 36_000_000.0; // 6000 * 6000 fallback if spawnArea unset

#[inline]
fn num_or(v: f64, fallback: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

#[inline]
fn nonneg(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        0.0
    }
}

#[inline]
fn pos_or(v: f64, fallback: f64) -> f64 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        fallback
    }
}

// ============================================================================
// 1. Travel resolution
// ============================================================================

#[derive(Debug, Clone)]
pub struct TravelInput {
    pub bot_name: String,
    pub from_x: f64,
    pub from_y: f64,
    pub from_z: f64,
    pub to_x: f64,
    pub to_y: f64,
    pub to_z: f64,
    pub started_at: f64,
    pub arrival_at: f64,
    pub timestamp: f64,
    pub town_name: Option<String>,
    pub region_name: Option<String>,
    pub current_region: Option<String>,
    pub via_town: Option<String>,
    pub station_id: Option<String>,
    pub reason: Option<String>,
    pub method: Option<String>,
    pub arrival_activity: Option<String>,
    pub arrival_event: Option<String>,
    pub has_travel_spot_id: bool,
    pub clear_market_return: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TravelOutput {
    pub activity: String,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub arrived: bool,
    pub progress: f64,
    pub use_travel_spot_id: bool,
    pub clear_travel: bool,
    pub clear_market_return: bool,
    pub next_resolve_at: f64,
    pub current_region: Option<String>,
    pub event_type: Option<String>,
    pub event_summary: Option<String>,
    pub event_weight: Option<f64>,
    pub meta_town_name: Option<String>,
    pub meta_station_id: Option<String>,
    pub meta_reason: Option<String>,
    pub debug_town_name: Option<String>,
    pub debug_arrival_activity: String,
}

fn non_empty(opt: &Option<String>) -> Option<&str> {
    opt.as_deref().filter(|s| !s.is_empty())
}

pub fn resolve_travel(input: &TravelInput) -> TravelOutput {
    let town = non_empty(&input.town_name);
    let reason = non_empty(&input.reason);
    let method = non_empty(&input.method);

    let is_legacy_giran = town == Some("Giran")
        && matches!(
            reason,
            Some("market_sale_inventory" | "market_search_for_weapon" | "market_search_for_gear")
        )
        && !matches!(method, Some("soe_gatekeeper" | "walk_gatekeeper"));

    let native_transit = matches!(
        method,
        Some("soe_gatekeeper" | "gatekeeper_spot" | "walk_gatekeeper")
    ) || matches!(
        reason,
        Some(
            "component_craft"
                | "component_craft_return"
                | "equipment_craft"
                | "equipment_craft_return"
                | "dual_sword_combine"
                | "dual_sword_combine_return"
                | "return_after_market"
        )
    );

    let progress = if is_legacy_giran {
        1.0
    } else if native_transit {
        if input.timestamp >= input.arrival_at {
            1.0
        } else {
            0.0
        }
    } else {
        let span = js_max(1.0, input.arrival_at - input.started_at);
        clamp((input.timestamp - input.started_at) / span, 0.0, 1.0)
    };

    let loc_x = js_round(input.from_x + (input.to_x - input.from_x) * progress);
    let loc_y = js_round(input.from_y + (input.to_y - input.from_y) * progress);
    let loc_z = js_round(input.from_z + (input.to_z - input.from_z) * progress);

    let arrived = progress >= 1.0;
    let arrival_activity = non_empty(&input.arrival_activity)
        .unwrap_or("shopping")
        .to_string();
    let bot_name = if input.bot_name.is_empty() {
        "Bot"
    } else {
        input.bot_name.as_str()
    };

    let current_region = if arrived {
        non_empty(&input.region_name)
            .or(town)
            .or_else(|| non_empty(&input.current_region))
            .map(|s| s.to_string())
    } else {
        input.current_region.clone()
    };

    let (event_type, event_summary, event_weight, meta_town, meta_station, meta_reason) =
        if arrived {
            let etype = non_empty(&input.arrival_event)
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    if arrival_activity == "crafting" {
                        "arrived_craft_station".to_string()
                    } else {
                        "arrived_town".to_string()
                    }
                });
            let region_label = non_empty(&input.region_name).unwrap_or("the hunting area");
            let via_label = non_empty(&input.via_town).unwrap_or("town");
            let town_label = town.unwrap_or("town");
            let station_label = non_empty(&input.station_id).unwrap_or("a Giran craft station");

            let summary = if method == Some("walk") {
                format!("{bot_name} reached {region_label} on foot")
            } else if method == Some("walk_gatekeeper") {
                format!(
                    "{bot_name} walked to {via_label} without a Scroll of Escape and reached {town_label}"
                )
            } else if arrival_activity == "shopping" {
                format!("{bot_name} used SoE via {via_label} and reached {town_label} to shop")
            } else if arrival_activity == "crafting" {
                format!("{bot_name} arrived at {station_label} via SoE and gatekeeper")
            } else {
                format!("{bot_name} reached {region_label} via gatekeeper")
            };
            (
                Some(etype),
                Some(summary),
                Some(2.0),
                town.map(|s| s.to_string()),
                non_empty(&input.station_id).map(|s| s.to_string()),
                reason.map(|s| s.to_string()),
            )
        } else {
            (None, None, None, None, None, None)
        };

    let next_resolve_at = if arrived && (arrival_activity == "shopping" || arrival_activity == "crafting") {
        input.timestamp
    } else if arrived {
        input.timestamp + 30_000.0
    } else {
        input.arrival_at
    };

    TravelOutput {
        activity: if arrived {
            arrival_activity.clone()
        } else {
            "traveling".to_string()
        },
        loc_x,
        loc_y,
        loc_z,
        arrived,
        progress,
        use_travel_spot_id: arrived && input.has_travel_spot_id,
        clear_travel: arrived,
        clear_market_return: arrived && input.clear_market_return,
        next_resolve_at,
        current_region,
        event_type,
        event_summary,
        event_weight,
        meta_town_name: meta_town,
        meta_station_id: meta_station,
        meta_reason,
        debug_town_name: town.map(|s| s.to_string()),
        debug_arrival_activity: arrival_activity,
    }
}

// ============================================================================
// 2. Death recovery
// ============================================================================

#[derive(Debug, Clone)]
pub struct DeathRecoveryInput {
    pub bot_name: String,
    pub current_region: Option<String>,
    pub pvp_recover_until: f64,
    pub timestamp: f64,
    pub died_at: f64,
    pub max_hp: f64,
    pub max_mp: f64,
    pub mp: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeathRecoveryOutput {
    pub pvp_pending: bool,
    pub next_resolve_at: f64,
    pub done_at: f64,
    pub respawn_delay_ms: f64,
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub start_at: f64,
    pub clear_pvp: bool,
    pub event_summary: String,
}

pub fn resolve_death_recovery(input: &DeathRecoveryInput) -> DeathRecoveryOutput {
    let pvp_recovery = num_or(input.pvp_recover_until, 0.0);
    if pvp_recovery > input.timestamp {
        return DeathRecoveryOutput {
            pvp_pending: true,
            next_resolve_at: pvp_recovery,
            done_at: 0.0,
            respawn_delay_ms: 0.0,
            hp: 0.0,
            max_hp: 0.0,
            mp: 0.0,
            max_mp: 0.0,
            start_at: 0.0,
            clear_pvp: false,
            event_summary: String::new(),
        };
    }

    let has_pvp = pvp_recovery != 0.0;
    let respawn_delay_ms = if has_pvp { 1_000.0 } else { 90_000.0 };
    let start_at = if has_pvp {
        input.timestamp
    } else {
        input.died_at
    };
    let max_hp = input.max_hp;
    let max_mp = input.max_mp;
    let hp = js_max(1.0, js_round(num_or(max_hp, 0.0) * 0.7));
    let mp = clamp(num_or(input.mp, 0.0), 0.0, max_mp);
    let bot_name = if input.bot_name.is_empty() {
        "Bot"
    } else {
        input.bot_name.as_str()
    };
    let region = non_empty(&input.current_region).unwrap_or("the hunting area");

    DeathRecoveryOutput {
        pvp_pending: false,
        next_resolve_at: start_at + respawn_delay_ms,
        done_at: start_at,
        respawn_delay_ms,
        hp,
        max_hp,
        mp,
        max_mp,
        start_at,
        clear_pvp: has_pvp,
        event_summary: format!("{bot_name} recovered after dying near {region}"),
    }
}

// ============================================================================
// 3. Solo pre-round lifecycle gate
// ============================================================================

#[derive(Debug, Clone)]
pub struct SoloPreGateInput {
    pub bot_name: String,
    pub activity: String,
    pub hp: f64,
    pub karma_blocks_town: bool,
    pub raid_supply_expires_at: Option<f64>,
    pub has_supply_errand: bool,
    pub supply_errand_expires_at: f64,
    pub supply_errand_native_meeting: bool,
    pub has_market_return: bool,
    pub current_region: Option<String>,
    pub home_region: Option<String>,
    pub has_spot: bool,
    pub timestamp: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SoloPreGateOutput {
    pub action: String,
    pub patch_activity: Option<String>,
    pub clear_travel: bool,
    pub clear_supply_errand: bool,
    pub last_reason: Option<String>,
    pub use_spot_on_recovery: bool,
    pub region_out: Option<String>,
    pub event_type: Option<String>,
    pub event_summary: Option<String>,
    pub event_weight: Option<f64>,
    pub event_wait: Option<String>,
    pub next_resolve_at: f64,
    pub debug_reason: Option<String>,
    pub debug_activity: Option<String>,
    pub include_fights_wins: bool,
}

pub fn solo_pre_gate(input: &SoloPreGateInput) -> Option<SoloPreGateOutput> {
    let bot_name = if input.bot_name.is_empty() {
        "Bot"
    } else {
        input.bot_name.as_str()
    };
    let act = input.activity.as_str();

    if act == "traveling" && input.karma_blocks_town {
        return Some(SoloPreGateOutput {
            action: "karma_blocks_town".to_string(),
            patch_activity: Some("hunting".to_string()),
            clear_travel: true,
            clear_supply_errand: false,
            last_reason: None,
            use_spot_on_recovery: false,
            region_out: None,
            event_type: None,
            event_summary: None,
            event_weight: None,
            event_wait: None,
            next_resolve_at: input.timestamp + 1_000.0,
            debug_reason: Some("karma_blocks_town".to_string()),
            debug_activity: None,
            include_fights_wins: false,
        });
    }

    if let Some(expires_at) = input.raid_supply_expires_at {
        if act != "dead" && input.hp > 0.0 {
            let shopping = act == "shopping" || act == "merchant";
            return Some(SoloPreGateOutput {
                action: "raid_supply_preparing".to_string(),
                patch_activity: Some(if shopping { "shopping" } else { "party_wait" }.to_string()),
                clear_travel: false,
                clear_supply_errand: false,
                last_reason: None,
                use_spot_on_recovery: false,
                region_out: None,
                event_type: None,
                event_summary: None,
                event_weight: None,
                event_wait: if shopping {
                    None
                } else {
                    Some("raid_supply_preparing".to_string())
                },
                next_resolve_at: if shopping {
                    input.timestamp + 30_000.0
                } else {
                    expires_at
                },
                debug_reason: Some("raid_supply_preparing".to_string()),
                debug_activity: None,
                include_fights_wins: true,
            });
        }
    }

    if input.has_supply_errand {
        let expires_at = num_or(input.supply_errand_expires_at, 0.0);
        let deadline = !input.supply_errand_native_meeting && expires_at > 0.0;
        if deadline && input.timestamp >= expires_at {
            return Some(SoloPreGateOutput {
                action: "supply_errand_expired".to_string(),
                patch_activity: Some("hunting".to_string()),
                clear_travel: false,
                clear_supply_errand: true,
                last_reason: Some("supply_errand_expired".to_string()),
                use_spot_on_recovery: false,
                region_out: None,
                event_type: Some("supply_errand_expired".to_string()),
                event_summary: Some(format!(
                    "{bot_name} abandoned an expired companion supply errand and resumed hunting"
                )),
                event_weight: Some(2.0),
                event_wait: None,
                next_resolve_at: input.timestamp + 30_000.0,
                debug_reason: None,
                debug_activity: Some("supply_errand_expired".to_string()),
                include_fights_wins: false,
            });
        }
        return Some(SoloPreGateOutput {
            action: "supply_errand".to_string(),
            patch_activity: Some("shopping".to_string()),
            clear_travel: false,
            clear_supply_errand: false,
            last_reason: None,
            use_spot_on_recovery: false,
            region_out: None,
            event_type: None,
            event_summary: None,
            event_weight: None,
            event_wait: None,
            next_resolve_at: if deadline {
                expires_at
            } else {
                input.timestamp + 30_000.0
            },
            debug_reason: None,
            debug_activity: Some("supply_errand".to_string()),
            include_fights_wins: false,
        });
    }

    let stale_shopping = act == "shopping"
        && !input.has_market_return
        && !input.has_supply_errand
        && non_empty(&input.current_region) != Some("Giran");
    if stale_shopping && input.has_spot {
        return Some(SoloPreGateOutput {
            action: "shopping_recovered".to_string(),
            patch_activity: Some("hunting".to_string()),
            clear_travel: false,
            clear_supply_errand: false,
            last_reason: None,
            use_spot_on_recovery: true,
            region_out: non_empty(&input.home_region)
                .or_else(|| non_empty(&input.current_region))
                .map(|s| s.to_string()),
            event_type: Some("shopping_recovered".to_string()),
            event_summary: Some(format!(
                "{bot_name} left a stale town-shopping state and returned to hunting"
            )),
            event_weight: Some(1.0),
            event_wait: None,
            next_resolve_at: input.timestamp + 30_000.0,
            debug_reason: None,
            debug_activity: Some("shopping_recovered".to_string()),
            include_fights_wins: false,
        });
    }

    if act == "shopping" || act == "merchant" || act == "crafting" {
        let step = if act == "shopping" { 120_000.0 } else { 60_000.0 };
        return Some(SoloPreGateOutput {
            action: act.to_string(),
            patch_activity: Some(act.to_string()),
            clear_travel: false,
            clear_supply_errand: false,
            last_reason: None,
            use_spot_on_recovery: false,
            region_out: None,
            event_type: None,
            event_summary: None,
            event_weight: None,
            event_wait: None,
            next_resolve_at: input.timestamp + step,
            debug_reason: None,
            debug_activity: Some(act.to_string()),
            include_fights_wins: false,
        });
    }

    None
}

// ============================================================================
// 5. Solo round planning & finalization
// ============================================================================

#[derive(Debug, Clone)]
pub struct SpotEntryShareInput {
    pub count: f64,
    pub production: Option<f64>,
    pub share: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct SoloRoundPlanInput {
    pub spot_density: f64,
    pub spawn_area: Option<f64>,
    pub raid_boss: bool,
    pub entries: Vec<SpotEntryShareInput>,
    pub has_shares: bool,
    pub run_spd: f64,
    pub attack_reach: f64,
    pub elapsed_ms: f64,
    pub spot_hunters: f64,
    pub has_share_spot_match: bool,
    pub prev_carry: f64,
    pub timestamp: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SoloRoundPlanOutput {
    pub round_start: f64,
    pub density: f64,
    pub walk_ms: f64,
    pub fights: f64,
    pub share: Option<f64>,
    pub share_mobs: f64,
    pub action_budget: f64,
}

pub fn solo_walk_ms(density: f64, run_spd: f64, spawn_area: Option<f64>, reach: f64) -> f64 {
    let area = match spawn_area {
        Some(a) if a.is_finite() && a > 0.0 => js_max(1.0, a),
        _ => SPOT_CELL_SIZE_SQ,
    };
    let d = pos_or(density, 1.0);
    let d_clamped = js_max(1.0, d);
    let r = nonneg(reach);
    let spacing = js_max(0.0, area.sqrt() / (2.0 * d_clamped.sqrt()) - r);
    let spd = js_max(1.0, pos_or(run_spd, 1.0));
    js_round(spacing / spd * 1000.0)
}

pub fn solo_round_plan(input: &SoloRoundPlanInput) -> SoloRoundPlanOutput {
    let round_start = input.timestamp - input.elapsed_ms;
    let base_density = pos_or(input.spot_density, 1.0);

    let density = if !input.has_shares {
        base_density
    } else {
        let mut total = 0.0;
        let mut admitted = 0.0;
        for e in &input.entries {
            if let Some(sh) = e.share {
                let count = js_max(1.0, pos_or(e.count, 1.0));
                total += count;
                admitted += count * sh;
            }
        }
        if total > 0.0 {
            base_density * admitted / total
        } else {
            base_density
        }
    };

    let walk_ms = solo_walk_ms(density, input.run_spd, input.spawn_area, input.attack_reach);
    let fights = (input.elapsed_ms / js_max(1.0, walk_ms)).ceil() + 1.0;

    let mut rows = 0usize;
    let mut production = 0.0;
    let mut admitted_prod = 0.0;
    for e in &input.entries {
        if let Some(prod) = e.production {
            if prod.is_finite() {
                rows += 1;
                production += prod;
                let mult = if input.has_shares {
                    e.share.unwrap_or(0.0)
                } else {
                    1.0
                };
                admitted_prod += prod * mult;
            }
        }
    }
    let share = if rows == 0 || input.raid_boss || production <= 0.0 {
        None
    } else {
        Some(
            admitted_prod * input.elapsed_ms
                / 3_600_000.0
                / js_max(1.0, pos_or(input.spot_hunters, 1.0)),
        )
    };
    let share_carry = if share.is_some() && input.has_share_spot_match {
        num_or(input.prev_carry, 0.0)
    } else {
        0.0
    };
    let share_mobs = match share {
        Some(s) => s + share_carry,
        None => f64::INFINITY,
    };

    SoloRoundPlanOutput {
        round_start,
        density,
        walk_ms,
        fights,
        share,
        share_mobs,
        action_budget: fights * 48.0,
    }
}

#[derive(Debug, Clone)]
pub struct SoloRoundFinalizeInput {
    pub bot_name: String,
    pub spot_name: String,
    pub no_prey: bool,
    pub unhuntable: bool,
    pub share: Option<f64>,
    pub share_mobs: f64,
    pub mobs_killed: f64,
    pub wins: f64,
    pub died: bool,
    pub done_at: f64,
    pub rest_until: Option<f64>,
    pub rng_roll: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SoloRoundFinalizeOutput {
    pub carry_out: Option<f64>,
    pub empty_ground_action: i32, // 0 = unchanged, 1 = set spot.id, 2 = clear to null
    pub next_resolve_at: f64,
    pub hunt_event_summary: Option<String>,
    pub hunt_event_weight: Option<f64>,
}

pub fn solo_round_finalize(input: &SoloRoundFinalizeInput) -> SoloRoundFinalizeOutput {
    let carry_out = input.share.map(|_| {
        let left = input.share_mobs - input.mobs_killed;
        let rem = if left < 0.0 { left } else { left % 1.0 };
        js_round(rem * 1000.0) / 1000.0
    });
    let empty_ground_action = if input.unhuntable {
        1
    } else if !input.no_prey {
        2
    } else {
        0
    };
    let next_resolve_at = if input.died {
        input.done_at
    } else if let Some(ru) = input.rest_until.filter(|v| v.is_finite() && *v > 0.0) {
        ru
    } else {
        input.done_at + 30_000.0 + js_round(input.rng_roll * 90_000.0)
    };
    let bot_name = if input.bot_name.is_empty() {
        "Bot"
    } else {
        input.bot_name.as_str()
    };
    let (hunt_event_summary, hunt_event_weight) = if input.wins > 0.0 && !input.died {
        (
            Some(format!(
                "{bot_name} won {} fights near {}",
                input.wins, input.spot_name
            )),
            Some(if input.wins >= 3.0 { 2.0 } else { 1.0 }),
        )
    } else {
        (None, None)
    };
    SoloRoundFinalizeOutput {
        carry_out,
        empty_ground_action,
        next_resolve_at,
        hunt_event_summary,
        hunt_event_weight,
    }
}

// ============================================================================
// 6. Buff planning, held checks, and stack replacement
// ============================================================================

#[derive(Debug, Clone)]
pub struct EffectSnapshot {
    pub key: String,
    pub id: u32,
    pub level: f64,
    pub effect_type: String,
    pub toggle: bool,
    pub dispellable: bool,
    pub expires_at: Option<f64>,
    pub stack_family: Option<String>,
    pub stack_order: Option<f64>,
    pub reg_hp: f64,
    pub run_spd_add: f64,
    pub p_atk_mul: f64,
    pub p_def_mul: f64,
    pub p_atk_spd_mul: f64,
    pub cast_spd_mul: f64,
    pub m_atk_mul: f64,
}

#[derive(Debug, Clone)]
pub struct BuffActorInput {
    pub id: f64,
    pub dead: bool,
    pub clan_id: f64,
    pub weapon_mask: u32,
    pub class_id: f64,
    pub role: String,
    pub is_party_caster_support: bool,
    pub is_caster: bool,
    pub has_shield: bool,
    pub weapon_kind: String,
    pub effects: Vec<EffectSnapshot>,
}

#[derive(Debug, Clone)]
pub struct BuffSkillInput {
    pub provider_idx: u32,
    pub skill_idx: u32,
    pub self_id: u32,
    pub level: f64,
    pub mp: f64,
    pub buff_time: f64,
    pub duration_ms: Option<f64>,
    pub effect: String,
    pub stack_family: Option<String>,
    pub stack_order: Option<f64>,
    pub target: String,
    pub is_dance: bool,
    pub skill_type: String,
    pub has_condition: bool,
    pub weapons_allowed: u32,
    pub passive: bool,
    pub effect_type: String,
    pub cooldown_until: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedBuffAction {
    pub provider_idx: u32,
    pub skill_idx: u32,
    pub recipient_indices: Vec<u32>,
}

pub fn normalize_buff_key(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 8);
    let chars: Vec<char> = value.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if i > 0 && c.is_ascii_uppercase() && (chars[i - 1].is_ascii_lowercase() || chars[i - 1].is_ascii_digit()) {
            out.push('_');
        }
        out.push(c);
    }
    let trimmed = out.trim();
    let mut final_str = String::with_capacity(trimmed.len());
    let mut in_ws = false;
    for c in trimmed.chars() {
        if c.is_whitespace() {
            if !in_ws {
                final_str.push('_');
                in_ws = true;
            }
        } else {
            in_ws = false;
            for lc in c.to_lowercase() {
                final_str.push(lc);
            }
        }
    }
    final_str
}

fn buff_alias(key: &str) -> &str {
    match key {
        "chant_of_battle" | "power_of_paagrio" => "might",
        "soul_shield" | "chant_of_shielding" => "shield",
        "chant_of_flame" | "wisdom_of_paagrio" => "acumen",
        "chant_of_fire" | "glory_of_paagrio" => "magic_barrier",
        "chant_of_fury" => "haste",
        "chant_of_rage" | "eye_of_paagrio" => "death_whisper",
        "chant_of_eagle" | "vision_of_paagrio" => "guidance",
        "chant_of_vampire" => "vampiric_rage",
        "chant_of_predator" => "focus",
        "chant_of_evasion" | "tact_of_paagrio" => "agility",
        "soul_of_paagrio" => "empower",
        "protection_of_paagrio" => "bless_shield",
        "blessing_of_paagrio" => "shield",
        "rage_of_paagrio" => "berserker_spirit",
        "body_of_avatar" => "blessed_body",
        "prophecy_of_water" | "prophecy_of_fire" | "prophecy_of_wind" | "chant_of_victory"
        | "warrior_servitor" | "wizard_servitor" | "assassin_servitor" | "final_servitor" => "prophecy",
        _ => key,
    }
}

fn stack_family_benefit(sf: &str) -> Option<&'static str> {
    match sf {
        "pAtk" => Some("might"),
        "pDef" => Some("shield"),
        "SpeedUp" => Some("wind_walk"),
        "pAtkSpeedUp" => Some("haste"),
        "mAtkSpeedUp" => Some("acumen"),
        "mAtk" => Some("empower"),
        "MagicDefUp" => Some("magic_barrier"),
        "MaxHPUp" => Some("blessed_body"),
        "CoV" => Some("prophecy"),
        "accuracyUp" => Some("guidance"),
        "cAtk" => Some("death_whisper"),
        "rCrit" => Some("focus"),
        "vampRage" => Some("vampiric_rage"),
        "rEvas" => Some("agility"),
        "berserk" => Some("berserker_spirit"),
        "shieldProbUp" => Some("bless_shield"),
        "max_mp_up" => Some("blessed_soul"),
        _ => None,
    }
}

pub fn buff_family(key: &str, stack_family: Option<&str>) -> String {
    if let Some(sf) = stack_family.filter(|s| !s.is_empty()) {
        if let Some(mapped) = stack_family_benefit(sf) {
            return mapped.to_string();
        }
        return format!("stack:{sf}");
    }
    let norm = normalize_buff_key(key);
    buff_alias(&norm).to_string()
}

fn buff_priority(group: &str) -> i32 {
    match group {
        "wind_walk" => 100,
        "shield" => 95,
        "magic_barrier" | "blessed_body" | "might" | "haste" | "acumen" => 90,
        "song_of_earth" | "song_of_warding" | "song_of_hunter" | "dance_of_warrior"
        | "dance_of_fire" | "dance_of_fury" | "dance_of_mystic" | "dance_of_concentration" => 88,
        "empower" => 85,
        "concentration" | "focus" | "death_whisper" | "vampiric_rage" => 80,
        "bless_shield" | "blessed_soul" => 75,
        "guidance" | "wild_magic" => 65,
        "agility" => 60,
        "song_of_wind" | "song_of_water" | "dance_of_inspiration" => 40,
        "regeneration" | "song_of_life" => 15,
        "holy_weapon" | "dance_of_light" | "song_of_invocation" | "resist_poison" | "invigor"
        | "mental_shield" | "resist_fire" | "song_of_flame_guard" | "resist_aqua"
        | "resist_wind" | "dance_of_earth_guard" | "elemental_protection" | "resist_shock" => 92,
        _ => 50,
    }
}

#[inline]
fn included_in_buff_count(e: &EffectSnapshot) -> bool {
    e.effect_type != "debuff"
        && e.effect_type != "item_passive"
        && !e.toggle
        && !matches!(
            e.stack_family.as_deref(),
            Some("hp_recover" | "life_force_orc")
        )
}

pub fn cold_buff_skill_ok(skill: &BuffSkillInput, weapon_mask: u32, self_buffs: bool) -> bool {
    if skill.passive || skill.effect_type != "buff" || skill.is_dance {
        return false;
    }
    let target_ok = matches!(skill.target.as_str(), "friendly" | "ally" | "party")
        || (self_buffs && skill.target == "self" && !skill.has_condition);
    if !target_ok {
        return false;
    }
    if matches!(skill.skill_type.as_str(), "hot" | "healHot" | "manaHot") {
        return false;
    }
    if skill.effect.eq_ignore_ascii_case("kiss_of_eva") {
        return false;
    }
    let dur = js_max(0.0, skill.duration_ms.unwrap_or(skill.buff_time));
    if !(dur >= 60_000.0) {
        return false;
    }
    skill.weapons_allowed == 0 || (skill.weapons_allowed & weapon_mask) != 0
}

fn buff_held(effects: &[EffectSnapshot], skill: &BuffSkillInput, timestamp: f64) -> bool {
    let norm_eff = normalize_buff_key(&skill.effect);
    let fam = buff_family(&norm_eff, skill.stack_family.as_deref());
    let level = pos_or(skill.level, 1.0);
    let order = skill.stack_order.unwrap_or(level);
    let raw_dur = skill.duration_ms.unwrap_or(skill.buff_time);
    let duration_ms = js_max(60_000.0, pos_or(raw_dur, 1_200_000.0));
    let threshold = js_min(BUFF_RECAST_MAX_MS, (duration_ms * BUFF_RECAST_SHARE).floor());

    let long_left = |e: &EffectSnapshot| -> bool {
        match e.expires_at {
            None => true,
            Some(exp) if exp.is_nan() || exp == 0.0 => true,
            Some(exp) => exp - timestamp > threshold,
        }
    };

    effects.iter().any(|e| {
        if let Some(sf) = skill.stack_family.as_deref().filter(|s| !s.is_empty()) {
            if e.stack_family.as_deref() == Some(sf) {
                let eff_order = e.stack_order.unwrap_or(e.level);
                return eff_order > order || (eff_order >= order && long_left(e));
            }
        }
        (e.id == skill.self_id || buff_family(&e.key, e.stack_family.as_deref()) == fam)
            && e.level >= level
            && long_left(e)
    })
}

pub fn party_buff_useful<F>(
    actor: &BuffActorInput,
    raw_effect: &str,
    base_useful: &F,
) -> bool
where
    F: Fn(Option<f64>, &str, Option<&str>, Option<&str>) -> Option<bool>,
{
    let effect = normalize_buff_key(raw_effect);
    let key = buff_family(&effect, None);
    if (key == "advanced_block" || key == "bless_shield") && !actor.has_shield {
        return false;
    }
    if matches!(
        key.as_str(),
        "holy_weapon"
            | "dance_of_light"
            | "song_of_invocation"
            | "resist_poison"
            | "invigor"
            | "mental_shield"
            | "resist_fire"
            | "song_of_flame_guard"
            | "resist_aqua"
            | "resist_wind"
            | "dance_of_earth_guard"
            | "elemental_protection"
            | "resist_shock"
            | "decrease_weight"
            | "kiss_of_eva"
    ) || matches!(effect.as_str(), "dance_of_shadow" | "touch_of_life")
    {
        return false;
    }
    if key == "berserker_spirit" {
        return matches!(
            actor.role.as_str(),
            "dagger" | "archer" | "dps" | "spoiler" | "crafter"
        );
    }
    let caster = actor.is_caster;
    if matches!(
        key.as_str(),
        "might" | "haste" | "focus" | "death_whisper" | "guidance" | "vampiric_rage"
    ) && matches!(actor.role.as_str(), "healer" | "buffer")
        && caster
    {
        return false;
    }
    let cid = if actor.class_id.is_finite() {
        Some(actor.class_id)
    } else {
        None
    };
    let wpn = if actor.weapon_kind.is_empty() {
        None
    } else {
        Some(actor.weapon_kind.as_str())
    };
    if matches!(
        key.as_str(),
        "dance_of_warrior"
            | "dance_of_fire"
            | "dance_of_fury"
            | "dance_of_inspiration"
            | "song_of_hunter"
            | "dance_of_light"
    ) || matches!(effect.as_str(), "prophecy_of_fire" | "prophecy_of_wind")
    {
        return base_useful(cid, &actor.role, Some("might"), wpn) == Some(true) && !caster;
    }
    if effect == "prophecy_of_water" || key == "dance_of_concentration" {
        return caster;
    }
    if key == "dance_of_mystic" || effect == "dance_of_siren" || key == "wild_magic" {
        return actor.role == "mage";
    }
    base_useful(cid, &actor.role, Some(key.as_str()), wpn) != Some(false)
}

pub fn buff_due_any<F>(
    actor: &BuffActorInput,
    skills: &[BuffSkillInput],
    mp: f64,
    timestamp: f64,
    base_useful: F,
) -> bool
where
    F: Fn(Option<f64>, &str, Option<&str>, Option<&str>) -> Option<bool>,
{
    skills.iter().any(|sk| {
        cold_buff_skill_ok(sk, actor.weapon_mask, true)
            && nonneg(sk.mp) <= mp
            && !(sk.cooldown_until > timestamp)
            && !buff_held(&actor.effects, sk, timestamp)
            && party_buff_useful(actor, &sk.effect, &base_useful)
    })
}

fn cmp_group_locale(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ia = a.chars();
    let mut ib = b.chars();
    loop {
        match (ia.next(), ib.next()) {
            (None, None) => break,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(ca), Some(cb)) => {
                let rank = |c: char| -> (u8, char) {
                    if c.is_ascii_alphabetic() {
                        (1, c.to_ascii_lowercase())
                    } else {
                        (0, c)
                    }
                };
                let (ra, la) = rank(ca);
                let (rb, lb) = rank(cb);
                let ord = ra.cmp(&rb).then_with(|| la.cmp(&lb));
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
        }
    }
    // Tie-break lowercase before uppercase (matching ICU en-US default)
    for (ca, cb) in a.chars().zip(b.chars()) {
        if ca != cb {
            let ua = ca.is_ascii_uppercase();
            let ub = cb.is_ascii_uppercase();
            if ua != ub {
                return ua.cmp(&ub);
            }
            return ca.cmp(&cb);
        }
    }
    std::cmp::Ordering::Equal
}

pub fn plan_buffs<F>(
    actors: &[BuffActorInput],
    skills: &[BuffSkillInput],
    timestamp: f64,
    self_buffs: bool,
    base_useful: F,
) -> Vec<PlannedBuffAction>
where
    F: Fn(Option<f64>, &str, Option<&str>, Option<&str>) -> Option<bool>,
{
    let living: Vec<usize> = actors
        .iter()
        .enumerate()
        .filter(|(_, a)| !a.dead)
        .map(|(i, _)| i)
        .collect();
    if living.is_empty() {
        return Vec::new();
    }

    struct SkillWrap<'a> {
        skill: &'a BuffSkillInput,
        aura: Vec<usize>,
        is_aura: bool,
        group: String,
        key: String,
    }

    let mut wrapped: Vec<SkillWrap<'_>> = Vec::new();
    for sk in skills {
        let p_idx = sk.provider_idx as usize;
        if p_idx >= actors.len() || actors[p_idx].dead {
            continue;
        }
        if !cold_buff_skill_ok(sk, actors[p_idx].weapon_mask, self_buffs) {
            continue;
        }
        let target = sk.target.as_str();
        let is_aura = matches!(target, "party" | "ally" | "self");
        let aura = match target {
            "self" => vec![p_idx],
            "party" => living.clone(),
            "ally" => {
                let p_clan = actors[p_idx].clan_id;
                living
                    .iter()
                    .copied()
                    .filter(|&a_idx| {
                        a_idx == p_idx
                            || (p_clan > 0.0 && p_clan == actors[a_idx].clan_id)
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        let key = normalize_buff_key(&sk.effect);
        let group = buff_family(&sk.effect, sk.stack_family.as_deref());
        wrapped.push(SkillWrap {
            skill: sk,
            aura,
            is_aura,
            group,
            key,
        });
    }

    let n = actors.len();
    let mut initialized = vec![false; n];
    let mut used = vec![0i32; n];
    let mut limits = vec![0i32; n];
    let mut selected_families: Vec<HashSet<String>> = vec![HashSet::new(); n];

    let mut init_actor = |a_idx: usize| {
        if initialized[a_idx] {
            return;
        }
        initialized[a_idx] = true;
        let actor_managed: HashSet<&str> = wrapped
            .iter()
            .filter(|w| {
                if w.is_aura {
                    w.aura.contains(&a_idx)
                } else {
                    !actors[a_idx].dead
                }
            })
            .map(|w| w.group.as_str())
            .collect();

        let active_effects: Vec<&EffectSnapshot> = actors[a_idx]
            .effects
            .iter()
            .filter(|e| match e.expires_at {
                None => true,
                Some(exp) if exp.is_nan() || exp == 0.0 => true,
                Some(exp) => exp > timestamp,
            })
            .collect();

        let mut protected_count = 0i32;
        let mut debuff_count = 0i32;
        for e in &active_effects {
            if e.effect_type == "debuff" {
                debuff_count += 1;
            }
            let ef = buff_family(&e.key, e.stack_family.as_deref());
            if included_in_buff_count(e)
                && (!actor_managed.contains(ef.as_str())
                    || !e.dispellable
                    || e.effect_type != "buff")
            {
                protected_count += 1;
                selected_families[a_idx].insert(ef);
            }
        }
        used[a_idx] = protected_count;
        limits[a_idx] = (BUFF_LIMIT - (debuff_count - DEBUFF_RESERVED_SLOTS).max(0)).max(0);
    };

    for &a_idx in &living {
        init_actor(a_idx);
    }

    struct Candidate<'a> {
        w_idx: usize,
        recipients: Vec<usize>,
        beneficiaries: Vec<usize>,
        priority: i32,
        efficiency: f64,
        stack_order: f64,
        level: f64,
        mp: f64,
        provider_id: f64,
        self_id: u32,
        group: &'a str,
    }

    let mut candidates: Vec<Candidate<'_>> = Vec::new();
    for (w_idx, w) in wrapped.iter().enumerate() {
        if w.is_aura && w.aura.is_empty() {
            continue;
        }
        let groups: Vec<Vec<usize>> = if !w.aura.is_empty() {
            vec![w.aura.clone()]
        } else {
            living.iter().map(|&a| vec![a]).collect()
        };
        let p_idx = w.skill.provider_idx as usize;
        for recipients in groups {
            if w.group == "berserker_spirit"
                && w.is_aura
                && recipients.iter().any(|&a_idx| {
                    actors[a_idx].role == "tank"
                        || (a_idx != p_idx && actors[a_idx].is_party_caster_support)
                })
            {
                continue;
            }
            for &r_idx in &recipients {
                init_actor(r_idx);
            }
            let beneficiaries: Vec<usize> = recipients
                .iter()
                .copied()
                .filter(|&a_idx| party_buff_useful(&actors[a_idx], &w.skill.effect, &base_useful))
                .collect();
            if beneficiaries.is_empty() {
                continue;
            }
            let efficiency = beneficiaries.len() as f64 / recipients.len() as f64;
            candidates.push(Candidate {
                w_idx,
                recipients,
                beneficiaries,
                priority: buff_priority(&w.group),
                efficiency,
                stack_order: num_or(w.skill.stack_order.unwrap_or(0.0), 0.0),
                level: pos_or(w.skill.level, 1.0),
                mp: nonneg(w.skill.mp),
                provider_id: actors[p_idx].id,
                self_id: w.skill.self_id,
                group: &w.group,
            });
        }
    }

    candidates.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then_with(|| cmp_group_locale(a.group, b.group))
            .then_with(|| f64_cmp_desc(a.stack_order, b.stack_order))
            .then_with(|| f64_cmp_desc(a.level, b.level))
            .then_with(|| f64_cmp_desc(a.efficiency, b.efficiency))
            .then_with(|| b.beneficiaries.len().cmp(&a.beneficiaries.len()))
            .then_with(|| f64_cmp_asc(a.mp, b.mp))
            .then_with(|| f64_cmp_asc(a.provider_id, b.provider_id))
            .then_with(|| a.self_id.cmp(&b.self_id))
    });

    let mut chosen: Vec<PlannedBuffAction> = Vec::new();
    for c in candidates {
        let w = &wrapped[c.w_idx];
        let _keep_key = &w.key;
        if c.recipients.iter().any(|&a_idx| {
            selected_families[a_idx].contains(&w.group) || used[a_idx] >= limits[a_idx]
        }) {
            continue;
        }
        for &a_idx in &c.recipients {
            used[a_idx] += 1;
            selected_families[a_idx].insert(w.group.clone());
        }
        let needs_cast = c
            .beneficiaries
            .iter()
            .any(|&a_idx| !buff_held(&actors[a_idx].effects, w.skill, timestamp));
        if needs_cast {
            chosen.push(PlannedBuffAction {
                provider_idx: w.skill.provider_idx,
                skill_idx: w.skill.skill_idx,
                recipient_indices: c.recipients.iter().map(|&i| i as u32).collect(),
            });
        }
    }

    chosen
}

fn resolve_stack_order(e: &EffectSnapshot) -> f64 {
    if e.stack_family.as_deref() == Some("HP_REGEN_UP") {
        return num_or(e.reg_hp, 0.0);
    }
    if let Some(explicit) = e.stack_order {
        if explicit.is_finite() {
            return explicit;
        }
    }
    match e.stack_family.as_deref() {
        Some("SpeedUp") => num_or(e.run_spd_add, 0.0),
        Some("pAtk") => num_or(e.p_atk_mul, 0.0),
        Some("pDef") => num_or(e.p_def_mul, 0.0),
        Some("pAtkSpeedUp") => num_or(e.p_atk_spd_mul, 0.0),
        Some("mAtkSpeedUp") => num_or(e.cast_spd_mul, 0.0),
        Some("mAtk") => num_or(e.m_atk_mul, 0.0),
        _ => pos_or(e.level, 1.0),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReplaceBuffOutput {
    pub accepted: bool,
    pub kept_indices: Vec<u32>,
}

pub fn replace_cold_buff(
    effects: &[EffectSnapshot],
    next: &EffectSnapshot,
    at: f64,
) -> ReplaceBuffOutput {
    let active_indices: Vec<usize> = effects
        .iter()
        .enumerate()
        .filter(|(_, e)| match e.expires_at {
            None => true,
            Some(exp) if exp.is_nan() || exp == 0.0 => true,
            Some(exp) => exp > at,
        })
        .map(|(i, _)| i)
        .collect();

    let mut displaced_indices: Vec<usize> = Vec::new();
    if let Some(sf) = next.stack_family.as_deref().filter(|s| !s.is_empty()) {
        let order = resolve_stack_order(next);
        let stacked: Vec<usize> = active_indices
            .iter()
            .copied()
            .filter(|&i| effects[i].stack_family.as_deref() == Some(sf))
            .collect();
        if stacked.iter().any(|&i| resolve_stack_order(&effects[i]) > order) {
            return ReplaceBuffOutput {
                accepted: false,
                kept_indices: Vec::new(),
            };
        }
        if next.effect_type == "debuff"
            && stacked
                .iter()
                .any(|&i| effects[i].effect_type == "debuff" && resolve_stack_order(&effects[i]) == order)
        {
            return ReplaceBuffOutput {
                accepted: false,
                kept_indices: Vec::new(),
            };
        }
        displaced_indices = stacked;
    } else if let Some(existing_idx) = active_indices
        .iter()
        .copied()
        .find(|&i| effects[i].key == next.key)
    {
        let existing_level = num_or(effects[existing_idx].level, 0.0);
        let next_level = if next.level != 0.0 && next.level.is_finite() {
            next.level
        } else {
            1.0
        };
        if next.effect_type == "debuff" && existing_level >= next_level {
            return ReplaceBuffOutput {
                accepted: false,
                kept_indices: Vec::new(),
            };
        }
        if next.effect_type != "debuff" && existing_level > next_level {
            return ReplaceBuffOutput {
                accepted: false,
                kept_indices: Vec::new(),
            };
        }
        displaced_indices.push(existing_idx);
    }

    let kept_indices = effects
        .iter()
        .enumerate()
        .filter(|(i, e)| !displaced_indices.contains(i) && e.key != next.key)
        .map(|(i, _)| i as u32)
        .collect();

    ReplaceBuffOutput {
        accepted: true,
        kept_indices,
    }
}

// ============================================================================
// 7. Music / Dance selection
// ============================================================================

#[derive(Debug, Clone)]
pub struct MusicSkillInput {
    pub self_id: u32,
    pub cost: f64,
    pub duration_ms: f64,
    pub radius: f64,
    pub effect: String,
    pub p_atk_mul: f64,
    pub p_atk_spd_mul: f64,
    pub p_crit_rate_mul: f64,
    pub p_crit_damage_mul: f64,
}

#[derive(Debug, Clone)]
pub struct MusicTargetInput {
    pub hp: f64,
    pub loc_x: Option<f64>,
    pub loc_y: Option<f64>,
    pub is_caster: bool,
    pub is_mage: bool,
    pub effects: Vec<EffectSnapshot>,
}

#[derive(Debug, Clone)]
pub struct ChooseMusicInput {
    pub provider_mp: f64,
    pub provider_loc_x: Option<f64>,
    pub provider_loc_y: Option<f64>,
    pub provider_critical: f64,
    pub provider_rest_ms_per_mp: f64,
    pub skills: Vec<MusicSkillInput>,
    pub targets: Vec<MusicTargetInput>,
    pub timestamp: f64,
    pub solo: bool,
    pub hunt: bool,
    pub mob_undead: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChooseMusicOutput {
    pub skill_idx: u32,
    pub cost: f64,
    pub affected_indices: Vec<u32>,
}

fn within_skill_radius(
    sx: Option<f64>,
    sy: Option<f64>,
    tx: Option<f64>,
    ty: Option<f64>,
    radius: f64,
) -> bool {
    let r = nonneg(radius);
    if r == 0.0 {
        return true;
    }
    match (sx, sy, tx, ty) {
        (Some(x1), Some(y1), Some(x2), Some(y2))
            if x1.is_finite() && y1.is_finite() && x2.is_finite() && y2.is_finite() =>
        {
            let dx = x1 - x2;
            let dy = y1 - y2;
            dx * dx + dy * dy <= r * r
        }
        _ => true,
    }
}

fn active_music_effect_for_skill(
    effects: &[EffectSnapshot],
    skill_id: u32,
    effect_name: &str,
    timestamp: f64,
) -> bool {
    effects.iter().any(|e| {
        e.effect_type != "debuff"
            && !e.toggle
            && match e.expires_at {
                None => true,
                Some(exp) if exp.is_nan() || exp == 0.0 => true,
                Some(exp) => exp > timestamp,
            }
            && (e.id == skill_id || (!effect_name.is_empty() && e.key == effect_name))
    })
}

pub fn solo_music_gain(skill: &MusicSkillInput, critical: f64) -> f64 {
    let rate = js_min(1.0, js_max(0.0, num_or(critical, 0.0)) / 1000.0);
    let hit = |c: f64, d: f64| 1.0 + c * (2.0 * d - 1.0);
    let gain = nonneg(skill.p_atk_mul)
        * nonneg(skill.p_atk_spd_mul)
        * hit(js_min(1.0, rate * nonneg(skill.p_crit_rate_mul)), nonneg(skill.p_crit_damage_mul))
        / hit(rate, 1.0)
        - 1.0;
    js_max(0.0, gain)
}

pub fn choose_music(input: &ChooseMusicInput) -> Option<ChooseMusicOutput> {
    if input.skills.is_empty() {
        return None;
    }

    let order: Vec<usize> = if input.hunt {
        let mut physical = 0.0;
        let mut casters = 0.0;
        let mut mages = 0.0;
        for t in &input.targets {
            if !(t.hp > 0.0) {
                continue;
            }
            if t.is_caster {
                casters += 1.0;
            } else {
                physical += 1.0;
            }
            if t.is_mage {
                mages += 1.0;
            }
        }
        let size = physical + casters;
        let mut scored: Vec<(usize, f64, u32)> = input
            .skills
            .iter()
            .enumerate()
            .filter_map(|(idx, s)| {
                let val = match s.effect.as_str() {
                    "dance_of_concentration" => 3.0 * casters,
                    "dance_of_mystic" => 3.0 * mages,
                    "dance_of_siren" => 2.0 * mages,
                    "dance_of_light" => {
                        if input.mob_undead {
                            4.0 * physical
                        } else {
                            0.0
                        }
                    }
                    "dance_of_fury" => 3.0 * physical,
                    "dance_of_warrior" => 2.0 * physical,
                    "dance_of_fire" => 1.5 * physical,
                    "dance_of_vampire" => physical,
                    "song_of_meditation" => 3.0 * casters,
                    "song_of_renewal" => 2.0 * casters,
                    "song_of_champion" => 2.0 * physical,
                    "song_of_hunter" => 3.0 * physical,
                    "song_of_earth" => size,
                    "song_of_vitality" => 0.9 * size,
                    "song_of_life" => 0.5 * size,
                    _ => 0.0,
                };
                if val > 0.0 {
                    Some((idx, val, s.self_id))
                } else {
                    None
                }
            })
            .collect();
        scored.sort_by(|a, b| f64_cmp_desc(a.1, b.1).then_with(|| a.2.cmp(&b.2)));
        scored.into_iter().take(2).map(|(i, _, _)| i).collect()
    } else {
        let mut indices: Vec<usize> = (0..input.skills.len()).collect();
        indices.sort_by_key(|&i| input.skills[i].self_id);
        indices
    };

    for idx in order {
        let sk = &input.skills[idx];
        if !(sk.cost <= input.provider_mp) {
            continue;
        }
        if input.solo {
            let gain = solo_music_gain(sk, input.provider_critical);
            if !(gain > 0.0) {
                continue;
            }
            let rest_ms = input.provider_rest_ms_per_mp * sk.cost;
            if !(gain * sk.duration_ms >= rest_ms) {
                continue;
            }
        }
        let affected: Vec<u32> = input
            .targets
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t.hp > 0.0
                    && within_skill_radius(
                        input.provider_loc_x,
                        input.provider_loc_y,
                        t.loc_x,
                        t.loc_y,
                        sk.radius,
                    )
                    && !active_music_effect_for_skill(&t.effects, sk.self_id, &sk.effect, input.timestamp)
            })
            .map(|(i, _)| i as u32)
            .collect();
        if !affected.is_empty() {
            return Some(ChooseMusicOutput {
                skill_idx: idx as u32,
                cost: sk.cost,
                affected_indices: affected,
            });
        }
    }

    None
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn eff(id: u32, key: &str, level: f64) -> EffectSnapshot {
        EffectSnapshot {
            key: key.to_string(),
            id,
            level,
            effect_type: "buff".to_string(),
            toggle: false,
            dispellable: true,
            expires_at: None,
            stack_family: None,
            stack_order: None,
            reg_hp: 0.0,
            run_spd_add: 0.0,
            p_atk_mul: 0.0,
            p_def_mul: 0.0,
            p_atk_spd_mul: 0.0,
            cast_spd_mul: 0.0,
            m_atk_mul: 0.0,
        }
    }

    #[test]
    fn test_resolve_travel_native_and_walk() {
        let walk = resolve_travel(&TravelInput {
            bot_name: "TestBot".to_string(),
            from_x: 0.0,
            from_y: 0.0,
            from_z: 0.0,
            to_x: 100.0,
            to_y: 200.0,
            to_z: -50.0,
            started_at: 1000.0,
            arrival_at: 2000.0,
            timestamp: 1500.0,
            town_name: None,
            region_name: Some("Dion".to_string()),
            current_region: Some("Gludio".to_string()),
            via_town: None,
            station_id: None,
            reason: None,
            method: Some("walk".to_string()),
            arrival_activity: Some("hunting".to_string()),
            arrival_event: None,
            has_travel_spot_id: true,
            clear_market_return: false,
        });
        assert!(!walk.arrived);
        assert_eq!(walk.loc_x, 50.0);
        assert_eq!(walk.loc_y, 100.0);
        assert_eq!(walk.loc_z, -25.0);
        assert_eq!(walk.activity, "traveling");
        assert_eq!(walk.next_resolve_at, 2000.0);

        let soe = resolve_travel(&TravelInput {
            bot_name: "Archer".to_string(),
            from_x: 0.0,
            from_y: 0.0,
            from_z: 0.0,
            to_x: 500.0,
            to_y: 600.0,
            to_z: 0.0,
            started_at: 1000.0,
            arrival_at: 2000.0,
            timestamp: 2000.0,
            town_name: Some("Giran".to_string()),
            region_name: None,
            current_region: Some("Oren".to_string()),
            via_town: Some("Oren".to_string()),
            station_id: None,
            reason: Some("market_sale_inventory".to_string()),
            method: Some("soe_gatekeeper".to_string()),
            arrival_activity: None,
            arrival_event: None,
            has_travel_spot_id: false,
            clear_market_return: true,
        });
        assert!(soe.arrived);
        assert_eq!(soe.activity, "shopping");
        assert!(soe.clear_market_return);
        assert_eq!(soe.next_resolve_at, 2000.0);
        assert_eq!(
            soe.event_summary.as_deref(),
            Some("Archer used SoE via Oren and reached Giran to shop")
        );
    }

    #[test]
    fn test_resolve_death_recovery_pvp_and_pve() {
        let pending = resolve_death_recovery(&DeathRecoveryInput {
            bot_name: "A".to_string(),
            current_region: None,
            pvp_recover_until: 5000.0,
            timestamp: 4000.0,
            died_at: 3000.0,
            max_hp: 1000.0,
            max_mp: 500.0,
            mp: 100.0,
        });
        assert!(pending.pvp_pending);
        assert_eq!(pending.next_resolve_at, 5000.0);

        let pve = resolve_death_recovery(&DeathRecoveryInput {
            bot_name: "A".to_string(),
            current_region: Some("Cruma".to_string()),
            pvp_recover_until: 0.0,
            timestamp: 100_000.0,
            died_at: 95_000.0,
            max_hp: 1001.0,
            max_mp: 500.0,
            mp: 800.0,
        });
        assert!(!pve.pvp_pending);
        assert_eq!(pve.hp, 701.0); // Math.round(1001 * 0.7) = 701
        assert_eq!(pve.mp, 500.0);
        assert_eq!(pve.done_at, 95_000.0);
        assert_eq!(pve.next_resolve_at, 185_000.0);
    }

    #[test]
    fn test_solo_pre_gate_branches() {
        let base = SoloPreGateInput {
            bot_name: "Alice".to_string(),
            activity: "hunting".to_string(),
            hp: 500.0,
            karma_blocks_town: false,
            raid_supply_expires_at: None,
            has_supply_errand: false,
            supply_errand_expires_at: 0.0,
            supply_errand_native_meeting: false,
            has_market_return: false,
            current_region: Some("Giran".to_string()),
            home_region: Some("Dion".to_string()),
            has_spot: true,
            timestamp: 50_000.0,
        };
        assert!(solo_pre_gate(&base).is_none());

        let karma = solo_pre_gate(&SoloPreGateInput {
            activity: "traveling".to_string(),
            karma_blocks_town: true,
            ..base.clone()
        })
        .expect("karma block");
        assert_eq!(karma.action, "karma_blocks_town");
        assert!(karma.clear_travel);
        assert_eq!(karma.next_resolve_at, 51_000.0);

        let expired_errand = solo_pre_gate(&SoloPreGateInput {
            has_supply_errand: true,
            supply_errand_expires_at: 40_000.0,
            ..base.clone()
        })
        .expect("expired supply errand");
        assert_eq!(expired_errand.action, "supply_errand_expired");
        assert!(expired_errand.clear_supply_errand);
        assert_eq!(expired_errand.event_weight, Some(2.0));

        let stale = solo_pre_gate(&SoloPreGateInput {
            activity: "shopping".to_string(),
            current_region: Some("Oren".to_string()),
            ..base.clone()
        })
        .expect("stale shopping");
        assert_eq!(stale.action, "shopping_recovered");
        assert!(stale.use_spot_on_recovery);
        assert_eq!(stale.region_out.as_deref(), Some("Dion"));

        let hold = solo_pre_gate(&SoloPreGateInput {
            raid_supply_expires_at: Some(90_000.0),
            ..base
        })
        .expect("raid supply hold");
        assert_eq!(hold.patch_activity.as_deref(), Some("party_wait"));
        assert_eq!(hold.next_resolve_at, 90_000.0);
        assert!(hold.include_fights_wins);
    }

    #[test]
    fn test_solo_round_plan_and_finalize() {
        let plan = solo_round_plan(&SoloRoundPlanInput {
            spot_density: 10.0,
            spawn_area: Some(1_000_000.0),
            raid_boss: false,
            entries: vec![
                SpotEntryShareInput {
                    count: 2.0,
                    production: Some(60.0),
                    share: Some(1.0),
                },
                SpotEntryShareInput {
                    count: 2.0,
                    production: Some(60.0),
                    share: Some(0.0),
                },
            ],
            has_shares: true,
            run_spd: 120.0,
            attack_reach: 40.0,
            elapsed_ms: 60_000.0,
            spot_hunters: 2.0,
            has_share_spot_match: true,
            prev_carry: 0.25,
            timestamp: 100_000.0,
        });
        assert_eq!(plan.density, 5.0);
        assert!(plan.walk_ms > 0.0);
        // admitted_prod = 60, * (60_000 / 3_600_000) / 2 = 0.5
        assert!((plan.share.unwrap() - 0.5).abs() < 1e-12);
        assert!((plan.share_mobs - 0.75).abs() < 1e-12);

        let fin = solo_round_finalize(&SoloRoundFinalizeInput {
            bot_name: "Bot1".to_string(),
            spot_name: "Cruma".to_string(),
            no_prey: false,
            unhuntable: false,
            share: Some(0.5),
            share_mobs: 2.3456,
            mobs_killed: 1.0,
            wins: 3.0,
            died: false,
            done_at: 200_000.0,
            rest_until: None,
            rng_roll: 0.5,
        });
        assert_eq!(fin.carry_out, Some(0.346));
        assert_eq!(fin.empty_ground_action, 2);
        assert_eq!(fin.next_resolve_at, 200_000.0 + 30_000.0 + 45_000.0);
        assert_eq!(fin.hunt_event_weight, Some(2.0));

        let dead_fin = solo_round_finalize(&SoloRoundFinalizeInput {
            bot_name: String::new(),
            spot_name: "Cruma".to_string(),
            no_prey: true,
            unhuntable: true,
            share: Some(0.5),
            share_mobs: 0.25,
            mobs_killed: 1.0,
            wins: 1.0,
            died: true,
            done_at: 250_000.0,
            rest_until: None,
            rng_roll: 0.9,
        });
        assert_eq!(dead_fin.carry_out, Some(-0.75));
        assert_eq!(dead_fin.empty_ground_action, 1);
        assert_eq!(dead_fin.next_resolve_at, 250_000.0);
        assert!(dead_fin.hunt_event_summary.is_none());
    }

    #[test]
    fn test_replace_cold_buff_and_plan_buffs() {
        let e1 = EffectSnapshot {
            stack_family: Some("pAtk".to_string()),
            stack_order: Some(1.0),
            ..eff(1068, "might", 1.0)
        };
        let next_stronger = EffectSnapshot {
            stack_family: Some("pAtk".to_string()),
            stack_order: Some(3.0),
            ..eff(1068, "might", 3.0)
        };
        let r = replace_cold_buff(&[e1.clone()], &next_stronger, 1000.0);
        assert!(r.accepted);
        assert!(r.kept_indices.is_empty());

        let next_weaker = EffectSnapshot {
            stack_family: Some("pAtk".to_string()),
            stack_order: Some(1.0),
            ..eff(1068, "might", 1.0)
        };
        let r2 = replace_cold_buff(&[next_stronger], &next_weaker, 1000.0);
        assert!(!r2.accepted);

        let actors = vec![BuffActorInput {
            id: 1.0,
            dead: false,
            clan_id: 0.0,
            weapon_mask: 0,
            class_id: 1.0,
            role: "dps".to_string(),
            is_party_caster_support: false,
            is_caster: false,
            has_shield: false,
            weapon_kind: String::new(),
            effects: vec![],
        }];
        let skills = vec![BuffSkillInput {
            provider_idx: 0,
            skill_idx: 0,
            self_id: 1068,
            level: 3.0,
            mp: 10.0,
            buff_time: 1_200_000.0,
            duration_ms: Some(1_200_000.0),
            effect: "might".to_string(),
            stack_family: Some("pAtk".to_string()),
            stack_order: Some(3.0),
            target: "party".to_string(),
            is_dance: false,
            skill_type: "buff".to_string(),
            has_condition: false,
            weapons_allowed: 0,
            passive: false,
            effect_type: "buff".to_string(),
            cooldown_until: 0.0,
        }];
        let planned = plan_buffs(&actors, &skills, 1000.0, false, |_, _, _, _| Some(true));
        assert_eq!(planned.len(), 1);
        assert_eq!(planned[0].recipient_indices, vec![0]);

        let healer = BuffActorInput {
            role: "healer".to_string(),
            is_caster: true,
            ..actors[0].clone()
        };
        assert!(!party_buff_useful(&healer, "might", &|_, _, _, _| Some(true)));
        assert!(party_buff_useful(&healer, "acumen", &|_, _, _, _| Some(true)));
    }

    #[test]
    fn test_choose_music_solo_and_hunt() {
        let res = choose_music(&ChooseMusicInput {
            provider_mp: 200.0,
            provider_loc_x: Some(0.0),
            provider_loc_y: Some(0.0),
            provider_critical: 100.0,
            provider_rest_ms_per_mp: 10.0,
            skills: vec![
                MusicSkillInput {
                    self_id: 271,
                    cost: 60.0,
                    duration_ms: 120_000.0,
                    radius: 1000.0,
                    effect: "dance_of_warrior".to_string(),
                    p_atk_mul: 1.12,
                    p_atk_spd_mul: 1.0,
                    p_crit_rate_mul: 1.0,
                    p_crit_damage_mul: 1.0,
                },
                MusicSkillInput {
                    self_id: 267,
                    cost: 60.0,
                    duration_ms: 120_000.0,
                    radius: 1000.0,
                    effect: "song_of_warding".to_string(),
                    p_atk_mul: 1.0,
                    p_atk_spd_mul: 1.0,
                    p_crit_rate_mul: 1.0,
                    p_crit_damage_mul: 1.0,
                },
            ],
            targets: vec![MusicTargetInput {
                hp: 500.0,
                loc_x: Some(100.0),
                loc_y: Some(100.0),
                is_caster: false,
                is_mage: false,
                effects: vec![],
            }],
            timestamp: 1000.0,
            solo: true,
            hunt: false,
            mob_undead: false,
        });
        let picked = res.expect("should pick dance_of_warrior");
        assert_eq!(picked.skill_idx, 0);

        let music_skill = MusicSkillInput {
            self_id: 271,
            cost: 60.0,
            duration_ms: 120_000.0,
            radius: 1000.0,
            effect: "dance_of_warrior".to_string(),
            p_atk_mul: 1.12,
            p_atk_spd_mul: 1.0,
            p_crit_rate_mul: 1.0,
            p_crit_damage_mul: 1.0,
        };
        let music_target = MusicTargetInput {
            hp: 500.0,
            loc_x: Some(100.0),
            loc_y: Some(100.0),
            is_caster: false,
            is_mage: false,
            effects: vec![],
        };
        let ok_music = choose_music(&ChooseMusicInput {
            provider_mp: 200.0,
            provider_loc_x: None,
            provider_loc_y: None,
            provider_critical: 100.0,
            provider_rest_ms_per_mp: 10.0,
            skills: vec![music_skill.clone()],
            targets: vec![music_target.clone()],
            timestamp: 1000.0,
            solo: false,
            hunt: true,
            mob_undead: false,
        });
        assert!(ok_music.is_some());

        let none_on_nan_mp = choose_music(&ChooseMusicInput {
            provider_mp: f64::NAN,
            provider_loc_x: None,
            provider_loc_y: None,
            provider_critical: 100.0,
            provider_rest_ms_per_mp: 10.0,
            skills: vec![music_skill.clone()],
            targets: vec![music_target.clone()],
            timestamp: 1000.0,
            solo: false,
            hunt: true,
            mob_undead: false,
        });
        assert!(none_on_nan_mp.is_none());

        let none_on_nan_cost = choose_music(&ChooseMusicInput {
            provider_mp: 200.0,
            provider_loc_x: None,
            provider_loc_y: None,
            provider_critical: 100.0,
            provider_rest_ms_per_mp: 10.0,
            skills: vec![MusicSkillInput {
                cost: f64::NAN,
                ..music_skill
            }],
            targets: vec![music_target],
            timestamp: 1000.0,
            solo: false,
            hunt: true,
            mob_undead: false,
        });
        assert!(none_on_nan_cost.is_none());
    }

    #[test]
    fn test_solo_walk_ms_default_cell_size_and_finalize_rest_until() {
        // Default spawn_area: None uses SPOT_CELL_SIZE = 6000 (36_000_000 sq), not 3000.
        assert_eq!(solo_walk_ms(1.0, 100.0, None, 0.0), 30_000.0);
        assert_eq!(solo_walk_ms(4.0, 100.0, None, 100.0), 14_000.0);

        let base_fin = SoloRoundFinalizeInput {
            bot_name: "Bot1".to_string(),
            spot_name: "Cruma".to_string(),
            no_prey: false,
            unhuntable: false,
            share: None,
            share_mobs: f64::INFINITY,
            mobs_killed: 1.0,
            wins: 1.0,
            died: false,
            done_at: 200_000.0,
            rest_until: Some(0.0),
            rng_roll: 0.5,
        };
        let zero_ru = solo_round_finalize(&base_fin);
        assert_eq!(zero_ru.next_resolve_at, 200_000.0 + 30_000.0 + 45_000.0);
        let nan_ru = solo_round_finalize(&SoloRoundFinalizeInput {
            rest_until: Some(f64::NAN),
            ..base_fin.clone()
        });
        assert_eq!(nan_ru.next_resolve_at, 200_000.0 + 30_000.0 + 45_000.0);
        let pos_ru = solo_round_finalize(&SoloRoundFinalizeInput {
            rest_until: Some(500_000.0),
            ..base_fin
        });
        assert_eq!(pos_ru.next_resolve_at, 500_000.0);
    }

    #[test]
    fn test_buff_held_none_stack_order_and_neg_inf_expiry() {
        let sk = BuffSkillInput {
            provider_idx: 0,
            skill_idx: 0,
            self_id: 1040,
            level: 3.0,
            mp: 10.0,
            buff_time: 1_200_000.0,
            duration_ms: Some(1_200_000.0),
            effect: "shield".to_string(),
            stack_family: Some("pDef".to_string()),
            stack_order: None,
            target: "party".to_string(),
            is_dance: false,
            skill_type: "buff".to_string(),
            has_condition: false,
            weapons_allowed: 0,
            passive: false,
            effect_type: "buff".to_string(),
            cooldown_until: 0.0,
        };
        let held_effect = EffectSnapshot {
            stack_family: Some("pDef".to_string()),
            stack_order: None,
            expires_at: Some(1_000_000.0),
            ..eff(1040, "shield", 3.0)
        };
        assert!(buff_held(&[held_effect.clone()], &sk, 10_000.0));

        let weaker_effect = EffectSnapshot {
            level: 2.0,
            ..held_effect.clone()
        };
        assert!(!buff_held(&[weaker_effect], &sk, 10_000.0));

        let neg_inf_effect = EffectSnapshot {
            expires_at: Some(f64::NEG_INFINITY),
            ..held_effect
        };
        assert!(!buff_held(&[neg_inf_effect.clone()], &sk, 10_000.0));

        let actor = BuffActorInput {
            id: 1.0,
            dead: false,
            clan_id: 0.0,
            weapon_mask: 0,
            class_id: 1.0,
            role: "dps".to_string(),
            is_party_caster_support: false,
            is_caster: false,
            has_shield: false,
            weapon_kind: String::new(),
            effects: vec![neg_inf_effect.clone()],
        };
        assert!(buff_due_any(&actor, &[sk.clone()], 50.0, 10_000.0, |_, _, _, _| Some(true)));
        let planned = plan_buffs(&[actor], &[sk], 10_000.0, true, |_, _, _, _| Some(true));
        assert_eq!(planned.len(), 1);

        let next_weak = EffectSnapshot {
            stack_family: Some("pDef".to_string()),
            stack_order: Some(1.0),
            ..eff(1040, "shield", 1.0)
        };
        let rep = replace_cold_buff(&[neg_inf_effect], &next_weak, 10_000.0);
        assert!(rep.accepted);

        let music_sk = MusicSkillInput {
            self_id: 271,
            cost: 60.0,
            duration_ms: 120_000.0,
            radius: 1000.0,
            effect: "dance_of_warrior".to_string(),
            p_atk_mul: 1.12,
            p_atk_spd_mul: 1.0,
            p_crit_rate_mul: 1.0,
            p_crit_damage_mul: 1.0,
        };
        let expired_music = EffectSnapshot {
            expires_at: Some(f64::NEG_INFINITY),
            ..eff(271, "dance_of_warrior", 1.0)
        };
        let chosen = choose_music(&ChooseMusicInput {
            provider_mp: 200.0,
            provider_loc_x: None,
            provider_loc_y: None,
            provider_critical: 100.0,
            provider_rest_ms_per_mp: 10.0,
            skills: vec![music_sk],
            targets: vec![MusicTargetInput {
                hp: 500.0,
                loc_x: None,
                loc_y: None,
                is_caster: false,
                is_mage: false,
                effects: vec![expired_music],
            }],
            timestamp: 10_000.0,
            solo: false,
            hunt: false,
            mob_undead: false,
        });
        assert!(chosen.is_some());
    }

    #[test]
    fn test_buff_due_any_and_nan_safety() {
        let actor = BuffActorInput {
            id: 1.0,
            dead: false,
            clan_id: 0.0,
            weapon_mask: 0,
            class_id: 1.0,
            role: "dps".to_string(),
            is_party_caster_support: false,
            is_caster: false,
            has_shield: false,
            weapon_kind: String::new(),
            effects: vec![],
        };
        let sk = BuffSkillInput {
            provider_idx: 0,
            skill_idx: 0,
            self_id: 1068,
            level: 1.0,
            mp: 10.0,
            buff_time: 1_200_000.0,
            duration_ms: None,
            effect: "might".to_string(),
            stack_family: Some("pAtk".to_string()),
            stack_order: Some(f64::NAN),
            target: "self".to_string(),
            is_dance: false,
            skill_type: "buff".to_string(),
            has_condition: false,
            weapons_allowed: 0,
            passive: false,
            effect_type: "buff".to_string(),
            cooldown_until: 5000.0,
        };
        assert!(!buff_due_any(&actor, &[sk.clone()], 50.0, 4000.0, |_, _, _, _| Some(true)));
        assert!(buff_due_any(&actor, &[sk.clone()], 50.0, 5000.0, |_, _, _, _| Some(true)));
        assert!(!buff_due_any(&actor, &[sk.clone()], f64::NAN, 5000.0, |_, _, _, _| Some(true)));
        let planned = plan_buffs(&[actor], &[sk], 5000.0, true, |_, _, _, _| Some(true));
        assert_eq!(planned.len(), 1);
    }
}
