//! Pure-safe Rust domain kernels and static tables for extended clan rules:
//! - Clan crafting resource catalog & material requirements tree (`ClanCraftingPolicy`)
//! - Clan warehouse deposit candidate filtering (`ClanWarehousePolicy`)
//! - Clan warehouse equipment signature, inventory matching & exchange conflict rules (`ClanWarehouseEquipmentPolicy`)
//! - Clan ambition quest (Q503) tables & talk/requirement checks (`ClanAmbitionRules`)
//! - Clan raid supply reservation & advance decisions (`ClanRaidSupply`)
//! - Clan stage diagnostic metrics & percentile/stats aggregation (`ClanStageMetrics`)
//! - Clan war relation, refusal, declaration & wage eligibility rules (`ClanWarRules`)
//! - Clan alliance quest (Q501) tables, chest & ritual helpers (`ClanAllianceRules`)

use std::collections::{HashMap, HashSet};

use crate::{f64_cmp_asc, f64_key, finite_or, is_safe_integer, js_max, js_min};

// ===========================================================================
// Shared float & formatting helpers
// ===========================================================================

#[inline]
fn or_zero(v: f64) -> f64 {
    if v.is_nan() || v == 0.0 {
        0.0
    } else {
        v
    }
}

/// Exact JS `Math.round(x)` semantics (including `-0.0`, `0.49999999999999994`, and negative halves).
#[inline]
pub fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    if x < 0.0 && x >= -0.5 {
        return -0.0;
    }
    let t = x.trunc();
    let f = x - t;
    if x > 0.0 {
        if f >= 0.5 {
            t + 1.0
        } else {
            t
        }
    } else if f < -0.5 {
        t - 1.0
    } else {
        t
    }
}

/// Formats a float identically to JS `String(Number(v))` for integer/finite/non-finite values.
#[inline]
fn fmt_js_num(v: f64) -> String {
    if v.is_nan() {
        "NaN".to_string()
    } else if v.is_infinite() {
        if v.is_sign_positive() {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        }
    } else if v == 0.0 {
        "0".to_string()
    } else if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{v:.0}")
    } else {
        v.to_string()
    }
}

// ===========================================================================
// 1. ClanAllianceRules (C4 Quest 501)
// ===========================================================================

pub const ALLIANCE_CHEST_HP: u32 = 1;
pub const ALLIANCE_DROP_CHANCE: f64 = 0.35;
pub const ALLIANCE_BOT_LEVEL: u32 = 60;
pub const ALLIANCE_BOT_GAME_MINUTES: u32 = 30;
pub const ALLIANCE_INTERACTION_RADIUS: u32 = 250;
/// Rounding policy for clan quest SP rewards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpRounding {
    Floor,
    Round,
}

impl SpRounding {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Floor => "floor",
            Self::Round => "round",
        }
    }

    /// Applies the rounding mode using ECMA-262 `Math.round` semantics for `Round`,
    /// returning `None` for non-finite values or results outside `i64`.
    pub fn apply(self, raw: f64) -> Option<i64> {
        if !raw.is_finite() {
            return None;
        }
        let rounded = match self {
            Self::Floor => raw.floor(),
            Self::Round => {
                let f = raw.floor();
                if raw - f >= 0.5 {
                    f + 1.0
                } else {
                    f
                }
            }
        };
        if !rounded.is_finite() || rounded < (i64::MIN as f64) || rounded >= 9_223_372_036_854_775_808.0
        {
            return None;
        }
        let out = rounded as i64;
        Some(if out == 0 { 0 } else { out })
    }
}

pub const ALLIANCE_SP_REWARD: u32 = 120_000;
pub const ALLIANCE_SP_ROUNDING: SpRounding = SpRounding::Floor;
pub const CLAN_QUEST_EXP_REWARD: i64 = 0;

/// Result of evaluating a C4 clan quest (Q501 / Q503) SP reward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClanSpRewardOutcome {
    pub reward: i64,
    pub sp_after: i64,
    pub exp_granted: i64,
    pub exp_mul_applied: bool,
}

/// Evaluates the scaled SP reward for Q501 (Proof of Clan Alliance) or Q503
/// (Pursuit of Clan Ambition). Clan quests grant zero EXP and never apply `expMul`.
pub fn evaluate_clan_sp_reward(
    quest_id: i64,
    quest_sp_rate: f64,
    sp_before: i64,
) -> Option<ClanSpRewardOutcome> {
    let (base, rounding) = match quest_id {
        501 => (ALLIANCE_SP_REWARD as f64, ALLIANCE_SP_ROUNDING),
        503 => (AMBITION_SP_REWARD as f64, AMBITION_SP_ROUNDING),
        _ => return None,
    };
    let reward = rounding.apply(base * quest_sp_rate)?;
    let sp_after = sp_before.checked_add(reward)?;
    Some(ClanSpRewardOutcome {
        reward,
        sp_after,
        exp_granted: CLAN_QUEST_EXP_REWARD,
        exp_mul_applied: false,
    })
}

pub struct AllianceHerbDef {
    pub npc_id: u32,
    pub item_id: u32,
    pub name: &'static str,
    pub area: &'static str,
}

pub const ALLIANCE_NPC_RODEMAI: u32 = 7756;
pub const ALLIANCE_NPC_ALTAR: u32 = 7757;
pub const ALLIANCE_NPC_ATHREA: u32 = 7758;
pub const ALLIANCE_NPC_KALIS: u32 = 7759;

pub const ALLIANCE_HERBS: [AllianceHerbDef; 3] = [
    AllianceHerbDef {
        npc_id: 685,
        item_id: 3833,
        name: "Herb of Vanor",
        area: "Plains of Glory",
    },
    AllianceHerbDef {
        npc_id: 644,
        item_id: 3832,
        name: "Herb of Harit",
        area: "Forest of Mirrors",
    },
    AllianceHerbDef {
        npc_id: 576,
        item_id: 3834,
        name: "Herb of Oel Mahum",
        area: "Outlaw Forest",
    },
];

pub const Q501_KILL_NPCS: [u32; 8] = [
    ALLIANCE_HERBS[0].npc_id,
    ALLIANCE_HERBS[1].npc_id,
    ALLIANCE_HERBS[2].npc_id,
    5173,
    5174,
    5175,
    5176,
    5177,
];
pub const Q501_REWARD_ITEMS: [u32; 2] = [3874, 3889];

pub const ALLIANCE_ITEMS: [(u32, &str); 9] = [
    (3832, "Herb of Harit"),
    (3833, "Herb of Vanor"),
    (3834, "Herb of Oel Mahum"),
    (3835, "Blood of Eva"),
    (3837, "Symbol of Loyalty"),
    (3872, "Antidote Recipe"),
    (3873, "Voucher of Faith"),
    (3874, "Proof of Alliance"),
    (3889, "Potion of Recovery"),
];

pub const ALLIANCE_POISON_SKILL_ID: u32 = 4082;
pub const ALLIANCE_POISON_DURATION_MS: u32 = 3_600_000;
pub const ALLIANCE_POISON_DAMAGE: u32 = 50;
pub const ALLIANCE_POISON_INTERVAL_MS: u32 = 1000;

pub const ALLIANCE_CHEST_LOCS: [[i32; 3]; 16] = [
    [102273, 103433, -3512],
    [102190, 103379, -3524],
    [102107, 103325, -3533],
    [102024, 103271, -3500],
    [102327, 103350, -3511],
    [102244, 103296, -3518],
    [102161, 103242, -3529],
    [102078, 103188, -3500],
    [102381, 103267, -3538],
    [102298, 103213, -3532],
    [102215, 103159, -3520],
    [102132, 103105, -3513],
    [102435, 103184, -3515],
    [102352, 103130, -3522],
    [102269, 103076, -3533],
    [102186, 103022, -3541],
];

#[inline]
pub fn alliance_is_chest(self_id: f64) -> bool {
    (5173.0..=5177.0).contains(&self_id)
}

#[inline]
pub fn alliance_ritual_complete(pledged: &[bool]) -> bool {
    pledged.len() == 3 && pledged.iter().all(|&p| p)
}

pub fn alliance_chest_winning_types(rolls: &[f64]) -> Vec<u32> {
    let mut flags: [Option<bool>; 6] = [
        Some(true),
        Some(false),
        Some(false),
        Some(true),
        Some(true),
        Some(false),
    ];
    for (idx, i) in (1..=5).rev().enumerate() {
        let r = rolls.get(idx).copied().unwrap_or(0.0);
        let j_f = (r * 5.0).floor();
        if j_f.is_finite() && (0.0..6.0).contains(&j_f) {
            let j = j_f as usize;
            flags.swap(i, j);
        } else {
            flags[i] = None;
        }
    }
    (0..5)
        .filter_map(|i| {
            if flags[i] == Some(true) {
                Some(5173 + i as u32)
            } else {
                None
            }
        })
        .collect()
}

// ===========================================================================
// 2. ClanWarRules
// ===========================================================================

pub const WAR_MIN_LEVEL: u32 = 3;
pub const WAR_MIN_MEMBERS: u32 = 15;
pub const WAR_MAX_DECLARATIONS: u32 = 30;
pub const WAR_CLAN_WAR_PRIVILEGE: u32 = 1024;
pub const C4_WAR_TIMEOUT_SEC: u64 = 86_400;
pub const C4_WAR_TIMEOUT_MS: u64 = C4_WAR_TIMEOUT_SEC * 1_000;
pub const C4_WAR_SERVER_REDECLARE_COOLDOWN_CHECK: bool = false;
pub const C4_WAR_PUBLIC_INTENDED_REDECLARE_DAYS: u32 = 5;
pub const C4_WAR_PUBLIC_INTENDED_REDECLARE_COOLDOWN_SEC: u64 =
    C4_WAR_PUBLIC_INTENDED_REDECLARE_DAYS as u64 * 86_400;
pub const C4_WAR_PRE_CUTOVER_JS_AUTO_EXPIRY: bool = false;

/// Returns whether an active clan war started at `started_at_ms` has expired at
/// `now_ms` under `timeout_ms` when automatic expiry is enabled (`C4Spec.Clan.warExpired`).
#[inline]
pub const fn clan_war_expired(
    auto_expiry: bool,
    started_at_ms: i64,
    now_ms: i64,
    timeout_ms: u64,
) -> bool {
    if !auto_expiry || timeout_ms > i64::MAX as u64 {
        return false;
    }
    now_ms.saturating_sub(started_at_ms) >= timeout_ms as i64
}

#[inline]
pub fn war_is_valid_id(value: f64) -> bool {
    is_safe_integer(value) && value > 0.0
}

#[inline]
pub fn war_key(from: f64, to: f64) -> String {
    format!("{}:{}", fmt_js_num(from), fmt_js_num(to))
}

#[inline]
pub fn war_pair_key(a: f64, b: f64) -> String {
    format!(
        "{}:{}",
        fmt_js_num(js_min(a, b)),
        fmt_js_num(js_max(a, b))
    )
}

#[derive(Debug, Clone, PartialEq)]
pub struct WarRelation {
    pub outgoing: bool,
    pub incoming: bool,
    pub mutual: bool,
    pub revision: f64,
    pub status: &'static str,
}

pub fn war_relation(sent: bool, out_rev: f64, received: bool, in_rev: f64) -> WarRelation {
    let revision = js_max(or_zero(out_rev), or_zero(in_rev));
    let status = match (sent, received) {
        (true, true) => "mutual",
        (true, false) => "outgoing",
        (false, true) => "incoming",
        (false, false) => "neutral",
    };
    WarRelation {
        outgoing: sent,
        incoming: received,
        mutual: sent && received,
        revision,
        status,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct WarClanRef {
    pub id: Option<f64>,
    pub level: f64,
    pub members: f64,
    pub ally_id: f64,
    pub dissolving_expiry_time: f64,
}

#[inline]
fn war_refusal(clan: &WarClanRef, manual: bool) -> Option<&'static str> {
    if clan.dissolving_expiry_time > 0.0 {
        return Some("clan_dissolving");
    }
    if clan.level < WAR_MIN_LEVEL as f64 {
        return Some("clan_level");
    }
    if !manual && clan.members < WAR_MIN_MEMBERS as f64 {
        return Some("clan_members");
    }
    None
}

pub fn war_declaration(
    clan: Option<&WarClanRef>,
    target: Option<&WarClanRef>,
    outgoing_count: f64,
    manual: bool,
    replying: bool,
) -> Option<&'static str> {
    let (Some(c), Some(t)) = (clan, target) else {
        return Some("clan_not_found");
    };
    if c.id == t.id {
        return Some("own_clan");
    }
    if c.ally_id > 0.0 && c.ally_id == t.ally_id {
        return Some("same_alliance");
    }
    if let Some(reason) = war_refusal(c, manual) {
        return Some(reason);
    }
    if let Some(reason) = war_refusal(t, manual || replying) {
        return Some(reason);
    }
    if outgoing_count >= WAR_MAX_DECLARATIONS as f64 {
        return Some("war_limit");
    }
    None
}

/// Extends `war_declaration` with the actor's war-declaration privilege gate.
pub fn war_declaration_with_privilege(
    has_war_privilege: bool,
    clan: Option<&WarClanRef>,
    target: Option<&WarClanRef>,
    outgoing_count: f64,
    manual: bool,
    replying: bool,
) -> Option<&'static str> {
    if !has_war_privilege {
        return Some("no_privilege");
    }
    war_declaration(clan, target, outgoing_count, manual, replying)
}

/// Canonical C4 v2.1 clan war declaration check: when `member_count_enabled`
/// is true, the declarer must meet `WAR_MIN_MEMBERS` even for manual/reply
/// declarations, while a `replying` target is exempted from the member floor.
pub fn c4_war_declaration(
    clan: Option<&WarClanRef>,
    target: Option<&WarClanRef>,
    outgoing_count: f64,
    replying: bool,
    member_count_enabled: bool,
) -> Option<&'static str> {
    let (Some(c), Some(t)) = (clan, target) else {
        return Some("clan_not_found");
    };
    if c.id == t.id {
        return Some("own_clan");
    }
    if c.ally_id > 0.0 && c.ally_id == t.ally_id {
        return Some("same_alliance");
    }
    if let Some(reason) = war_refusal(c, !member_count_enabled) {
        return Some(reason);
    }
    if let Some(reason) = war_refusal(t, !member_count_enabled || replying) {
        return Some(reason);
    }
    if outgoing_count >= WAR_MAX_DECLARATIONS as f64 {
        return Some("war_limit");
    }
    None
}

/// Extends `c4_war_declaration` with the actor's war-declaration privilege gate.
pub fn c4_war_declaration_with_privilege(
    has_war_privilege: bool,
    clan: Option<&WarClanRef>,
    target: Option<&WarClanRef>,
    outgoing_count: f64,
    replying: bool,
    member_count_enabled: bool,
) -> Option<&'static str> {
    if !has_war_privilege {
        return Some("no_privilege");
    }
    c4_war_declaration(clan, target, outgoing_count, replying, member_count_enabled)
}

#[inline]
pub fn war_can_wage(clan: Option<&WarClanRef>, members: f64) -> bool {
    let Some(c) = clan else {
        return false;
    };
    let with_members = WarClanRef { members, ..*c };
    war_refusal(&with_members, false).is_none()
}

// ===========================================================================
// 3. ClanStageMetrics
// ===========================================================================

pub const STAGE_SAMPLE_LIMIT: usize = 256;

#[derive(Debug, Clone, PartialEq)]
pub struct StageStats {
    pub count: u32,
    pub avg_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
}

pub fn stage_append_sample(existing: &[f64], duration_ms: f64) -> Vec<f64> {
    let sample = finite_or(duration_ms, 0.0).max(0.0);
    let mut values = existing.to_vec();
    values.push(sample);
    if values.len() > STAGE_SAMPLE_LIMIT {
        let excess = values.len() - STAGE_SAMPLE_LIMIT;
        values.drain(0..excess);
    }
    values
}

pub fn stage_percentile(sorted: &[f64], ratio: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx_f = (sorted.len() as f64 * ratio).ceil() - 1.0;
    let idx = if idx_f.is_nan() {
        0
    } else if idx_f <= 0.0 {
        0
    } else if idx_f >= (sorted.len() - 1) as f64 {
        sorted.len() - 1
    } else {
        idx_f as usize
    };
    sorted[idx]
}

pub fn stage_stats(values: &[f64]) -> StageStats {
    if values.is_empty() {
        return StageStats {
            count: 0,
            avg_ms: 0.0,
            p95_ms: 0.0,
            max_ms: 0.0,
        };
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| f64_cmp_asc(*a, *b));
    let total: f64 = sorted.iter().sum();
    let count = sorted.len().min(u32::MAX as usize) as u32;
    StageStats {
        count,
        avg_ms: js_round(total / sorted.len() as f64),
        p95_ms: js_round(stage_percentile(&sorted, 0.95)),
        max_ms: js_round(sorted[sorted.len() - 1]),
    }
}

pub fn stage_snapshot(entries: &[(String, Vec<f64>)]) -> Vec<(String, StageStats)> {
    entries
        .iter()
        .map(|(stage, values)| (stage.clone(), stage_stats(values)))
        .collect()
}

// ===========================================================================
// 4. ClanRaidSupply
// ===========================================================================

pub const RAID_SUPPLY_TIMEOUT_MS: f64 = 10.0 * 60.0 * 1000.0;

#[inline]
pub fn raid_supply_missing(
    has_roster: bool,
    has_target: bool,
    target_qty: f64,
    owned_qty: f64,
) -> Option<f64> {
    if !has_roster || !has_target || !(target_qty > 0.0) {
        return None;
    }
    let missing = js_max(0.0, target_qty - or_zero(owned_qty));
    if missing == 0.0 || missing.is_nan() {
        None
    } else {
        Some(missing)
    }
}

#[inline]
pub fn raid_supply_validate_quote(
    has_quote: bool,
    quote_units: f64,
    missing: f64,
    cash: f64,
    cash_needed: f64,
    price_cap: f64,
) -> Option<&'static str> {
    if !has_quote || quote_units < missing {
        return Some("raid_supplies_unavailable");
    }
    if !cash_needed.is_finite() || !(price_cap > 0.0) || cash_needed > cash {
        return Some("raid_consumables_funds");
    }
    None
}

pub struct RaidQuoteLine {
    pub record_id: String,
    pub line_id: String,
    pub count: f64,
}

pub fn raid_supply_claim_deltas(lines: &[RaidQuoteLine]) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = Vec::new();
    let mut idx_map: HashMap<String, usize> = HashMap::new();
    for line in lines {
        let key = format!("{}:{}", line.record_id, line.line_id);
        if let Some(&idx) = idx_map.get(&key) {
            out[idx].1 += line.count;
        } else {
            idx_map.insert(key.clone(), out.len());
            out.push((key, line.count));
        }
    }
    out
}

#[inline]
pub fn raid_supply_marker_meta(
    generation: &str,
    character_id: f64,
    timestamp: f64,
) -> (String, f64) {
    (
        format!("clanraid_{generation}_{}", fmt_js_num(character_id)),
        timestamp + RAID_SUPPLY_TIMEOUT_MS,
    )
}

#[derive(Debug, Clone, PartialEq)]
pub struct RaidAdvanceDecision {
    pub action: &'static str,
    pub missing: f64,
    pub next_resolve_at: f64,
}

pub fn raid_supply_advance_decision(
    marker_owner: Option<&str>,
    has_travel: bool,
    has_market_return: bool,
    activity: &str,
    target_qty: f64,
    owned_qty: f64,
    timestamp: f64,
) -> RaidAdvanceDecision {
    if marker_owner != Some("clan")
        || has_travel
        || has_market_return
        || matches!(activity, "traveling" | "shopping" | "dead")
    {
        return RaidAdvanceDecision {
            action: "noop",
            missing: 0.0,
            next_resolve_at: 0.0,
        };
    }
    let missing = js_max(0.0, target_qty - or_zero(owned_qty));
    if !(missing > 0.0) {
        RaidAdvanceDecision {
            action: "complete",
            missing: 0.0,
            next_resolve_at: timestamp + 1000.0,
        }
    } else {
        RaidAdvanceDecision {
            action: "acquire",
            missing,
            next_resolve_at: 0.0,
        }
    }
}

// ===========================================================================
// 5. ClanAmbitionRules (C4 Quest 503)
// ===========================================================================

pub const AMBITION_ID: u32 = 503;
pub const AMBITION_KEYS: u32 = 6;
pub const AMBITION_SP_REWARD: u32 = 250_000;
pub const AMBITION_SP_ROUNDING: SpRounding = SpRounding::Floor;
pub const AMBITION_BOT_MIN_LEVEL: u32 = 65;

pub const AMBITION_KEEPER_BANISHMENT: (i32, i32, i32) = (185_462, 20_342, -3_250);

pub const AMBITION_NPC: [(&str, u32); 10] = [
    ("gustav", 7760),
    ("martien", 7645),
    ("fritz", 7761),
    ("lutz", 7762),
    ("kurtz", 7763),
    ("kusto", 7512),
    ("balthazar", 7764),
    ("rodemai", 7868),
    ("cleo", 7766),
    ("coffer", 7765),
];

pub const AMBITION_MOB: [(&str, u32); 9] = [
    ("drake", 137),
    ("thunder", 243),
    ("blitz", 5178),
    ("soldier", 654),
    ("scout", 656),
    ("guard", 668),
    ("keymaster", 5179),
    ("slave", 5180),
    ("keeper", 5181),
];

pub const AMBITION_ITEM: [(&str, u32); 16] = [
    ("recipe", 3838),
    ("mist", 3839),
    ("blitz", 3840),
    ("drake", 3841),
    ("thunder", 3842),
    ("brooch", 3843),
    ("crystal", 3844),
    ("broken", 3845),
    ("stone", 3846),
    ("key", 3847),
    ("first", 3866),
    ("second", 3867),
    ("third", 3868),
    ("scepter", 3869),
    ("seal", 3870),
    ("coin", 3871),
];

pub const AMBITION_NAMES: [(u32, &str); 16] = [
    (3838, "Recipe: Titan's Powerstone"),
    (3839, "Mist Drake Egg"),
    (3840, "Blitz Wyrm Egg"),
    (3841, "Drake Egg"),
    (3842, "Thunder Wyrm Egg"),
    (3843, "Brooch of the Magpie"),
    (3844, "Nebulite Crystals"),
    (3845, "Broken Titan's Powerstone"),
    (3846, "Titan's Powerstone"),
    (3847, "Imperial Key"),
    (3866, "Gustav's 1st Letter"),
    (3867, "Gustav's 2nd Letter"),
    (3868, "Gustav's 3rd Letter"),
    (3869, "Scepter of Judgment"),
    (3870, "Seal of Aspiration"),
    (3871, "Black Anvil Coin"),
];

pub const AMBITION_EGGS: [(u32, f64); 4] =
    [(3842, 10.0), (3841, 10.0), (3840, 10.0), (3839, 10.0)];

pub const AMBITION_GOLEM: [(u32, f64); 2] = [(3846, 10.0), (3844, 10.0)];

pub const AMBITION_KILL_NPCS: [u32; 9] = [137, 243, 5178, 654, 656, 668, 5179, 5180, 5181];
pub const Q503_KILL_NPCS: [u32; 11] = [
    AMBITION_KILL_NPCS[0],
    AMBITION_KILL_NPCS[1],
    AMBITION_KILL_NPCS[2],
    AMBITION_KILL_NPCS[3],
    AMBITION_KILL_NPCS[4],
    AMBITION_KILL_NPCS[5],
    AMBITION_KILL_NPCS[6],
    AMBITION_KILL_NPCS[7],
    AMBITION_KILL_NPCS[8],
    282,
    285,
];
pub const Q503_REWARD_ITEMS: [u32; 2] = [3870, 3838];
pub const AMBITION_DYNAMIC_NPCS: [u32; 4] = [5178, 5179, 5180, 7765];

pub struct AmbitionCorpseDef {
    pub key: &'static str,
    pub npc: u32,
    pub give: &'static [(u32, u32)],
    pub ambush: Option<u32>,
}

const FRITZ_GIVE: [(u32, u32); 1] = [(3840, 3)];
const LUTZ_GIVE: [(u32, u32); 2] = [(3840, 3), (3839, 4)];
const KURTZ_GIVE: [(u32, u32); 2] = [(3839, 6), (3843, 1)];

pub const AMBITION_CORPSES: [AmbitionCorpseDef; 3] = [
    AmbitionCorpseDef {
        key: "fritz",
        npc: 7761,
        give: &FRITZ_GIVE,
        ambush: Some(2),
    },
    AmbitionCorpseDef {
        key: "lutz",
        npc: 7762,
        give: &LUTZ_GIVE,
        ambush: Some(2),
    },
    AmbitionCorpseDef {
        key: "kurtz",
        npc: 7763,
        give: &KURTZ_GIVE,
        ambush: None,
    },
];

pub struct AmbitionTalkDef {
    pub key: &'static str,
    pub npc: u32,
    pub from: &'static [u32],
    pub next: Option<u32>,
    pub take: Option<&'static [(u32, f64)]>,
    pub give: Option<&'static [(u32, u32)]>,
    pub label: &'static str,
}

const TAKE_FIRST: [(u32, f64); 1] = [(3866, 1.0)];
const GIVE_FIRST: [(u32, u32); 1] = [(3866, 1)];
const TAKE_BROOCH: [(u32, f64); 1] = [(3843, 1.0)];
const GIVE_COIN: [(u32, u32); 1] = [(3871, 1)];
const GIVE_SECOND: [(u32, u32); 1] = [(3867, 1)];
const TAKE_SECOND: [(u32, f64); 1] = [(3867, 1.0)];
const TAKE_COIN: [(u32, f64); 1] = [(3871, 1.0)];
const GIVE_RECIPE: [(u32, u32); 1] = [(3838, 1)];
const GIVE_THIRD: [(u32, u32); 1] = [(3868, 1)];
const TAKE_THIRD: [(u32, f64); 1] = [(3868, 1.0)];
const TAKE_KEYS: [(u32, f64); 1] = [(3847, 6.0)];
const GIVE_SCEPTER: [(u32, u32); 1] = [(3869, 1)];
const TAKE_SCEPTER: [(u32, f64); 1] = [(3869, 1.0)];
const GIVE_SEAL: [(u32, u32); 1] = [(3870, 1)];

pub const AMBITION_TALK: [AmbitionTalkDef; 20] = [
    AmbitionTalkDef {
        key: "start",
        npc: 7760,
        from: &[0],
        next: Some(1),
        take: None,
        give: Some(&GIVE_FIRST),
        label: "Accept the commission",
    },
    AmbitionTalkDef {
        key: "meet_martien",
        npc: 7645,
        from: &[1],
        next: Some(2),
        take: Some(&TAKE_FIRST),
        give: None,
        label: "Ask about the dragon eggs",
    },
    AmbitionTalkDef {
        key: "eggs",
        npc: 7645,
        from: &[2],
        next: Some(3),
        take: Some(&AMBITION_EGGS),
        give: None,
        label: "Deliver the four sets of eggs",
    },
    AmbitionTalkDef {
        key: "coin",
        npc: 7512,
        from: &[2, 3, 4],
        next: None,
        take: Some(&TAKE_BROOCH),
        give: Some(&GIVE_COIN),
        label: "Return the brooch to Kusto",
    },
    AmbitionTalkDef {
        key: "second",
        npc: 7760,
        from: &[3],
        next: Some(4),
        take: None,
        give: Some(&GIVE_SECOND),
        label: "Receive the second letter",
    },
    AmbitionTalkDef {
        key: "meet_smith",
        npc: 7764,
        from: &[4],
        next: Some(5),
        take: Some(&TAKE_SECOND),
        give: None,
        label: "Ask about the golem research",
    },
    AmbitionTalkDef {
        key: "recipe",
        npc: 7764,
        from: &[5],
        next: None,
        take: Some(&TAKE_COIN),
        give: Some(&GIVE_RECIPE),
        label: "Exchange the Black Anvil Coin for the recipe",
    },
    AmbitionTalkDef {
        key: "research",
        npc: 7764,
        from: &[5],
        next: Some(6),
        take: Some(&AMBITION_GOLEM),
        give: None,
        label: "Deliver the research materials",
    },
    AmbitionTalkDef {
        key: "third",
        npc: 7760,
        from: &[6],
        next: Some(7),
        take: None,
        give: Some(&GIVE_THIRD),
        label: "Receive the third letter",
    },
    AmbitionTalkDef {
        key: "meet_rodemai",
        npc: 7868,
        from: &[7],
        next: Some(8),
        take: Some(&TAKE_THIRD),
        give: None,
        label: "Ask Rodemai about the scepter",
    },
    AmbitionTalkDef {
        key: "riddle",
        npc: 7766,
        from: &[8],
        next: Some(9),
        take: None,
        give: None,
        label: "Listen to Cleo\u{2019}s riddle",
    },
    AmbitionTalkDef {
        key: "cemetery",
        npc: 7868,
        from: &[9],
        next: Some(10),
        take: None,
        give: None,
        label: "Ask Rodemai to explain the riddle",
    },
    AmbitionTalkDef {
        key: "coffer",
        npc: 7765,
        from: &[10],
        next: Some(11),
        take: Some(&TAKE_KEYS),
        give: Some(&GIVE_SCEPTER),
        label: "Use six Imperial Keys",
    },
    AmbitionTalkDef {
        key: "return_scepter",
        npc: 7868,
        from: &[11],
        next: Some(12),
        take: None,
        give: None,
        label: "Tell Rodemai you recovered the scepter",
    },
    AmbitionTalkDef {
        key: "finish",
        npc: 7760,
        from: &[11, 12],
        next: Some(13),
        take: Some(&TAKE_SCEPTER),
        give: Some(&GIVE_SEAL),
        label: "Hand over the Scepter of Judgment",
    },
    AmbitionTalkDef {
        key: "restore_seal",
        npc: 7760,
        from: &[13],
        next: None,
        take: None,
        give: Some(&GIVE_SEAL),
        label: "Replace my lost Seal of Aspiration",
    },
    AmbitionTalkDef {
        key: "discuss",
        npc: 7760,
        from: &[11],
        next: Some(12),
        take: None,
        give: None,
        label: "Ask what he intends to do with the scepter",
    },
    AmbitionTalkDef {
        key: "fritz",
        npc: 7761,
        from: &[2],
        next: None,
        take: None,
        give: None,
        label: "Search the fallen hunter",
    },
    AmbitionTalkDef {
        key: "lutz",
        npc: 7762,
        from: &[2],
        next: None,
        take: None,
        give: None,
        label: "Search the fallen hunter",
    },
    AmbitionTalkDef {
        key: "kurtz",
        npc: 7763,
        from: &[2],
        next: None,
        take: None,
        give: None,
        label: "Search the fallen hunter",
    },
];

#[inline]
pub fn ambition_count(items: &[(u32, f64)], id: f64) -> f64 {
    if !is_safe_integer(id) || id < 0.0 || id > u32::MAX as f64 {
        return 0.0;
    }
    let target = id as u32;
    items
        .iter()
        .rev()
        .find(|(k, _)| *k == target)
        .map(|(_, v)| *v)
        .unwrap_or(0.0)
}

#[inline]
pub fn ambition_has(items: &[(u32, f64)], required: &[(f64, f64)]) -> bool {
    required
        .iter()
        .all(|&(id, amt)| ambition_count(items, id) >= amt)
}

pub fn ambition_can_talk_event(stage: Option<f64>, items: &[(u32, f64)], event: &str) -> bool {
    let Some(step) = AMBITION_TALK.iter().find(|t| t.key == event) else {
        return false;
    };
    if event == "restore_seal" && ambition_count(items, 3870.0) != 0.0 {
        return false;
    }
    let Some(st) = stage else {
        return false;
    };
    if !step.from.iter().any(|&f| f as f64 == st) {
        return false;
    }
    match step.take {
        Some(req) => req
            .iter()
            .all(|&(id, amt)| ambition_count(items, id as f64) >= amt),
        None => true,
    }
}

// ===========================================================================
// 6. ClanCraftingPolicy
// ===========================================================================

pub const CRAFTING_RESOURCE_IDS: [u32; 46] = [
    1864, 1865, 1866, 1867, 1868, 1869, 1870, 1871, 1872, 1873, 1874, 1875, 1876, 1877, 1878, 1879,
    1880, 1881, 1882, 1883, 1884, 1885, 1886, 1887, 1888, 1889, 1890, 1891, 1892, 1893, 1894, 1895,
    4039, 4040, 4041, 4042, 4043, 4044, 4045, 4046, 4047, 5220, 5549, 5550, 5551, 5552,
];

pub const CRAFTING_DUAL_COMPONENT_IDS: [u32; 24] = [
    69, 72, 73, 74, 75, 76, 77, 79, 80, 123, 125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135,
    142, 2499, 2500,
];

#[inline]
pub fn crafting_is_resource(id: f64) -> bool {
    if !is_safe_integer(id) || id < 0.0 || id > u32::MAX as f64 {
        return false;
    }
    CRAFTING_RESOURCE_IDS.contains(&(id as u32))
}

#[inline]
pub fn crafting_is_dual_component(id: f64) -> bool {
    if !is_safe_integer(id) || id < 0.0 || id > u32::MAX as f64 {
        return false;
    }
    CRAFTING_DUAL_COMPONENT_IDS.contains(&(id as u32))
}

#[inline]
pub fn crafting_clan_id_for(clan_id: Option<f64>, stats_clan_id: Option<f64>) -> f64 {
    clan_id.or(stats_clan_id).unwrap_or(0.0)
}

#[inline]
pub fn crafting_is_personal_craft(
    clan_id: f64,
    plan_strategy: Option<&str>,
    plan_clan_goal_id: f64,
    is_dual_bridge: bool,
) -> bool {
    clan_id > 0.0 && plan_strategy == Some("craft") && plan_clan_goal_id != clan_id && !is_dual_bridge
}

pub struct CraftingStockRow {
    pub self_id: f64,
    pub kind: String,
    pub name: Option<String>,
    pub amount: f64,
    pub reserved_amount: f64,
    pub is_recipe: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CraftingStockDelta {
    pub self_id: f64,
    pub name: Option<String>,
    pub amount: f64,
}

pub fn crafting_stock_delta(
    rows: &[CraftingStockRow],
    include_dual_components: bool,
) -> Vec<CraftingStockDelta> {
    let mut out: Vec<CraftingStockDelta> = Vec::new();
    let mut idx_map: HashMap<u64, usize> = HashMap::new();
    for row in rows {
        let is_material = row.kind.starts_with("Other.Material")
            || row.is_recipe
            || (include_dual_components && crafting_is_dual_component(row.self_id));
        if !is_material {
            continue;
        }
        let avail = js_max(0.0, or_zero(row.amount) - or_zero(row.reserved_amount));
        let key = f64_key(row.self_id);
        if let Some(&idx) = idx_map.get(&key) {
            out[idx].name = row.name.clone();
            out[idx].amount += avail;
        } else {
            idx_map.insert(key, out.len());
            out.push(CraftingStockDelta {
                self_id: row.self_id,
                name: row.name.clone(),
                amount: avail,
            });
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct CraftingProvider {
    pub recipe_id: f64,
    pub public_station: bool,
    pub known: bool,
    pub workshop: bool,
}

#[derive(Debug, Clone)]
pub struct CraftingRecipeNode {
    pub recipe_id: f64,
    pub recipe_item_id: f64,
    pub product_id: f64,
    pub product_count: f64,
    pub materials: Vec<(f64, f64)>,
}

pub fn crafting_provider_materials(
    materials: &[(f64, f64)],
    recipe_item_id: f64,
    provider: Option<&CraftingProvider>,
    batches: f64,
) -> Vec<(f64, f64)> {
    let is_station = match provider {
        None => true,
        Some(p) => p.public_station,
    };
    if is_station {
        if recipe_item_id > 0.0 {
            return materials
                .iter()
                .copied()
                .filter(|&(self_id, _)| self_id != recipe_item_id)
                .collect();
        }
        return materials.to_vec();
    }
    let p = provider.expect("checked above");
    if p.known || p.workshop {
        return materials.to_vec();
    }
    let mut out = materials.to_vec();
    let add = 1.0 / batches;
    if let Some(row) = out
        .iter_mut()
        .find(|(self_id, _)| *self_id == recipe_item_id)
    {
        row.1 += add;
    } else {
        out.push((recipe_item_id, add));
    }
    out
}

pub struct CraftingRequirementsOut {
    pub demand: Vec<(f64, f64)>,
    pub used_recipes: Vec<f64>,
}

pub fn crafting_requirements(
    root: Option<&CraftingRecipeNode>,
    recipes: &[CraftingRecipeNode],
    inventory: &[(f64, f64)],
    allowed_recipe_ids: Option<&[f64]>,
    count: f64,
    providers: &[CraftingProvider],
    component_recipes: &[(f64, f64)],
) -> CraftingRequirementsOut {
    let mut owned: HashMap<u64, f64> = HashMap::new();
    for &(id, amt) in inventory {
        owned.insert(f64_key(id), or_zero(amt));
    }

    let mut by_id: HashMap<u64, &CraftingRecipeNode> = HashMap::new();
    let mut by_product: HashMap<u64, &CraftingRecipeNode> = HashMap::new();
    for r in recipes {
        by_id.entry(f64_key(r.recipe_id)).or_insert(r);
        if r.product_id.is_finite() {
            by_product.entry(f64_key(r.product_id)).or_insert(r);
        }
    }
    if let Some(r) = root {
        by_id.insert(f64_key(r.recipe_id), r);
    }

    let prov_map: HashMap<u64, &CraftingProvider> = providers
        .iter()
        .map(|p| (f64_key(p.recipe_id), p))
        .collect();
    let comp_map: HashMap<u64, f64> = component_recipes
        .iter()
        .map(|&(item_id, recipe_id)| (f64_key(item_id), recipe_id))
        .collect();
    let allowed_set: Option<HashSet<u64>> =
        allowed_recipe_ids.map(|ids| ids.iter().map(|&id| f64_key(id)).collect());

    let mut demand: Vec<(f64, f64)> = Vec::new();
    let mut demand_idx: HashMap<u64, usize> = HashMap::new();
    let mut used_recipes: Vec<f64> = Vec::new();
    let mut used_set: HashSet<u64> = HashSet::new();

    #[allow(clippy::too_many_arguments)]
    fn visit(
        current: Option<&CraftingRecipeNode>,
        batches: f64,
        ancestors: &HashSet<u64>,
        by_id: &HashMap<u64, &CraftingRecipeNode>,
        by_product: &HashMap<u64, &CraftingRecipeNode>,
        prov_map: &HashMap<u64, &CraftingProvider>,
        comp_map: &HashMap<u64, f64>,
        allowed_set: &Option<HashSet<u64>>,
        owned: &mut HashMap<u64, f64>,
        demand: &mut Vec<(f64, f64)>,
        demand_idx: &mut HashMap<u64, usize>,
        used_recipes: &mut Vec<f64>,
        used_set: &mut HashSet<u64>,
    ) {
        let Some(cur) = current else {
            return;
        };
        let cur_key = f64_key(cur.recipe_id);
        if ancestors.contains(&cur_key) {
            return;
        }
        if used_set.insert(cur_key) {
            used_recipes.push(cur.recipe_id);
        }
        let mut seen = ancestors.clone();
        seen.insert(cur_key);

        let provider = prov_map.get(&cur_key).copied();
        let materials =
            crafting_provider_materials(&cur.materials, cur.recipe_item_id, provider, batches);
        for (mat_id, mat_amt) in materials {
            let amount = mat_amt * batches;
            let mat_key = f64_key(mat_id);
            if let Some(&idx) = demand_idx.get(&mat_key) {
                demand[idx].1 += amount;
            } else {
                demand_idx.insert(mat_key, demand.len());
                demand.push((mat_id, amount));
            }
            let cur_owned = owned.get(&mat_key).copied().unwrap_or(0.0);
            let used = js_min(amount, cur_owned);
            owned.insert(mat_key, cur_owned - used);
            let missing = amount - used;
            if missing > 0.0 {
                let child = comp_map
                    .get(&mat_key)
                    .and_then(|&cid| by_id.get(&f64_key(cid)).copied())
                    .or_else(|| by_product.get(&mat_key).copied());
                if let Some(ch) = child {
                    let allowed = match allowed_set {
                        None => true,
                        Some(set) => set.contains(&f64_key(ch.recipe_id)),
                    };
                    if allowed {
                        let pc = js_max(1.0, ch.product_count);
                        let child_batches = (missing / pc).ceil();
                        visit(
                            Some(ch),
                            child_batches,
                            &seen,
                            by_id,
                            by_product,
                            prov_map,
                            comp_map,
                            allowed_set,
                            owned,
                            demand,
                            demand_idx,
                            used_recipes,
                            used_set,
                        );
                    }
                }
            }
        }
    }

    let ancestors = HashSet::new();
    visit(
        root,
        count,
        &ancestors,
        &by_id,
        &by_product,
        &prov_map,
        &comp_map,
        &allowed_set,
        &mut owned,
        &mut demand,
        &mut demand_idx,
        &mut used_recipes,
        &mut used_set,
    );

    CraftingRequirementsOut {
        demand,
        used_recipes,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn crafting_warehouse_materials(
    root: Option<&CraftingRecipeNode>,
    recipes: &[CraftingRecipeNode],
    plan_materials: &[(f64, f64)],
    providers: &[CraftingProvider],
    component_recipes: &[(f64, f64)],
    inventory: &[(f64, f64)],
    rows: &[(f64, f64, f64)],
    stored_inventory: &[(f64, f64)],
) -> Vec<(f64, f64)> {
    let mut owned: HashMap<u64, f64> = HashMap::new();
    for &(id, amt) in inventory {
        owned.insert(f64_key(id), amt);
    }
    for &(id, amt) in stored_inventory {
        let k = f64_key(id);
        let cur = or_zero(owned.get(&k).copied().unwrap_or(0.0));
        owned.insert(k, cur + js_max(0.0, or_zero(amt)));
    }

    let mut combined_map: HashMap<u64, f64> = owned.clone();
    for &(id, amt, reserved) in rows {
        let k = f64_key(id);
        let add = js_max(0.0, or_zero(amt) - or_zero(reserved));
        let cur = or_zero(combined_map.get(&k).copied().unwrap_or(0.0));
        combined_map.insert(k, cur + add);
    }
    let combined: Vec<(f64, f64)> = combined_map
        .iter()
        .map(|(&k, &v)| (f64::from_bits(k), v))
        .collect();

    let demand: Vec<(f64, f64)> = if root.is_some() {
        crafting_requirements(
            root,
            recipes,
            &combined,
            None,
            1.0,
            providers,
            component_recipes,
        )
        .demand
    } else {
        let mut out: Vec<(f64, f64)> = Vec::new();
        let mut idx_map: HashMap<u64, usize> = HashMap::new();
        for &(id, amt) in plan_materials {
            let k = f64_key(id);
            if let Some(&idx) = idx_map.get(&k) {
                out[idx].1 = amt;
            } else {
                idx_map.insert(k, out.len());
                out.push((id, amt));
            }
        }
        out
    };

    let mut available: HashMap<u64, f64> = HashMap::new();
    for &(id, amt, reserved) in rows {
        let k = f64_key(id);
        let add = js_max(0.0, amt - or_zero(reserved));
        *available.entry(k).or_insert(0.0) += add;
    }

    demand
        .into_iter()
        .filter_map(|(self_id, required)| {
            let k = f64_key(self_id);
            let avail = available.get(&k).copied().unwrap_or(0.0);
            let owned_amt = or_zero(owned.get(&k).copied().unwrap_or(0.0));
            let amount = js_min(avail, js_max(0.0, required - owned_amt));
            if amount > 0.0 {
                Some((self_id, amount))
            } else {
                None
            }
        })
        .collect()
}

// ===========================================================================
// 7. ClanWarehousePolicy
// ===========================================================================

#[inline]
pub fn warehouse_is_blood_mark(self_id: f64, blood_mark_item_id: Option<f64>) -> bool {
    let target = match blood_mark_item_id {
        Some(v) if !v.is_nan() && v != 0.0 => v,
        _ => 1419.0,
    };
    self_id == target
}

#[allow(clippy::too_many_arguments)]
pub fn warehouse_is_candidate(
    self_id: f64,
    amount: f64,
    kind: &str,
    equipped: bool,
    equipped_count: f64,
    demand: f64,
    is_skill_book: bool,
    is_recipe: bool,
    blood_mark_item_id: Option<f64>,
) -> bool {
    let id = or_zero(self_id);
    let amt = or_zero(amount);
    let eq_cnt = or_zero(equipped_count);
    if id == 0.0 || id == 57.0 || amt <= 0.0 || equipped || eq_cnt > 0.0 {
        return false;
    }
    or_zero(demand) > 0.0
        && !is_skill_book
        && (is_recipe
            || crafting_is_resource(id)
            || kind.starts_with("Other.Material")
            || warehouse_is_blood_mark(id, blood_mark_item_id)
            || kind.starts_with("Weapon.")
            || kind.starts_with("Armor."))
}

pub struct WarehouseCandidateInput {
    pub index: u32,
    pub id: f64,
    pub self_id: f64,
    pub name: String,
    pub kind: String,
    pub amount: f64,
    pub enchant: f64,
    pub equipped: bool,
    pub equipped_count: f64,
    pub stackable: bool,
    pub is_skill_book: bool,
    pub is_recipe: bool,
    pub demand: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WarehouseDepositCandidate {
    pub index: u32,
    pub id: f64,
    pub self_id: f64,
    pub name: String,
    pub kind: String,
    pub amount: f64,
    pub enchant: f64,
    pub stackable: bool,
    pub recipe_limit: f64,
    pub reason: &'static str,
}

pub fn warehouse_deposit_candidates(
    items: &[WarehouseCandidateInput],
    reserved_entries: &[(f64, f64)],
    warehouse_items: &[(f64, f64)],
    blood_mark_item_id: Option<f64>,
) -> Vec<WarehouseDepositCandidate> {
    let mut reserved: HashMap<u64, f64> = HashMap::new();
    for &(id, amt) in reserved_entries {
        reserved.insert(f64_key(id), amt);
    }

    struct Intermediate<'a> {
        src: &'a WarehouseCandidateInput,
        id: f64,
        self_id: f64,
        amount: f64,
        enchant: f64,
    }

    let mut rows: Vec<Intermediate<'_>> = Vec::new();
    for item in items {
        let raw_amount = or_zero(item.amount);
        let k = f64_key(item.self_id);
        let res = or_zero(reserved.get(&k).copied().unwrap_or(0.0));
        let protected = js_min(raw_amount, res);
        reserved.insert(k, js_max(0.0, res - protected));
        let next_amount = raw_amount - protected;

        if !warehouse_is_candidate(
            item.self_id,
            next_amount,
            &item.kind,
            item.equipped,
            item.equipped_count,
            item.demand,
            item.is_skill_book,
            item.is_recipe,
            blood_mark_item_id,
        ) {
            continue;
        }
        let id = or_zero(item.id);
        let amount = js_max(0.0, next_amount);
        let enchant = js_max(0.0, or_zero(item.enchant));
        if !(id > 0.0 && amount > 0.0) {
            continue;
        }
        rows.push(Intermediate {
            src: item,
            id,
            self_id: or_zero(item.self_id),
            amount,
            enchant,
        });
    }

    rows.sort_by(|a, b| f64_cmp_asc(a.id, b.id));

    let mut stored: HashMap<u64, f64> = HashMap::new();
    for &(self_id, amt) in warehouse_items {
        *stored.entry(f64_key(self_id)).or_insert(0.0) += or_zero(amt);
    }

    let mut selected: HashMap<u64, f64> = HashMap::new();
    let mut out = Vec::new();
    for row in rows {
        let k = f64_key(row.self_id);
        let recipe_limit = js_max(0.0, or_zero(row.src.demand));
        let stored_amt = stored.get(&k).copied().unwrap_or(0.0);
        let selected_amt = selected.get(&k).copied().unwrap_or(0.0);
        let left = js_max(0.0, recipe_limit - stored_amt - selected_amt);
        if !(left > 0.0) {
            continue;
        }
        let take_amt = js_min(row.amount, left);
        if !(take_amt > 0.0) {
            continue;
        }
        selected.insert(k, selected_amt + take_amt);
        let reason = if row.src.is_recipe {
            "recipe"
        } else if warehouse_is_blood_mark(row.self_id, blood_mark_item_id) {
            "progression_item"
        } else {
            "material"
        };
        out.push(WarehouseDepositCandidate {
            index: row.src.index,
            id: row.id,
            self_id: row.self_id,
            name: row.src.name.clone(),
            kind: row.src.kind.clone(),
            amount: take_amt,
            enchant: row.enchant,
            stackable: row.src.stackable,
            recipe_limit,
            reason,
        });
    }
    out
}

// ===========================================================================
// 8. ClanWarehouseEquipmentPolicy
// ===========================================================================

#[derive(Debug, Clone)]
pub struct EquipRowInput {
    pub id: f64,
    pub self_id: f64,
    pub amount: f64,
    pub enchant: f64,
    pub slot: f64,
    pub equipped: bool,
}

pub fn warehouse_equip_signature(rows: &[EquipRowInput]) -> String {
    let mut parts: Vec<String> = rows
        .iter()
        .filter(|r| r.equipped)
        .map(|r| {
            format!(
                "{}:{}:{}:{}:{}",
                fmt_js_num(r.id),
                fmt_js_num(r.self_id),
                fmt_js_num(r.amount),
                fmt_js_num(or_zero(r.enchant)),
                fmt_js_num(r.slot),
            )
        })
        .collect();
    parts.sort();
    parts.join("|")
}

pub struct WearableInventoryEntry {
    pub self_id: f64,
    pub amount: f64,
    pub expected_slots: Vec<f64>,
}

pub fn warehouse_equip_inventory_matches(
    rows: &[EquipRowInput],
    entries: &[WearableInventoryEntry],
) -> bool {
    for entry in entries {
        let mut total = 0.0;
        let mut actual_slots: Vec<f64> = Vec::new();
        for row in rows {
            if row.self_id == entry.self_id {
                total += row.amount;
                if row.equipped {
                    actual_slots.push(row.slot);
                }
            }
        }
        if total != entry.amount {
            return false;
        }
        actual_slots.sort_by(|a, b| f64_cmp_asc(*a, *b));
        if actual_slots.len() != entry.expected_slots.len() {
            return false;
        }
        for (a, b) in actual_slots.iter().zip(entry.expected_slots.iter()) {
            if a != b {
                return false;
            }
        }
    }
    true
}

#[inline]
pub fn warehouse_equip_stock_available(amount: f64, reserved_amount: f64) -> bool {
    amount - or_zero(reserved_amount) >= 1.0
}

pub fn warehouse_equip_conflict_slots(slot: i32) -> Vec<i32> {
    let mut slots = vec![slot];
    match slot {
        7 | 8 => slots.push(14),
        14 => {
            slots.push(7);
            slots.push(8);
        }
        15 => {
            slots.push(10);
            slots.push(11);
        }
        10 | 11 => slots.push(15),
        _ => {}
    }
    slots
}

pub fn warehouse_equip_returned_indices(rows: &[EquipRowInput], slot: i32) -> Option<Vec<u32>> {
    let conflicts = warehouse_equip_conflict_slots(slot);
    let mut indices = Vec::new();
    for (idx, row) in rows.iter().enumerate() {
        if row.equipped && conflicts.iter().any(|&c| row.slot == c as f64) {
            if row.amount != 1.0 {
                return None;
            }
            indices.push(idx as u32);
        }
    }
    Some(indices)
}

// ===========================================================================
// Unit tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alliance_rules_parity() {
        assert!(!alliance_is_chest(5172.0));
        assert!(alliance_is_chest(5173.0));
        assert!(alliance_is_chest(5177.0));
        assert!(!alliance_is_chest(5178.0));
        assert!(!alliance_is_chest(f64::NAN));

        assert!(!alliance_ritual_complete(&[true, true]));
        assert!(!alliance_ritual_complete(&[true, false, true]));
        assert!(alliance_ritual_complete(&[true, true, true]));

        // Deterministic rolls = [0, 0, 0, 0, 0]
        // flags starts [1, 0, 0, 1, 1, 0]
        // i=5, j=0 -> [0, 0, 0, 1, 1, 1]
        // i=4, j=0 -> [1, 0, 0, 1, 0, 1]
        // i=3, j=0 -> [1, 0, 0, 1, 0, 1]
        // i=2, j=0 -> [0, 0, 1, 1, 0, 1]
        // i=1, j=0 -> [0, 0, 1, 1, 0, 1]
        // slice(0,5) -> indices 2,3 => [5175, 5176]
        assert_eq!(
            alliance_chest_winning_types(&[0.0, 0.0, 0.0, 0.0, 0.0]),
            vec![5175, 5176]
        );
    }

    #[test]
    fn war_rules_parity() {
        assert!(war_is_valid_id(1.0));
        assert!(!war_is_valid_id(0.0));
        assert!(!war_is_valid_id(-1.0));
        assert!(!war_is_valid_id(1.5));
        assert!(!war_is_valid_id(f64::NAN));
        assert!(!war_is_valid_id(9_007_199_254_740_992.0));

        assert_eq!(war_key(10.0, 20.0), "10:20");
        assert_eq!(war_pair_key(20.0, 10.0), "10:20");

        let rel = war_relation(true, 1.0, false, 0.0);
        assert_eq!(rel.status, "outgoing");
        assert!(!rel.mutual);
        assert_eq!(rel.revision, 1.0);

        let a = WarClanRef {
            id: Some(10.0),
            level: 3.0,
            members: 15.0,
            ally_id: 0.0,
            dissolving_expiry_time: 0.0,
        };
        let b = WarClanRef {
            id: Some(20.0),
            ..a
        };
        assert_eq!(war_declaration(Some(&a), Some(&b), 0.0, false, false), None);
        assert_eq!(
            war_declaration(Some(&a), Some(&a), 0.0, false, false),
            Some("own_clan")
        );
        assert_eq!(
            war_declaration(
                Some(&a),
                Some(&WarClanRef { members: 1.0, ..b }),
                0.0,
                false,
                true
            ),
            None
        );
        assert_eq!(
            war_declaration(
                Some(&WarClanRef { members: 14.0, ..a }),
                Some(&b),
                0.0,
                false,
                true
            ),
            Some("clan_members")
        );
        assert_eq!(
            war_declaration(Some(&a), Some(&b), 30.0, false, false),
            Some("war_limit")
        );
        assert!(war_can_wage(Some(&a), 15.0));
        assert!(!war_can_wage(Some(&a), 14.0));
    }

    #[test]
    fn stage_metrics_parity() {
        let mut s = Vec::new();
        for i in 0..260 {
            s = stage_append_sample(&s, i as f64);
        }
        assert_eq!(s.len(), 256);
        assert_eq!(s[0], 4.0);
        assert_eq!(s[255], 259.0);

        let st = stage_stats(&[10.0, 20.0, 30.0, 40.0, f64::NAN]);
        assert_eq!(st.count, 5);
        assert!(st.avg_ms.is_nan());

        let st2 = stage_stats(&[10.0, 20.0, 30.0, 40.0]);
        assert_eq!(st2.count, 4);
        assert_eq!(st2.avg_ms, 25.0);
        assert_eq!(st2.p95_ms, 40.0);
        assert_eq!(st2.max_ms, 40.0);

        assert_eq!(js_round(0.49999999999999994), 0.0);
        assert_eq!(js_round(-1.5), -1.0);
        assert_eq!(js_round(0.5), 1.0);
    }

    #[test]
    fn raid_supply_parity() {
        assert_eq!(raid_supply_missing(false, true, 100.0, 0.0), None);
        assert_eq!(raid_supply_missing(true, true, 100.0, 100.0), None);
        assert_eq!(raid_supply_missing(true, true, 100.0, 20.0), Some(80.0));

        assert_eq!(
            raid_supply_validate_quote(true, 100.0, 100.0, 5000.0, f64::INFINITY, 10.0),
            Some("raid_consumables_funds")
        );
        assert_eq!(
            raid_supply_validate_quote(true, 99.0, 100.0, 5000.0, 1000.0, 10.0),
            Some("raid_supplies_unavailable")
        );
        assert_eq!(
            raid_supply_validate_quote(true, 100.0, 100.0, 5000.0, 1000.0, 10.0),
            None
        );

        let adv = raid_supply_advance_decision(Some("clan"), false, false, "hunting", 100.0, 100.0, 5000.0);
        assert_eq!(adv.action, "complete");
        assert_eq!(adv.next_resolve_at, 6000.0);
    }

    #[test]
    fn ambition_rules_parity() {
        let items = vec![(3866, 1.0), (3870, 1.0)];
        assert!(ambition_can_talk_event(Some(1.0), &items, "meet_martien"));
        assert!(!ambition_can_talk_event(Some(0.0), &items, "meet_martien"));
        assert!(!ambition_can_talk_event(Some(13.0), &items, "restore_seal"));
        assert!(ambition_can_talk_event(Some(13.0), &[(3866, 1.0)], "restore_seal"));
        assert!(!ambition_can_talk_event(None, &[], "start"));
        assert!(ambition_can_talk_event(Some(0.0), &[], "start"));
    }

    #[test]
    fn crafting_policy_parity() {
        assert!(crafting_is_resource(1864.0));
        assert!(crafting_is_resource(5552.0));
        assert!(!crafting_is_resource(1896.0));
        assert!(!crafting_is_resource(1458.0));
        assert!(crafting_is_dual_component(72.0));
        assert!(!crafting_is_dual_component(9999.0));

        let delta = crafting_stock_delta(
            &[CraftingStockRow {
                self_id: 72.0,
                kind: "Weapon.Sword".to_string(),
                name: Some("Sword".to_string()),
                amount: 2.0,
                reserved_amount: 1.0,
                is_recipe: false,
            }],
            true,
        );
        assert_eq!(delta.len(), 1);
        assert_eq!(delta[0].amount, 1.0);

        let root = CraftingRecipeNode {
            recipe_id: 999.0,
            recipe_item_id: f64::NAN,
            product_id: f64::NAN,
            product_count: f64::NAN,
            materials: vec![(1880.0, 2.0), (1458.0, 99.0)],
        };
        let child = CraftingRecipeNode {
            recipe_id: 100.0,
            recipe_item_id: 2000.0,
            product_id: 1880.0,
            product_count: 1.0,
            materials: vec![(1865.0, 5.0)],
        };
        let out = crafting_requirements(
            Some(&root),
            &[child],
            &[(1880.0, 1.0)],
            None,
            1.0,
            &[],
            &[],
        );
        assert_eq!(out.demand, vec![(1880.0, 2.0), (1865.0, 5.0), (1458.0, 99.0)]);
    }

    #[test]
    fn warehouse_policy_parity() {
        assert!(warehouse_is_blood_mark(1419.0, None));
        assert!(!warehouse_is_blood_mark(1419.0, Some(9999.0)));
        let items = vec![
            WarehouseCandidateInput {
                index: 0,
                id: 1.0,
                self_id: 1864.0,
                name: "Stem".to_string(),
                kind: "Other.Material".to_string(),
                amount: 12.0,
                enchant: 0.0,
                equipped: false,
                equipped_count: 0.0,
                stackable: true,
                is_skill_book: false,
                is_recipe: false,
                demand: 10.0,
            },
            WarehouseCandidateInput {
                index: 1,
                id: 2.0,
                self_id: 1864.0,
                name: "Stem".to_string(),
                kind: "Other.Material".to_string(),
                amount: 8.0,
                enchant: 0.0,
                equipped: false,
                equipped_count: 0.0,
                stackable: true,
                is_skill_book: false,
                is_recipe: false,
                demand: 10.0,
            },
        ];
        let out = warehouse_deposit_candidates(&items, &[], &[(1864.0, 3.0)], None);
        let total: f64 = out.iter().map(|r| r.amount).sum();
        assert_eq!(total, 7.0);
        assert_eq!(out[0].reason, "material");
    }

    #[test]
    fn warehouse_equipment_parity() {
        let rows = vec![
            EquipRowInput {
                id: 1.0,
                self_id: 990001.0,
                amount: 1.0,
                enchant: 0.0,
                slot: 10.0,
                equipped: true,
            },
            EquipRowInput {
                id: 2.0,
                self_id: 990002.0,
                amount: 1.0,
                enchant: 0.0,
                slot: 11.0,
                equipped: true,
            },
        ];
        assert_eq!(
            warehouse_equip_signature(&rows),
            "1:990001:1:0:10|2:990002:1:0:11"
        );
        assert_eq!(warehouse_equip_returned_indices(&rows, 15), Some(vec![0, 1]));
        let bad_rows = vec![EquipRowInput {
            amount: 2.0,
            ..rows[0].clone()
        }];
        assert_eq!(warehouse_equip_returned_indices(&bad_rows, 10), None);
    }

    #[test]
    fn c4_war_declaration_enforces_member_floor_except_replying_target_or_disabled() {
        let mk = |id: f64, members: f64| WarClanRef {
            id: Some(id),
            level: 3.0,
            members,
            ally_id: 0.0,
            dissolving_expiry_time: 0.0,
        };
        let c14 = mk(1.0, 14.0);
        let c15 = mk(1.0, 15.0);
        let t14 = mk(2.0, 14.0);
        let t15 = mk(2.0, 15.0);

        assert_eq!(
            c4_war_declaration(Some(&c14), Some(&t15), 0.0, false, true),
            Some("clan_members")
        );
        assert_eq!(
            c4_war_declaration(Some(&c15), Some(&t14), 0.0, false, true),
            Some("clan_members")
        );
        assert_eq!(
            c4_war_declaration(Some(&c15), Some(&t14), 0.0, true, true),
            None
        );
        assert_eq!(
            c4_war_declaration(Some(&c14), Some(&t15), 0.0, true, true),
            Some("clan_members")
        );
        assert_eq!(
            c4_war_declaration(Some(&c14), Some(&t14), 0.0, false, false),
            None
        );
    }

    #[test]
    fn war_declaration_with_privilege_gates_before_other_checks() {
        let mk = |id: f64, members: f64| WarClanRef {
            id: Some(id),
            level: 3.0,
            members,
            ally_id: 0.0,
            dissolving_expiry_time: 0.0,
        };
        let c14 = mk(1.0, 14.0);
        let c15 = mk(1.0, 15.0);
        let t15 = mk(2.0, 15.0);

        assert_eq!(
            war_declaration_with_privilege(false, None, None, 0.0, false, false),
            Some("no_privilege")
        );
        assert_eq!(
            war_declaration_with_privilege(true, Some(&c15), Some(&t15), 0.0, false, false),
            None
        );
        assert_eq!(
            war_declaration_with_privilege(true, Some(&c14), Some(&t15), 0.0, false, false),
            Some("clan_members")
        );
        assert_eq!(
            c4_war_declaration_with_privilege(false, None, None, 0.0, false, true),
            Some("no_privilege")
        );
        assert_eq!(
            c4_war_declaration_with_privilege(true, Some(&c14), Some(&t15), 0.0, false, true),
            Some("clan_members")
        );
        assert_eq!(
            c4_war_declaration_with_privilege(true, Some(&c15), Some(&t15), 0.0, false, true),
            None
        );
    }

    #[test]
    fn clan_war_expired_matches_c4_timeout_boundary() {
        let start = 1_700_000_000_000_i64;
        let timeout = C4_WAR_TIMEOUT_MS;
        assert!(!clan_war_expired(false, start, start + timeout as i64, timeout));
        assert!(!clan_war_expired(true, start, start + timeout as i64 - 1, timeout));
        assert!(clan_war_expired(true, start, start + timeout as i64, timeout));
        assert!(clan_war_expired(true, start, start + timeout as i64 + 1, timeout));
        assert!(!clan_war_expired(true, start, start - 1, timeout));
        assert!(!clan_war_expired(true, start, i64::MAX, u64::MAX));
    }

    #[test]
    fn sp_rounding_constants_and_modes_match_c4() {
        assert_eq!(ALLIANCE_SP_ROUNDING, SpRounding::Floor);
        assert_eq!(AMBITION_SP_ROUNDING, SpRounding::Floor);
        assert_eq!(ALLIANCE_SP_ROUNDING.as_str(), "floor");
        assert_eq!(SpRounding::Round.as_str(), "round");
        assert_eq!(CLAN_QUEST_EXP_REWARD, 0);
        // Positive and negative controls on fractional SP scaling.
        assert_eq!(SpRounding::Floor.apply(1.5), Some(1));
        assert_eq!(SpRounding::Round.apply(1.5), Some(2));
        assert_eq!(SpRounding::Round.apply(f64::from_bits(0.5_f64.to_bits() - 1)), Some(0));
        assert_eq!(SpRounding::Round.apply(-0.5), Some(0));
        assert_eq!(SpRounding::Round.apply(-1.5), Some(-1));
        assert_eq!(SpRounding::Floor.apply(f64::NAN), None);
        assert_eq!(SpRounding::Round.apply(f64::INFINITY), None);
        assert_eq!(SpRounding::Round.apply(f64::NEG_INFINITY), None);
        assert_eq!(SpRounding::Round.apply(1e20), None);
        assert_eq!(ALLIANCE_SP_ROUNDING.apply(ALLIANCE_SP_REWARD as f64 * 0.00001), Some(1));
        assert_eq!(AMBITION_SP_ROUNDING.apply(AMBITION_SP_REWARD as f64 * 0.000006), Some(1));
    }
}
