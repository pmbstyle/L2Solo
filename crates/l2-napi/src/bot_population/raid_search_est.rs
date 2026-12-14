//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_population_core::raid_search_est`.

use l2_bot_population_core::raid_search_est::{
    party_risk_hot_inputs, party_risk_record_inputs, party_risk_roster_key, raid_cov_choose,
    raid_cov_combination, raid_cov_step, raid_heal_capacity, raid_heal_efficiency,
    raid_prio_buff_benefit, raid_prio_damage_score, raid_prio_damage_window,
    raid_prio_healer_score, raid_prio_tank_score, raid_prio_target_score, HealSpellInput,
    HealerInput, HealerSkillInput, NpcCombatRow,
};
use napi::bindgen_prelude::BigInt;
use napi_derive::napi;

// ---------------------------------------------------------------------------
// 1. RaidRosterPriority
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsDamageWindowOut {
    pub cycle: f64,
    pub required: f64,
    pub missing: f64,
}

#[napi(object)]
pub struct JsNpcCombatRowIn {
    pub max_hp: Option<f64>,
    pub p_def: Option<f64>,
    pub p_atk: Option<f64>,
    pub atk_spd: Option<f64>,
    pub count: Option<f64>,
}

#[napi]
pub fn bot_pop_raid_prio_tank_score(armor: f64, max_hp: f64) -> f64 {
    raid_prio_tank_score(armor, max_hp)
}

#[napi]
pub fn bot_pop_raid_prio_damage_window(
    speed: f64,
    is_bow: bool,
    reuse_delay: f64,
    stock: f64,
    per_action: f64,
) -> JsDamageWindowOut {
    let w = raid_prio_damage_window(speed, is_bow, reuse_delay, stock, per_action);
    JsDamageWindowOut {
        cycle: w.cycle,
        required: w.required,
        missing: w.missing,
    }
}

#[napi]
pub fn bot_pop_raid_prio_damage_score(
    attack: f64,
    cycle: f64,
    stock: f64,
    purchasable: f64,
    per_action: f64,
) -> f64 {
    raid_prio_damage_score(attack, cycle, stock, purchasable, per_action)
}

#[napi]
pub fn bot_pop_raid_prio_buff_benefit(
    p_atk_mul: f64,
    p_def_mul: f64,
    max_hp_mul: f64,
    p_atk_spd_mul: f64,
    p_crit_damage_mul: f64,
    p_crit_rate_mul: f64,
    p_crit_rate_add: f64,
) -> f64 {
    raid_prio_buff_benefit(
        p_atk_mul,
        p_def_mul,
        max_hp_mul,
        p_atk_spd_mul,
        p_crit_damage_mul,
        p_crit_rate_mul,
        p_crit_rate_add,
    )
}

#[napi]
pub fn bot_pop_raid_prio_healer_score(efficiency: f64, max_mp: f64) -> f64 {
    raid_prio_healer_score(efficiency, max_mp)
}

#[napi]
pub fn bot_pop_raid_prio_target_score(
    boss: JsNpcCombatRowIn,
    guards: Vec<JsNpcCombatRowIn>,
) -> f64 {
    let to_row = |r: JsNpcCombatRowIn| NpcCombatRow {
        max_hp: r.max_hp.unwrap_or(0.0),
        p_def: r.p_def.unwrap_or(0.0),
        p_atk: r.p_atk.unwrap_or(0.0),
        atk_spd: r.atk_spd.unwrap_or(0.0),
        count: r.count.unwrap_or(1.0),
    };
    let boss_row = to_row(boss);
    let guard_rows: Vec<NpcCombatRow> = guards.into_iter().map(to_row).collect();
    raid_prio_target_score(&boss_row, &guard_rows)
}

// ---------------------------------------------------------------------------
// 2. PartySpotRiskPolicy
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsPartyRecordInputsOut {
    pub fights: f64,
    pub deaths: f64,
    pub step_count: f64,
    pub should_record: bool,
}

#[napi(object)]
pub struct JsPartyHotInputsOut {
    pub fights: f64,
    pub wins: f64,
    pub deaths: f64,
    pub total_deaths: f64,
    pub total_fights: f64,
}

#[napi]
pub fn bot_pop_party_risk_roster_key(member_ids: Vec<f64>) -> String {
    party_risk_roster_key(&member_ids)
}

#[napi]
pub fn bot_pop_party_risk_record_inputs(
    result_fights: f64,
    result_deaths: f64,
    party_deaths: f64,
    prev_step_count: f64,
) -> JsPartyRecordInputsOut {
    let out = party_risk_record_inputs(result_fights, result_deaths, party_deaths, prev_step_count);
    JsPartyRecordInputsOut {
        fights: out.fights,
        deaths: out.deaths,
        step_count: out.step_count,
        should_record: out.should_record,
    }
}

#[napi]
pub fn bot_pop_party_risk_hot_inputs(
    fights_raw: f64,
    wins_raw: f64,
    deaths_raw: f64,
    prev_deaths: f64,
    prev_fights: f64,
) -> Option<JsPartyHotInputsOut> {
    party_risk_hot_inputs(fights_raw, wins_raw, deaths_raw, prev_deaths, prev_fights).map(|out| {
        JsPartyHotInputsOut {
            fights: out.fights,
            wins: out.wins,
            deaths: out.deaths,
            total_deaths: out.total_deaths,
            total_fights: out.total_fights,
        }
    })
}

// ---------------------------------------------------------------------------
// 3. RaidHealingEstimate
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsHealSpellIn {
    pub self_id: Option<String>,
    pub mp: Option<f64>,
    pub is_hot: Option<bool>,
    pub is_heal_percent: Option<bool>,
    pub power: Option<f64>,
    pub max_hp: Option<f64>,
    pub has_hot: Option<bool>,
    pub hot_heal: Option<f64>,
    pub hot_count: Option<f64>,
    pub hot_interval_ms: Option<f64>,
    pub stack_family: Option<String>,
    pub effect: Option<String>,
}

#[napi(object)]
pub struct JsHealerSkillIn {
    pub spell: JsHealSpellIn,
    pub target: Option<String>,
    pub source_target: Option<String>,
    pub actor_hp_percent_at_most: Option<f64>,
    pub hit_time: Option<f64>,
    pub static_hit_time: Option<bool>,
    pub is_spell: Option<bool>,
    pub reuse_time: Option<f64>,
    pub static_reuse: Option<bool>,
    pub reuse_mul: Option<f64>,
    pub reuse_div: Option<f64>,
}

#[napi(object)]
pub struct JsHealerIn {
    pub same_char_id: Option<bool>,
    pub clan_id: Option<f64>,
    pub mp: Option<f64>,
    pub max_mp: Option<f64>,
    pub hp: Option<f64>,
    pub max_hp: Option<f64>,
    pub cast_spd: Option<f64>,
    pub atk_spd: Option<f64>,
    pub skills: Vec<JsHealerSkillIn>,
}

fn into_spell(s: JsHealSpellIn) -> HealSpellInput {
    HealSpellInput {
        self_id: s.self_id.unwrap_or_default(),
        mp: s.mp.unwrap_or(0.0),
        is_hot: s.is_hot.unwrap_or(false),
        is_heal_percent: s.is_heal_percent.unwrap_or(false),
        power: s.power.unwrap_or(f64::NAN),
        max_hp: s.max_hp.unwrap_or(0.0),
        has_hot: s.has_hot.unwrap_or(false),
        hot_heal: s.hot_heal.unwrap_or(0.0),
        hot_count: s.hot_count.unwrap_or(0.0),
        hot_interval_ms: s.hot_interval_ms.unwrap_or(0.0),
        stack_family: s.stack_family,
        effect: s.effect,
    }
}

#[napi]
pub fn bot_pop_raid_heal_efficiency(spell: JsHealSpellIn) -> f64 {
    raid_heal_efficiency(&into_spell(spell))
}

#[napi]
pub fn bot_pop_raid_heal_capacity(
    healers: Vec<JsHealerIn>,
    target_max_hp: f64,
    target_clan_id: f64,
    seconds: f64,
) -> f64 {
    let core_healers: Vec<HealerInput> = healers
        .into_iter()
        .map(|h| HealerInput {
            same_char_id: h.same_char_id.unwrap_or(false),
            clan_id: h.clan_id.unwrap_or(0.0),
            mp: h.mp.unwrap_or(0.0),
            max_mp: h.max_mp.unwrap_or(0.0),
            hp: h.hp.unwrap_or(f64::NAN),
            max_hp: h.max_hp.unwrap_or(f64::NAN),
            cast_spd: h.cast_spd.unwrap_or(f64::NAN),
            atk_spd: h.atk_spd.unwrap_or(f64::NAN),
            skills: h
                .skills
                .into_iter()
                .map(|sk| HealerSkillInput {
                    spell: into_spell(sk.spell),
                    target: sk.target.unwrap_or_default(),
                    source_target: sk.source_target.unwrap_or_default(),
                    actor_hp_percent_at_most: sk.actor_hp_percent_at_most,
                    hit_time: sk.hit_time.unwrap_or(1000.0),
                    static_hit_time: sk.static_hit_time.unwrap_or(false),
                    is_spell: sk.is_spell.unwrap_or(false),
                    reuse_time: sk.reuse_time.unwrap_or(0.0),
                    static_reuse: sk.static_reuse.unwrap_or(false),
                    reuse_mul: sk.reuse_mul.unwrap_or(1.0),
                    reuse_div: sk.reuse_div.unwrap_or(1.0),
                })
                .collect(),
        })
        .collect();
    raid_heal_capacity(&core_healers, target_max_hp, target_clan_id, seconds)
}

// ---------------------------------------------------------------------------
// 4. RaidRosterCoverage
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsCoverageStepOut {
    pub healer_indices: Vec<u32>,
    pub damage_indices: Vec<u32>,
    pub diagonal: BigInt,
    pub within: BigInt,
    pub turn: f64,
    pub sample: f64,
}

#[napi]
pub fn bot_pop_raid_cov_choose(n: f64, k: f64) -> BigInt {
    let n_i = if n.is_finite() { n.trunc() as i64 } else { 0 };
    let k_i = if k.is_finite() { k.trunc() as i64 } else { 0 };
    BigInt::from(raid_cov_choose(n_i, k_i))
}

#[napi]
pub fn bot_pop_raid_cov_combination(n: f64, k: f64, rank: BigInt) -> Vec<u32> {
    let n_i = if n.is_finite() { n.trunc() as i64 } else { 0 };
    let k_i = if k.is_finite() { k.trunc() as i64 } else { 0 };
    let (sign, rank_val, _) = rank.get_u128();
    let eff_rank = if sign { 0 } else { rank_val };
    raid_cov_combination(n_i, k_i, eff_rank)
}

#[napi]
pub fn bot_pop_raid_cov_step(
    diagonal: BigInt,
    within: BigInt,
    turn: f64,
    sample: f64,
    healers_len: u32,
    damage_len: u32,
) -> Option<JsCoverageStepOut> {
    let (d_sign, d_val, _) = diagonal.get_u128();
    let (w_sign, w_val, _) = within.get_u128();
    let turn_u = if turn.is_finite() && turn >= 0.0 {
        turn.trunc() as u64
    } else {
        0
    };
    let sample_u = if sample.is_finite() && sample >= 0.0 {
        sample.trunc() as u64
    } else {
        0
    };
    raid_cov_step(
        if d_sign { 0 } else { d_val },
        if w_sign { 0 } else { w_val },
        turn_u,
        sample_u,
        healers_len,
        damage_len,
    )
    .map(|out| JsCoverageStepOut {
        healer_indices: out.healer_indices,
        damage_indices: out.damage_indices,
        diagonal: BigInt::from(out.diagonal),
        within: BigInt::from(out.within),
        turn: out.turn as f64,
        sample: out.sample as f64,
    })
}
