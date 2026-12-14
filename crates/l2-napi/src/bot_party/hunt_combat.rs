#![forbid(unsafe_code)]
//! Thin, `worker_threads`-safe Node-API bindings for `l2_bot_party_core::hunt_combat`.

use l2_bot_party_core::hunt_combat::{
    self, CycleRowIn, EffRowIn, HuntCycleModel, KitNumbers, KitSurface, MinionGroupSpec,
    PowerRatioInput, PullPack, PullRecord, TargetRole, TargetScoreInput,
};
use napi::bindgen_prelude::{Float64Array, Result};
use napi_derive::napi;
use std::collections::HashMap;

#[inline]
fn f64_key(v: f64) -> u64 {
    if v.is_nan() {
        f64::NAN.to_bits()
    } else if v == 0.0 {
        0.0_f64.to_bits()
    } else {
        v.to_bits()
    }
}

// ============================================================================
// 1. BotTargetScorer
// ============================================================================

#[napi(object)]
pub struct JsTargetScoreOut {
    pub eligible: bool,
    pub score: f64,
    pub reason: String,
    pub reasons: Vec<String>,
    pub has_metrics: bool,
    pub level_gap: f64,
    pub distance: f64,
    pub vertical_gap: f64,
    pub power_ratio: Option<f64>,
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_target_scorer_power_ratio(
    role_code: u32,
    bot_p_atk: f64,
    bot_m_atk: f64,
    bot_p_def: f64,
    bot_max_hp: f64,
    npc_p_atk: f64,
    npc_p_def: f64,
    npc_m_def: f64,
    npc_max_hp: f64,
    bot_offense_ratio: f64,
) -> Option<f64> {
    hunt_combat::target_power_ratio(&PowerRatioInput {
        role: TargetRole::from_code(role_code),
        bot_p_atk,
        bot_m_atk,
        bot_p_def,
        bot_max_hp,
        npc_p_atk,
        npc_p_def,
        npc_m_def,
        npc_max_hp,
        bot_offense_ratio,
    })
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_target_scorer_score(
    flags: u32,
    target_matchup_reason: Option<String>,
    target_matchup_penalty: f64,
    target_matchup_efficiency: f64,
    target_matchup_survival_ratio: f64,
    bot_level: f64,
    npc_level: f64,
    distance: f64,
    vertical_gap: f64,
    min_level_gap: f64,
    spot_match: i32,
    social_allies: f64,
    direct_path: i32,
    role_code: u32,
    bot_p_atk: f64,
    bot_m_atk: f64,
    bot_p_def: f64,
    bot_max_hp: f64,
    npc_p_atk: f64,
    npc_p_def: f64,
    npc_m_def: f64,
    npc_max_hp: f64,
    bot_offense_ratio: f64,
) -> JsTargetScoreOut {
    let out = hunt_combat::target_score(&TargetScoreInput {
        dead: (flags & 1) != 0,
        attackable: (flags & 2) != 0,
        raid_entity: (flags & 4) != 0,
        retry_cooldown: (flags & 8) != 0,
        incoming_threat: (flags & 16) != 0,
        has_target_matchup: (flags & 32) != 0,
        target_matchup_eligible: (flags & 64) != 0,
        target_matchup_reason: target_matchup_reason.as_deref(),
        target_matchup_penalty,
        target_matchup_efficiency,
        target_matchup_survival_ratio,
        bot_level,
        npc_level,
        distance,
        vertical_gap,
        allow_trivial_targets: (flags & 128) != 0,
        min_level_gap,
        solo: (flags & 256) != 0,
        power: PowerRatioInput {
            role: TargetRole::from_code(role_code),
            bot_p_atk,
            bot_m_atk,
            bot_p_def,
            bot_max_hp,
            npc_p_atk,
            npc_p_def,
            npc_m_def,
            npc_max_hp,
            bot_offense_ratio,
        },
        spot_match,
        claimed: (flags & 512) != 0,
        social_allies,
        direct_path,
    });
    JsTargetScoreOut {
        eligible: out.eligible,
        score: out.score,
        reason: out.reason,
        reasons: out.reasons,
        has_metrics: out.has_metrics,
        level_gap: out.level_gap,
        distance: out.distance,
        vertical_gap: out.vertical_gap,
        power_ratio: out.power_ratio,
    }
}

#[napi]
pub fn bot_target_scorer_rank_indices(eligibles: Vec<bool>, scores: Float64Array) -> Vec<u32> {
    hunt_combat::target_rank_indices(&eligibles, scores.as_ref())
}

// ============================================================================
// 2. BotPullEstimate
// ============================================================================

#[napi(object)]
pub struct JsPullRecordIn {
    pub id_key: Option<String>,
    pub leader_key: Option<String>,
    pub group_key: Option<String>,
    pub self_id: f64,
    pub clan: String,
    pub help_radius: f64,
    pub hostile: bool,
    pub minion: bool,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub aggro_range: f64,
}

impl From<JsPullRecordIn> for PullRecord {
    fn from(r: JsPullRecordIn) -> Self {
        PullRecord {
            id_key: r.id_key,
            leader_key: r.leader_key,
            group_key: r.group_key,
            self_id: r.self_id,
            clan: r.clan,
            help_radius: r.help_radius,
            hostile: r.hostile,
            minion: r.minion,
            x: r.x,
            y: r.y,
            z: r.z,
            aggro_range: r.aggro_range,
        }
    }
}

#[napi]
pub fn bot_pull_est_pull_size(
    target: JsPullRecordIn,
    neighbours: Vec<JsPullRecordIn>,
    skip_index: Option<u32>,
    assist_z: f64,
    aggro_z: f64,
    minions: f64,
) -> f64 {
    let t: PullRecord = target.into();
    let n: Vec<PullRecord> = neighbours.into_iter().map(Into::into).collect();
    hunt_combat::pull_size(
        &t,
        &n,
        skip_index.map(|i| i as usize),
        assist_z,
        aggro_z,
        minions,
    )
}

#[napi]
pub fn bot_pull_est_live_minions(
    target_id_key: Option<String>,
    target_group_key: Option<String>,
    records: Vec<JsPullRecordIn>,
) -> u32 {
    let r: Vec<PullRecord> = records.into_iter().map(Into::into).collect();
    hunt_combat::live_minions(target_id_key.as_deref(), target_group_key.as_deref(), &r)
}

#[napi]
pub struct BotPullEstPack {
    inner: PullPack,
}

#[napi]
impl BotPullEstPack {
    #[napi(constructor)]
    pub fn new(records: Vec<JsPullRecordIn>, assist_z: f64, aggro_z: f64) -> Self {
        let core_records: Vec<PullRecord> = records.into_iter().map(Into::into).collect();
        Self {
            inner: PullPack::new(core_records, assist_z, aggro_z),
        }
    }

    #[napi(getter)]
    pub fn reach(&self) -> f64 {
        self.inner.reach
    }

    #[napi]
    pub fn cells_count(&self) -> u32 {
        self.inner.cells_count() as u32
    }

    #[napi]
    pub fn pack_pull(&self, target: JsPullRecordIn) -> f64 {
        let t: PullRecord = target.into();
        self.inner.pack_pull(&t)
    }
}

#[napi(object)]
pub struct JsMinionGroupIn {
    pub minion_id: f64,
    pub min: f64,
    pub max: f64,
}

#[napi(object)]
pub struct JsBossGroupsIn {
    pub boss_id: f64,
    pub groups: Vec<JsMinionGroupIn>,
}

#[napi(object)]
pub struct JsMinionJoinerOut {
    pub npc_id: f64,
    pub joiners: f64,
}

#[napi]
pub fn bot_pull_est_minion_joiners(entries: Vec<JsBossGroupsIn>) -> Vec<JsMinionJoinerOut> {
    let core_entries: Vec<(f64, Vec<MinionGroupSpec>)> = entries
        .into_iter()
        .map(|e| {
            (
                e.boss_id,
                e.groups
                    .into_iter()
                    .map(|g| MinionGroupSpec {
                        minion_id: g.minion_id,
                        min: g.min,
                        max: g.max,
                    })
                    .collect(),
            )
        })
        .collect();
    hunt_combat::minion_joiners(&core_entries)
        .into_iter()
        .map(|(npc_id, joiners)| JsMinionJoinerOut { npc_id, joiners })
        .collect()
}

#[napi(object)]
pub struct JsAnnotatedEntryOut {
    pub entry_index: u32,
    pub pulls: Vec<Vec<f64>>,
    pub pull: f64,
}

#[napi]
pub fn bot_pull_est_annotate_spot(
    records: Vec<JsPullRecordIn>,
    entry_self_ids: Float64Array,
    assist_z: f64,
    aggro_z: f64,
    joiner_ids: Float64Array,
    joiner_counts: Float64Array,
) -> Vec<JsAnnotatedEntryOut> {
    let core_records: Vec<PullRecord> = records.into_iter().map(Into::into).collect();
    let jids = joiner_ids.as_ref();
    let jcnts = joiner_counts.as_ref();
    let mut joiners = HashMap::with_capacity(jids.len().min(jcnts.len()));
    for i in 0..jids.len().min(jcnts.len()) {
        joiners.insert(f64_key(jids[i]), jcnts[i]);
    }
    hunt_combat::annotate_spot(
        &core_records,
        entry_self_ids.as_ref(),
        assist_z,
        aggro_z,
        &joiners,
    )
    .into_iter()
    .map(|e| JsAnnotatedEntryOut {
        entry_index: e.entry_index,
        pulls: e.pulls.into_iter().map(|(s, p)| vec![s, p]).collect(),
        pull: e.pull,
    })
    .collect()
}

#[napi]
pub fn bot_pull_est_pack_factor(k: f64, area_share: f64) -> f64 {
    hunt_combat::pack_factor(k, area_share)
}

#[napi]
pub fn bot_pull_est_pack_of(pack: f64, pull: f64) -> f64 {
    hunt_combat::pack_of(pack, pull)
}

#[napi]
pub fn bot_pull_est_pulls_of_mean(mean: f64) -> Vec<Vec<f64>> {
    hunt_combat::pulls_of_mean(mean)
        .into_iter()
        .map(|(s, p)| vec![s, p])
        .collect()
}

#[napi]
pub fn bot_pull_est_roll_pulls(sizes: Float64Array, shares: Float64Array, needle_unit: f64) -> f64 {
    let sz = sizes.as_ref();
    let sh = shares.as_ref();
    let pairs: Vec<(f64, f64)> = sz.iter().copied().zip(sh.iter().copied()).collect();
    hunt_combat::roll_pulls(&pairs, needle_unit)
}

// ============================================================================
// 3. BotHuntEfficiency
// ============================================================================

#[napi]
pub fn bot_hunt_eff_situation_of(
    mode: Option<String>,
    has_party_id: bool,
    route_mode: Option<String>,
    activity: Option<String>,
) -> String {
    hunt_combat::situation_of(
        mode.as_deref(),
        has_party_id,
        route_mode.as_deref(),
        activity.as_deref(),
    )
    .to_string()
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_hunt_eff_signature(
    class_id: String,
    level: f64,
    situation: String,
    rate_exp: f64,
    rate_adena: f64,
    rate_drop: f64,
    rate_spoil: f64,
    mut equipped: Vec<String>,
) -> String {
    hunt_combat::efficiency_signature(
        &class_id,
        level,
        &situation,
        rate_exp,
        rate_adena,
        rate_drop,
        rate_spoil,
        &mut equipped,
    )
}

#[napi]
pub fn bot_hunt_eff_loot_value(amounts: Float64Array, unit_prices: Float64Array) -> f64 {
    hunt_combat::loot_value(amounts.as_ref(), unit_prices.as_ref())
}

#[napi]
pub fn bot_hunt_eff_net_income(
    adena: f64,
    loot: f64,
    shots: f64,
    potions: f64,
    cost_shots: f64,
    cost_potions: f64,
) -> f64 {
    hunt_combat::net_income(adena, loot, shots, potions, cost_shots, cost_potions)
}

#[napi]
pub fn bot_hunt_eff_consumed_cost(
    before: Float64Array,
    after: Float64Array,
    prices: Float64Array,
) -> f64 {
    hunt_combat::consumed_cost(before.as_ref(), after.as_ref(), prices.as_ref())
}

#[napi(object)]
pub struct JsEffRowIn {
    pub spot_id: String,
    pub signature: String,
    pub at: f64,
    pub samples: f64,
    pub exp: f64,
    pub cycle_ms: f64,
    pub adena: f64,
    pub loot: f64,
    pub costs: f64,
    pub kills: f64,
    pub party_roster_is_null: bool,
    pub party_roster: Option<String>,
}

fn encode_roster_opt(is_null: bool, roster: Option<String>) -> Option<String> {
    if is_null {
        Some("\0null".to_string())
    } else {
        roster.map(|s| format!("s:{s}"))
    }
}

fn decode_eff_rows(rows: Vec<JsEffRowIn>) -> Vec<EffRowIn> {
    rows.into_iter()
        .map(|r| EffRowIn {
            spot_id: r.spot_id,
            signature: r.signature,
            at: r.at,
            samples: r.samples,
            exp: r.exp,
            cycle_ms: r.cycle_ms,
            adena: r.adena,
            loot: r.loot,
            costs: r.costs,
            kills: r.kills,
            party_roster: encode_roster_opt(r.party_roster_is_null, r.party_roster),
        })
        .collect()
}

#[napi(object)]
pub struct JsEffRowOut {
    pub spot_id: String,
    pub signature: String,
    pub at: f64,
    pub samples: u32,
    pub exp: f64,
    pub cycle_ms: f64,
    pub adena: f64,
    pub loot: f64,
    pub costs: f64,
    pub kills: f64,
    pub party_roster_is_null: bool,
    pub party_roster: Option<String>,
    pub source: String,
}

#[napi(object)]
pub struct JsRecordEffOut {
    pub next: Option<JsEffRowOut>,
    pub kept_indices: Vec<u32>,
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_hunt_eff_record(
    prior: Vec<JsEffRowIn>,
    key: String,
    opposite: String,
    spot_id: String,
    cycle_ms: f64,
    exp: f64,
    adena: f64,
    loot: f64,
    costs: f64,
    kills: f64,
    party_roster_is_null: bool,
    party_roster: Option<String>,
    timestamp: f64,
) -> JsRecordEffOut {
    let core_prior = decode_eff_rows(prior);
    let encoded_roster = encode_roster_opt(party_roster_is_null, party_roster);
    let out = hunt_combat::record_efficiency(
        &core_prior,
        &key,
        &opposite,
        &spot_id,
        cycle_ms,
        exp,
        adena,
        loot,
        costs,
        kills,
        encoded_roster.as_deref(),
        timestamp,
    );
    JsRecordEffOut {
        next: out.next.map(|n| {
            let (is_null, raw_roster) = match n.party_roster {
                Some(ref s) if s == "\0null" => (true, None),
                Some(s) => (false, Some(s.strip_prefix("s:").unwrap_or(&s).to_string())),
                None => (false, None),
            };
            JsEffRowOut {
                spot_id: n.spot_id,
                signature: n.signature,
                at: n.at,
                samples: n.samples,
                exp: n.exp,
                cycle_ms: n.cycle_ms,
                adena: n.adena,
                loot: n.loot,
                costs: n.costs,
                kills: n.kills,
                party_roster_is_null: is_null,
                party_roster: raw_roster,
                source: n.source.to_string(),
            }
        }),
        kept_indices: out.kept_indices,
    }
}

#[napi(object)]
pub struct JsHuntClockOut {
    pub at: f64,
    pub cycle_ms: f64,
    pub on_spot: f64,
    pub total: f64,
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_hunt_eff_next_clock(
    clock_at: f64,
    clock_cycle_ms: f64,
    clock_on_spot: f64,
    clock_total: f64,
    hot_at: f64,
    timestamp: f64,
    cycle_ms: f64,
    started_at: f64,
) -> JsHuntClockOut {
    let c = hunt_combat::next_clock(
        clock_at,
        clock_cycle_ms,
        clock_on_spot,
        clock_total,
        hot_at,
        timestamp,
        cycle_ms,
        started_at,
    );
    JsHuntClockOut {
        at: c.at,
        cycle_ms: c.cycle_ms,
        on_spot: c.on_spot,
        total: c.total,
    }
}

#[napi]
pub fn bot_hunt_eff_on_spot_share(clock_on_spot: f64, clock_total: f64) -> f64 {
    hunt_combat::on_spot_share(clock_on_spot, clock_total)
}

#[napi(object)]
pub struct JsStayOut {
    pub spot_id: Option<String>,
    pub kills: f64,
    pub net: f64,
    pub ms: f64,
    pub judged: bool,
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_hunt_eff_stay_of(
    in_party: bool,
    round_spot_id: Option<String>,
    round_kills: f64,
    round_adena: f64,
    round_loot: f64,
    round_costs: f64,
    round_cycle_ms: f64,
    prev_spot_id: Option<String>,
    prev_kills: f64,
    prev_net: f64,
    prev_ms: f64,
    prev_judged: bool,
    has_prev_stay: bool,
) -> Option<JsStayOut> {
    hunt_combat::stay_of(
        in_party,
        round_spot_id.as_deref(),
        round_kills,
        round_adena,
        round_loot,
        round_costs,
        round_cycle_ms,
        prev_spot_id.as_deref(),
        prev_kills,
        prev_net,
        prev_ms,
        prev_judged,
        has_prev_stay,
    )
    .map(|s| JsStayOut {
        spot_id: s.spot_id,
        kills: s.kills,
        net: s.net,
        ms: s.ms,
        judged: s.judged,
    })
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_hunt_eff_disappoints(
    has_stay: bool,
    stay_judged: bool,
    stay_kills: f64,
    stay_ms: f64,
    stay_net: f64,
    stay_spot_id: Option<String>,
    earning_spot_id: Option<String>,
    earning_expected: f64,
) -> bool {
    hunt_combat::disappoints(
        has_stay,
        stay_judged,
        stay_kills,
        stay_ms,
        stay_net,
        stay_spot_id.as_deref(),
        earning_spot_id.as_deref(),
        earning_expected,
    )
}

#[napi]
pub fn bot_hunt_eff_buff_purchase_cost(
    purchase_at: f64,
    purchase_price: f64,
    clock_at: f64,
    timestamp: f64,
) -> f64 {
    hunt_combat::buff_purchase_cost(purchase_at, purchase_price, clock_at, timestamp)
}

#[napi]
pub fn bot_hunt_eff_sampled_rows(rows: Vec<JsEffRowIn>, key: String, timestamp: f64) -> Vec<u32> {
    let core = decode_eff_rows(rows);
    hunt_combat::sampled_rows_indices(&core, &key, timestamp)
}

#[napi(object)]
pub struct JsEffScoreOut {
    pub spot_id: String,
    pub score: f64,
}

#[napi]
pub fn bot_hunt_eff_scores(
    rows: Vec<JsEffRowIn>,
    key: String,
    timestamp: f64,
) -> Vec<JsEffScoreOut> {
    let core = decode_eff_rows(rows);
    hunt_combat::efficiency_scores(&core, &key, timestamp)
        .into_iter()
        .map(|(spot_id, score)| JsEffScoreOut { spot_id, score })
        .collect()
}

#[napi(object)]
pub struct JsBestIncomeOut {
    pub spot_id: String,
    pub per_hour: f64,
    pub per_kill: f64,
    pub exp_per_hour: f64,
    pub money_per_hour: f64,
}

#[napi]
pub fn bot_hunt_eff_best_income(rows: Vec<JsEffRowIn>, share: f64) -> Option<JsBestIncomeOut> {
    let core = decode_eff_rows(rows);
    hunt_combat::best_income(&core, share).map(|b| JsBestIncomeOut {
        spot_id: b.spot_id,
        per_hour: b.per_hour,
        per_kill: b.per_kill,
        exp_per_hour: b.exp_per_hour,
        money_per_hour: b.money_per_hour,
    })
}

// ============================================================================
// 4. HuntCycle
// ============================================================================

#[napi(object)]
pub struct JsKitNumbersIn {
    pub p_atk: f64,
    pub atk_spd: f64,
    pub accur: f64,
    pub critical: f64,
    pub m_atk: f64,
    pub cast_spd: f64,
    pub p_def: f64,
    pub m_def: f64,
    pub evasion: f64,
    pub max_hp: f64,
    pub bow_atk_ms: f64,
}

impl From<JsKitNumbersIn> for KitNumbers {
    fn from(k: JsKitNumbersIn) -> Self {
        KitNumbers {
            p_atk: k.p_atk,
            atk_spd: k.atk_spd,
            accur: k.accur,
            critical: k.critical,
            m_atk: k.m_atk,
            cast_spd: k.cast_spd,
            p_def: k.p_def,
            m_def: k.m_def,
            evasion: k.evasion,
            max_hp: k.max_hp,
            bow_atk_ms: k.bow_atk_ms,
        }
    }
}

#[napi]
pub fn bot_hunt_cycle_kit_features(
    numbers: JsKitNumbersIn,
    ref_numbers: JsKitNumbersIn,
    mob_accur: f64,
    mob_evasion: f64,
    magic: bool,
) -> Vec<f64> {
    let n: KitNumbers = numbers.into();
    let r: KitNumbers = ref_numbers.into();
    hunt_combat::kit_features(&n, &r, mob_accur, mob_evasion, magic).to_vec()
}

#[napi]
pub fn bot_hunt_cycle_weigh_features(features: Float64Array, spell_share: f64) -> Vec<f64> {
    hunt_combat::weigh_features(features.as_ref(), spell_share).to_vec()
}

#[napi(object)]
pub struct JsCycleRowIn {
    pub spot_id: String,
    pub fight: f64,
    pub rest: f64,
    pub taken: f64,
    pub spell_taken: f64,
    pub hp_lost: f64,
    pub mp_lost: f64,
    pub potions: f64,
    pub deaths: f64,
    pub kph: f64,
    pub cap: f64,
    pub pull: f64,
    pub money: f64,
    pub shots: f64,
    pub mob_accur: f64,
    pub mob_evasion: f64,
}

#[napi(object)]
pub struct JsKitSurfaceIn {
    pub fight: Option<Vec<f64>>,
    pub taken: Option<Vec<f64>>,
}

#[napi(object)]
pub struct JsHuntHourOut {
    pub fight: f64,
    pub rest: f64,
    pub share: f64,
    pub taken_share: f64,
    pub deaths: f64,
    pub own: f64,
    pub kills: f64,
    pub income: f64,
}

fn to_arr4(v: Vec<f64>) -> [f64; 4] {
    [
        v.first().copied().unwrap_or(0.0),
        v.get(1).copied().unwrap_or(0.0),
        v.get(2).copied().unwrap_or(0.0),
        v.get(3).copied().unwrap_or(0.0),
    ]
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn scalars_to_kit(
    p_atk: f64,
    atk_spd: f64,
    accur: f64,
    critical: f64,
    m_atk: f64,
    cast_spd: f64,
    p_def: f64,
    m_def: f64,
    evasion: f64,
    max_hp: f64,
    bow_atk_ms: f64,
) -> KitNumbers {
    KitNumbers {
        p_atk,
        atk_spd,
        accur,
        critical,
        m_atk,
        cast_spd,
        p_def,
        m_def,
        evasion,
        max_hp,
        bow_atk_ms,
    }
}

#[napi]
pub struct BotHuntCycleModel {
    inner: HuntCycleModel,
}

#[napi]
impl BotHuntCycleModel {
    #[allow(clippy::too_many_arguments)]
    #[napi(constructor)]
    pub fn new(
        rows: Vec<JsCycleRowIn>,
        ref_numbers: JsKitNumbersIn,
        ref_regen_hp: f64,
        ref_regen_mp: f64,
        surface: Option<JsKitSurfaceIn>,
        magic: bool,
        require_mana: bool,
        may_cast: bool,
        hour_adena: f64,
        death_adena: f64,
        costs_shots: f64,
        costs_potions: f64,
    ) -> Self {
        let core_rows: Vec<CycleRowIn> = rows
            .into_iter()
            .map(|r| CycleRowIn {
                spot_id: r.spot_id,
                fight: r.fight,
                rest: r.rest,
                taken: r.taken,
                spell_taken: r.spell_taken,
                hp_lost: r.hp_lost,
                mp_lost: r.mp_lost,
                potions: r.potions,
                deaths: r.deaths,
                kph: r.kph,
                cap: r.cap,
                pull: r.pull,
                money: r.money,
                shots: r.shots,
                mob_accur: r.mob_accur,
                mob_evasion: r.mob_evasion,
            })
            .collect();
        let core_surface = surface.map(|s| KitSurface {
            fight: s.fight.map(to_arr4),
            taken: s.taken.map(to_arr4),
        });
        Self {
            inner: HuntCycleModel::new(
                core_rows,
                ref_numbers.into(),
                ref_regen_hp,
                ref_regen_mp,
                core_surface,
                magic,
                require_mana,
                may_cast,
                hour_adena,
                death_adena,
                costs_shots,
                costs_potions,
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[napi]
    pub fn hour_at(
        &self,
        p_atk: f64,
        atk_spd: f64,
        accur: f64,
        critical: f64,
        m_atk: f64,
        cast_spd: f64,
        p_def: f64,
        m_def: f64,
        evasion: f64,
        max_hp: f64,
        bow_atk_ms: f64,
        regen_hp: f64,
        regen_mp: f64,
        index: u32,
        spells: bool,
        potion_heal: f64,
        potion_cost: bool,
    ) -> Result<JsHuntHourOut> {
        let n = scalars_to_kit(
            p_atk, atk_spd, accur, critical, m_atk, cast_spd, p_def, m_def, evasion, max_hp,
            bow_atk_ms,
        );
        let out = self
            .inner
            .hour_at(
                &n,
                regen_hp,
                regen_mp,
                index as usize,
                spells,
                potion_heal,
                potion_cost,
            )
            .ok_or_else(|| {
                napi::Error::new(napi::Status::InvalidArg, "hourAt index out of bounds")
            })?;
        Ok(JsHuntHourOut {
            fight: out.fight,
            rest: out.rest,
            share: out.share,
            taken_share: out.taken_share,
            deaths: out.deaths,
            own: out.own,
            kills: out.kills,
            income: out.income,
        })
    }

    #[allow(clippy::too_many_arguments)]
    #[napi]
    pub fn income(
        &self,
        p_atk: f64,
        atk_spd: f64,
        accur: f64,
        critical: f64,
        m_atk: f64,
        cast_spd: f64,
        p_def: f64,
        m_def: f64,
        evasion: f64,
        max_hp: f64,
        bow_atk_ms: f64,
        regen_hp: f64,
        regen_mp: f64,
        spells: bool,
        potion_heal: f64,
        potion_cost: bool,
    ) -> f64 {
        let n = scalars_to_kit(
            p_atk, atk_spd, accur, critical, m_atk, cast_spd, p_def, m_def, evasion, max_hp,
            bow_atk_ms,
        );
        self.inner
            .income(&n, regen_hp, regen_mp, spells, potion_heal, potion_cost)
    }

    #[allow(clippy::too_many_arguments)]
    #[napi]
    pub fn gain_from_baseline(
        &self,
        before_hits: f64,
        before_spells: f64,
        p_atk: f64,
        atk_spd: f64,
        accur: f64,
        critical: f64,
        m_atk: f64,
        cast_spd: f64,
        p_def: f64,
        m_def: f64,
        evasion: f64,
        max_hp: f64,
        bow_atk_ms: f64,
        regen_hp: f64,
        regen_mp: f64,
    ) -> f64 {
        let n = scalars_to_kit(
            p_atk, atk_spd, accur, critical, m_atk, cast_spd, p_def, m_def, evasion, max_hp,
            bow_atk_ms,
        );
        self.inner
            .gain_from_baseline(before_hits, before_spells, &n, regen_hp, regen_mp)
    }

    #[allow(clippy::too_many_arguments)]
    #[napi]
    pub fn potion_gain(
        &self,
        p_atk: f64,
        atk_spd: f64,
        accur: f64,
        critical: f64,
        m_atk: f64,
        cast_spd: f64,
        p_def: f64,
        m_def: f64,
        evasion: f64,
        max_hp: f64,
        bow_atk_ms: f64,
        regen_hp: f64,
        regen_mp: f64,
        heal: f64,
    ) -> f64 {
        let n = scalars_to_kit(
            p_atk, atk_spd, accur, critical, m_atk, cast_spd, p_def, m_def, evasion, max_hp,
            bow_atk_ms,
        );
        self.inner.potion_gain(&n, regen_hp, regen_mp, heal)
    }

    #[allow(clippy::too_many_arguments)]
    #[napi]
    pub fn kept_from_baseline(
        &self,
        was: f64,
        p_atk: f64,
        atk_spd: f64,
        accur: f64,
        critical: f64,
        m_atk: f64,
        cast_spd: f64,
        p_def: f64,
        m_def: f64,
        evasion: f64,
        max_hp: f64,
        bow_atk_ms: f64,
        regen_hp: f64,
        regen_mp: f64,
    ) -> f64 {
        let n = scalars_to_kit(
            p_atk, atk_spd, accur, critical, m_atk, cast_spd, p_def, m_def, evasion, max_hp,
            bow_atk_ms,
        );
        self.inner.kept_from_baseline(was, &n, regen_hp, regen_mp)
    }
}
