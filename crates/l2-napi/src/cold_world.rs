//! Thin Node-API adapter for `l2-cold-world-core` (`NativeColdWorld`),
//! operating directly over process-shared `Arc<StaticWorldData>`.

use crate::world_data::NativeWorldData;
use l2_cold_world_core::hit_rules::{
    effect_land_chance, trait_resist_modifier, CombatView,
};
use l2_cold_world_core::mob_action::{
    action_mix, cold_mob_action, melee_only, mob_ai_type, mob_attack_ms, reach_of,
    ActionMixInput, ColdMobActionInput,
};
use l2_cold_world_core::npc_choice::{SelectedActionKind, TargetImpairments};
use l2_cold_world_core::rates::{deep_blue_rule, RateProfile};
use l2_cold_world_core::rewards::{
    expected_npc_reward, expected_spot_value, progression_for_fight, resolve_reward_ordinal,
    roll_cold_kills, roll_rewards_for_fight, roll_spoil_for_fight, ColdKillSpec, ColdSpoilerInput,
    ExpectedNpcReward, OverhitInput, RolledItemSnapshot, SpotExpectedEntry, SpotRewardInput,
};
use l2_cold_world_core::rng::{ColdRng, FastRng};
use l2_world_data::{
    NpcCombatSkill, StaticWorldData, CHOICE_AI_NONE, NO_REWARD_ORDINAL, NUM_VULNS,
};
use napi::bindgen_prelude::*;
use napi::{Env, JsFunction, JsObject};
use napi_derive::napi;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_SPOT_ENTRIES: usize = 4096;
const MAX_SPOT_NAMES: usize = 4096;
const MAX_KILLS_PER_CALL: usize = 16_384;
const MAX_EXPECTED_NPC_CACHE: usize = 16_384;
const RATES_F64_LEN: usize = 6;
const ACTION_MIX_PARAMS_LEN: usize = 34;
const ACTION_MIX_FLAGS_LEN: usize = 4;
const ACTION_MIX_OUT_LEN: usize = 8;
const MOB_ACTION_PARAMS_LEN: usize = 41;
const MOB_ACTION_FLAGS_LEN: usize = 5;
const CONTROL_LAND_PARAMS_LEN: usize = 10;
const CONTROL_LAND_FLAGS_LEN: usize = 2;

/// Thin adapter wrapping an optional JS `rng` callback so unit tests keep exact
/// draw-for-draw parity while production calls stay 100% inside Rust `FastRng`.
struct JsFnRng<'a> {
    func: &'a JsFunction,
    err: Option<Error>,
}

impl<'a> ColdRng for JsFnRng<'a> {
    #[inline]
    fn next_f64(&mut self) -> f64 {
        if self.err.is_some() {
            return 0.0;
        }
        match self
            .func
            .call_without_args(None)
            .and_then(|v| v.coerce_to_number())
            .and_then(|n| n.get_double())
        {
            Ok(val) => val,
            Err(e) => {
                self.err = Some(e);
                0.0
            }
        }
    }

    #[inline]
    fn aborted(&self) -> bool {
        self.err.is_some()
    }
}

#[napi(object)]
pub struct JsFightProgression {
    pub exact: bool,
    pub exp: f64,
    pub sp: f64,
}

#[napi(object)]
pub struct JsRolledItem {
    pub self_id: u32,
    pub name: String,
    pub amount: f64,
    pub kind: String,
    pub stackable: bool,
    pub rank: String,
    pub source_mob_level: f64,
}

#[napi(object)]
pub struct JsFightRewardRoll {
    pub adena: f64,
    pub items: Vec<JsRolledItem>,
}

#[napi(object)]
pub struct JsOverhitOutcome {
    pub eligible: bool,
    pub base_exp: f64,
    pub bonus_ratio: f64,
    pub bonus_exp: f64,
    pub adjusted_exp: f64,
}

#[napi(object)]
pub struct JsColdKillProgression {
    pub exp: f64,
    pub sp: f64,
    pub overhit: JsOverhitOutcome,
}

#[napi(object)]
pub struct JsColdKillLoot {
    pub drops: Vec<JsRolledItem>,
    pub owner: u32,
    pub spoil: Vec<JsRolledItem>,
}

#[napi(object)]
pub struct JsColdKillRollResult {
    pub progression: Vec<JsColdKillProgression>,
    pub adena: f64,
    pub loot: Vec<JsColdKillLoot>,
}

#[napi(object)]
pub struct JsColdMobActionOut {
    pub damage: f64,
    pub reflected: f64,
    pub delay_ms: f64,
    pub spell: bool,
    pub new_mp: f64,
    pub new_mp_at: f64,
    pub new_last_debuff_at: f64,
    pub used_skill_id: u32,
    pub used_skill_reuse_until: f64,
    /// `255` on weapon hit; `0..=5` enemy categories; `6` self buff.
    pub skill_kind_code: u32,
    pub buff_applied: bool,
    pub buff_effect_name: String,
    pub buff_muls: Vec<f64>,
    pub buff_adds: Vec<f64>,
    pub effect_landed: bool,
    pub impairment_kind: u32,
    pub impairment_until: f64,
    pub dot_applied: bool,
    pub dot_effect_name: String,
    pub dot_count: u32,
    pub dot_interval_ms: f64,
    pub dot_damage: f64,
    pub dot_landed_at: f64,
}

#[inline]
fn to_js_item(s: RolledItemSnapshot) -> JsRolledItem {
    JsRolledItem {
        self_id: s.self_id,
        name: s.name,
        amount: s.amount as f64,
        kind: s.kind,
        stackable: s.stackable,
        rank: s.rank,
        source_mob_level: s.source_mob_level,
    }
}

#[inline]
fn parse_max_items(max_items: f64) -> usize {
    if max_items.is_nan() || max_items <= 0.0 {
        0
    } else if max_items.is_infinite() {
        usize::MAX
    } else {
        max_items.ceil().min(100_000.0) as usize
    }
}

fn parse_rates(rates_f64: &Float64Array) -> Result<RateProfile> {
    if rates_f64.len() < RATES_F64_LEN {
        return Err(Error::from_reason("rates_f64 must have length >= 6"));
    }
    let r = rates_f64.as_ref();
    Ok(RateProfile {
        exp: r[0],
        sp: r[1],
        adena: r[2],
        drop: r[3],
        epic_drop: r[4],
        spoil: r[5],
    })
}

fn parse_spot_entries(
    npc_ids: &Uint32Array,
    npc_counts: &Float64Array,
) -> Result<Vec<(u32, f64)>> {
    let n = npc_ids.len();
    if n > MAX_SPOT_ENTRIES {
        return Err(Error::from_reason("spot npc_entries exceeds MAX_SPOT_ENTRIES"));
    }
    if npc_counts.len() < n {
        return Err(Error::from_reason("spot_npc_counts shorter than spot_npc_ids"));
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push((npc_ids[i], npc_counts[i]));
    }
    Ok(out)
}

fn parse_vulns(buf: &Float64Array) -> Result<[f64; NUM_VULNS]> {
    if buf.len() < NUM_VULNS {
        return Err(Error::from_reason("defender_vulns must have length >= 9"));
    }
    let mut v = [1.0_f64; NUM_VULNS];
    v.copy_from_slice(&buf.as_ref()[..NUM_VULNS]);
    Ok(v)
}

#[inline]
fn read_combat_views(p: &[f64]) -> (CombatView, CombatView) {
    let mob = CombatView {
        p_atk: p[0],
        p_atk_rnd: p[1],
        m_atk: p[2],
        p_def: p[3],
        m_def: p[4],
        crit_rate: p[5],
        crit_damage_mul: p[6],
        crit_damage_add: p[7],
        m_crit_rate: p[8],
        dex: p[9],
        shield_p_def: p[10],
        shield_rate: p[11],
    };
    let defender = CombatView {
        p_atk: p[12],
        p_atk_rnd: p[13],
        m_atk: p[14],
        p_def: p[15],
        m_def: p[16],
        crit_rate: p[17],
        crit_damage_mul: p[18],
        crit_damage_add: p[19],
        m_crit_rate: p[20],
        dex: p[21],
        shield_p_def: p[22],
        shield_rate: p[23],
    };
    (mob, defender)
}

type ExpectedNpcCacheKey = (u32, u64, bool, u64);

#[inline]
fn rates_fingerprint(r: &RateProfile) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for v in [r.exp, r.sp, r.adena, r.drop, r.epic_drop, r.spoil] {
        h ^= v.to_bits();
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

/// Process-shared cold-world execution engine backed by `Arc<StaticWorldData>`.
#[napi]
pub struct NativeColdWorld {
    world: Arc<StaticWorldData>,
    rng_counter: AtomicU64,
    expected_npc_cache: RwLock<HashMap<ExpectedNpcCacheKey, ExpectedNpcReward>>,
}

impl NativeColdWorld {
    fn cached_expected_npc(
        &self,
        reward_ordinal: u32,
        npc_level: f64,
        killer_level: f64,
        rates: &RateProfile,
        rate_fp: u64,
    ) -> ExpectedNpcReward {
        let rule = deep_blue_rule(npc_level, killer_level);
        let key: ExpectedNpcCacheKey = (
            reward_ordinal,
            rate_fp,
            rule.active,
            if rule.active {
                rule.penalty_percent.to_bits()
            } else {
                0
            },
        );
        if let Some(&hit) = self
            .expected_npc_cache
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
        {
            return hit;
        }
        let val = expected_npc_reward(&self.world, reward_ordinal, npc_level, killer_level, rates);
        let mut guard = self
            .expected_npc_cache
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if guard.len() >= MAX_EXPECTED_NPC_CACHE && !guard.contains_key(&key) {
            guard.clear();
        }
        guard.insert(key, val);
        val
    }
    #[inline]
    fn next_fast_rng(&self) -> FastRng {
        let seq = self.rng_counter.fetch_add(1, Ordering::Relaxed);
        FastRng::from_seed(seq.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xBF58_476D_1CE4_E5B9)
    }

    #[inline]
    pub(crate) fn world_arc(&self) -> Arc<StaticWorldData> {
        Arc::clone(&self.world)
    }

    #[inline]
    pub(crate) fn with_rng_pub<T, F>(&self, js_rng: Option<JsFunction>, f: F) -> Result<T>
    where
        F: FnOnce(&mut dyn ColdRng) -> T,
    {
        self.with_rng(js_rng, f)
    }

    #[inline]
    fn with_rng<T, F>(&self, js_rng: Option<JsFunction>, f: F) -> Result<T>
    where
        F: FnOnce(&mut dyn ColdRng) -> T,
    {
        if let Some(func) = js_rng {
            let mut adapter = JsFnRng {
                func: &func,
                err: None,
            };
            let res = f(&mut adapter);
            if let Some(err) = adapter.err {
                return Err(err);
            }
            Ok(res)
        } else {
            let mut fast = self.next_fast_rng();
            Ok(f(&mut fast))
        }
    }
}

struct DynRng<'a>(&'a mut dyn ColdRng);

impl<'a> ColdRng for DynRng<'a> {
    #[inline]
    fn next_f64(&mut self) -> f64 {
        self.0.next_f64()
    }

    #[inline]
    fn aborted(&self) -> bool {
        self.0.aborted()
    }
}

#[napi]
impl NativeColdWorld {
    #[napi(constructor)]
    pub fn new(world_data: &NativeWorldData) -> Self {
        let now_seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1);
        let world = world_data.arc();
        let initial = now_seed ^ world.instance_id().wrapping_mul(0x517C_C1B7_2722_0A95);
        Self {
            world,
            rng_counter: AtomicU64::new(initial),
            expected_npc_cache: RwLock::new(HashMap::with_capacity(512)),
        }
    }

    /// Analytical expected reward breakdown for one NPC (`SpotRewardExpectation.npcValue`).
    /// Addressed by exact `DataCache.npcRewards` ordinal (`NO_REWARD_ORDINAL` = none).
    /// Writes `[adena, drop, spoil, load, spoilLoad, stones, stoneSale]` into `out_f64`.
    #[napi]
    pub fn expected_npc_reward(
        &self,
        reward_ordinal: u32,
        npc_level: f64,
        killer_level: f64,
        rates_f64: Float64Array,
        mut out_f64: Float64Array,
    ) -> Result<()> {
        if out_f64.len() < 7 {
            return Err(Error::from_reason("expected_npc_reward out_f64 len < 7"));
        }
        let rates = parse_rates(&rates_f64)?;
        let rate_fp = rates_fingerprint(&rates);
        let v = if reward_ordinal != NO_REWARD_ORDINAL {
            self.cached_expected_npc(reward_ordinal, npc_level, killer_level, &rates, rate_fp)
        } else {
            ExpectedNpcReward::default()
        };
        out_f64[0] = v.adena;
        out_f64[1] = v.drop;
        out_f64[2] = v.spoil;
        out_f64[3] = v.load;
        out_f64[4] = v.spoil_load;
        out_f64[5] = v.stones;
        out_f64[6] = v.stone_sale;
        Ok(())
    }

    /// Analytical expected per-kill spot reward (`SpotRewardExpectation.value`).
    /// Writes `[adena, drop, spoil, load]` into `out_f64` and returns `true` iff non-empty.
    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn expected_spot_value(
        &self,
        reward_ordinals: Uint32Array,
        npc_levels: Float64Array,
        npc_counts: Float64Array,
        fallback_adena_avg: f64,
        killer_level: f64,
        has_spoil: bool,
        spoil_magic_level: f64,
        spoiler_level: f64,
        rates_f64: Float64Array,
        mut out_f64: Float64Array,
    ) -> Result<bool> {
        let n = reward_ordinals.len();
        if n > MAX_SPOT_ENTRIES {
            return Err(Error::from_reason("expected_spot_value entries exceeds cap"));
        }
        if npc_levels.len() < n || npc_counts.len() < n || out_f64.len() < 4 {
            return Err(Error::from_reason("expected_spot_value buffer length mismatch"));
        }
        let rates = parse_rates(&rates_f64)?;
        let rate_fp = rates_fingerprint(&rates);
        let mut entries = Vec::with_capacity(n);
        for i in 0..n {
            entries.push(SpotExpectedEntry {
                reward_ordinal: reward_ordinals[i],
                npc_level: npc_levels[i],
                count: npc_counts[i],
            });
        }
        let spoil_opt = if has_spoil {
            Some(spoil_magic_level)
        } else {
            None
        };
        let Some(val) = expected_spot_value(
            &entries,
            fallback_adena_avg,
            killer_level,
            spoil_opt,
            spoiler_level,
            &rates,
            |ord, lv| self.cached_expected_npc(ord, lv, killer_level, &rates, rate_fp),
        ) else {
            return Ok(false);
        };
        out_f64[0] = val.adena;
        out_f64[1] = val.drop;
        out_f64[2] = val.spoil;
        out_f64[3] = val.load;
        Ok(true)
    }

    #[napi]
    pub fn resolve_reward_ordinal(
        &self,
        spot_npc_ids: Uint32Array,
        spot_npc_counts: Float64Array,
        spot_npc_names: Vec<String>,
        defeated_npc_id: u32,
        js_rng: Option<JsFunction>,
    ) -> Result<Option<u32>> {
        if spot_npc_names.len() > MAX_SPOT_NAMES {
            return Err(Error::from_reason("spot_npc_names exceeds MAX_SPOT_NAMES"));
        }
        let entries = parse_spot_entries(&spot_npc_ids, &spot_npc_counts)?;
        let spot = SpotRewardInput {
            avg_level: 0.0,
            fallback_exp: 0.0,
            fallback_sp: 0.0,
            adena_min: 0.0,
            adena_max: 0.0,
            npc_entries: &entries,
            npc_names_lower: &spot_npc_names,
        };
        let res = self.with_rng(js_rng, |r| {
            let mut dr = DynRng(r);
            resolve_reward_ordinal(&self.world, &spot, defeated_npc_id, &mut dr)
        })?;
        Ok(res.and_then(|ord| u32::try_from(ord).ok()))
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn progression_for_fight(
        &self,
        spot_avg_level: f64,
        fallback_exp: f64,
        fallback_sp: f64,
        spot_npc_ids: Uint32Array,
        spot_npc_counts: Float64Array,
        spot_npc_names: Vec<String>,
        npc_self_id: u32,
        js_rng: Option<JsFunction>,
    ) -> Result<JsFightProgression> {
        if spot_npc_names.len() > MAX_SPOT_NAMES {
            return Err(Error::from_reason("spot_npc_names exceeds MAX_SPOT_NAMES"));
        }
        let entries = parse_spot_entries(&spot_npc_ids, &spot_npc_counts)?;
        let spot = SpotRewardInput {
            avg_level: spot_avg_level,
            fallback_exp,
            fallback_sp,
            adena_min: 0.0,
            adena_max: 0.0,
            npc_entries: &entries,
            npc_names_lower: &spot_npc_names,
        };
        let p = self.with_rng(js_rng, |r| {
            let mut dr = DynRng(r);
            progression_for_fight(&self.world, &spot, npc_self_id, &mut dr)
        })?;
        Ok(JsFightProgression {
            exact: p.exact,
            exp: p.exp,
            sp: p.sp,
        })
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn roll_rewards_for_fight(
        &self,
        spot_avg_level: f64,
        spot_npc_ids: Uint32Array,
        spot_npc_counts: Float64Array,
        spot_npc_names: Vec<String>,
        killer_level: f64,
        npc_self_id: u32,
        max_items: f64,
        rates_f64: Float64Array,
        js_rng: Option<JsFunction>,
    ) -> Result<Option<JsFightRewardRoll>> {
        if spot_npc_names.len() > MAX_SPOT_NAMES {
            return Err(Error::from_reason("spot_npc_names exceeds MAX_SPOT_NAMES"));
        }
        let entries = parse_spot_entries(&spot_npc_ids, &spot_npc_counts)?;
        let rates = parse_rates(&rates_f64)?;
        let max_cap = parse_max_items(max_items);
        let spot = SpotRewardInput {
            avg_level: spot_avg_level,
            fallback_exp: 0.0,
            fallback_sp: 0.0,
            adena_min: 0.0,
            adena_max: 0.0,
            npc_entries: &entries,
            npc_names_lower: &spot_npc_names,
        };
        let rolled = self.with_rng(js_rng, |r| {
            let mut dr = DynRng(r);
            roll_rewards_for_fight(
                &self.world,
                &spot,
                killer_level,
                npc_self_id,
                max_cap,
                &rates,
                &mut dr,
            )
        })?;
        Ok(rolled.map(|r| JsFightRewardRoll {
            adena: r.adena as f64,
            items: r.items.into_iter().map(to_js_item).collect(),
        }))
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn roll_spoil_for_fight(
        &self,
        spot_avg_level: f64,
        spot_npc_ids: Uint32Array,
        spot_npc_counts: Float64Array,
        spot_npc_names: Vec<String>,
        killer_level: f64,
        npc_self_id: u32,
        max_items: f64,
        rates_f64: Float64Array,
        js_rng: Option<JsFunction>,
    ) -> Result<Vec<JsRolledItem>> {
        if spot_npc_names.len() > MAX_SPOT_NAMES {
            return Err(Error::from_reason("spot_npc_names exceeds MAX_SPOT_NAMES"));
        }
        let entries = parse_spot_entries(&spot_npc_ids, &spot_npc_counts)?;
        let rates = parse_rates(&rates_f64)?;
        let max_cap = parse_max_items(max_items);
        let spot = SpotRewardInput {
            avg_level: spot_avg_level,
            fallback_exp: 0.0,
            fallback_sp: 0.0,
            adena_min: 0.0,
            adena_max: 0.0,
            npc_entries: &entries,
            npc_names_lower: &spot_npc_names,
        };
        let spoils = self.with_rng(js_rng, |r| {
            let mut dr = DynRng(r);
            roll_spoil_for_fight(
                &self.world,
                &spot,
                killer_level,
                npc_self_id,
                max_cap,
                &rates,
                &mut dr,
            )
        })?;
        Ok(spoils.into_iter().map(to_js_item).collect())
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn roll_cold_kills(
        &self,
        spot_meta_f64: Float64Array,
        spot_npc_ids: Uint32Array,
        spot_npc_counts: Float64Array,
        spot_npc_names: Vec<String>,
        kill_npc_ids: Uint32Array,
        kill_overhit_f64: Float64Array,
        killer_level: f64,
        rates_f64: Float64Array,
        spoiler_f64: Option<Float64Array>,
        drop_owners: u32,
        js_rng: Option<JsFunction>,
    ) -> Result<JsColdKillRollResult> {
        if spot_meta_f64.len() < 5 {
            return Err(Error::from_reason("spot_meta_f64 must have length >= 5"));
        }
        if spot_npc_names.len() > MAX_SPOT_NAMES {
            return Err(Error::from_reason("spot_npc_names exceeds MAX_SPOT_NAMES"));
        }
        let n_kills = kill_npc_ids.len();
        if n_kills > MAX_KILLS_PER_CALL {
            return Err(Error::from_reason("kill count exceeds MAX_KILLS_PER_CALL"));
        }
        if kill_overhit_f64.len() < n_kills.saturating_mul(3) {
            return Err(Error::from_reason("kill_overhit_f64 length mismatch"));
        }
        let entries = parse_spot_entries(&spot_npc_ids, &spot_npc_counts)?;
        let rates = parse_rates(&rates_f64)?;
        let spoiler = match spoiler_f64 {
            Some(buf) => {
                if buf.len() < 2 {
                    return Err(Error::from_reason("spoiler_f64 must have length >= 2"));
                }
                Some(ColdSpoilerInput {
                    attacker_level: buf[0],
                    magic_level: buf[1],
                })
            }
            None => None,
        };
        let mut kills = Vec::with_capacity(n_kills);
        let oh = kill_overhit_f64.as_ref();
        for i in 0..n_kills {
            let o = i * 3;
            kills.push(ColdKillSpec {
                npc_self_id: kill_npc_ids[i],
                overhit: OverhitInput {
                    eligible: oh[o] != 0.0,
                    overhit_damage: oh[o + 1],
                    target_max_hp: oh[o + 2],
                },
            });
        }
        let sm = spot_meta_f64.as_ref();
        let spot = SpotRewardInput {
            avg_level: sm[0],
            fallback_exp: sm[1],
            fallback_sp: sm[2],
            adena_min: sm[3],
            adena_max: sm[4],
            npc_entries: &entries,
            npc_names_lower: &spot_npc_names,
        };
        let res = self.with_rng(js_rng, |r| {
            let mut dr = DynRng(r);
            roll_cold_kills(
                &self.world,
                &spot,
                &kills,
                killer_level,
                &rates,
                spoiler,
                drop_owners,
                &mut dr,
            )
        })?;
        Ok(JsColdKillRollResult {
            progression: res
                .progression
                .into_iter()
                .map(|p| JsColdKillProgression {
                    exp: p.exp,
                    sp: p.sp,
                    overhit: JsOverhitOutcome {
                        eligible: p.overhit.eligible,
                        base_exp: p.overhit.base_exp,
                        bonus_ratio: p.overhit.bonus_ratio,
                        bonus_exp: p.overhit.bonus_exp,
                        adjusted_exp: p.overhit.adjusted_exp,
                    },
                })
                .collect(),
            adena: res.adena as f64,
            loot: res
                .loot
                .into_iter()
                .map(|l| JsColdKillLoot {
                    drops: l.drops.into_iter().map(to_js_item).collect(),
                    owner: l.owner,
                    spoil: l.spoil.into_iter().map(to_js_item).collect(),
                })
                .collect(),
        })
    }

    #[napi]
    pub fn mob_attack_ms(&self, atk_spd: f64, is_bow: bool) -> f64 {
        mob_attack_ms(atk_spd, is_bow)
    }

    #[napi]
    pub fn melee_only(&self, npc_id: u32, atk_radius: f64, explicit_ai: u32) -> bool {
        let ai = if explicit_ai <= 3 {
            explicit_ai as u8
        } else {
            CHOICE_AI_NONE
        };
        if npc_id == 0 {
            return melee_only(atk_radius, ai, &[]);
        }
        let guard = self.world.read_npc_cold();
        let skills: &[NpcCombatSkill] = guard
            .get(&npc_id)
            .map(|r| r.combat_skills.as_ref())
            .unwrap_or(&[]);
        melee_only(atk_radius, ai, skills)
    }

    #[napi]
    pub fn reach_of(&self, npc_id: u32, atk_radius: f64, explicit_ai: u32) -> f64 {
        let ai = if explicit_ai <= 3 {
            explicit_ai as u8
        } else {
            CHOICE_AI_NONE
        };
        if npc_id == 0 {
            return reach_of(atk_radius, ai, &[]);
        }
        let guard = self.world.read_npc_cold();
        let skills: &[NpcCombatSkill] = guard
            .get(&npc_id)
            .map(|r| r.combat_skills.as_ref())
            .unwrap_or(&[]);
        reach_of(atk_radius, ai, skills)
    }

    #[napi]
    pub fn mob_ai_type(&self, npc_id: u32, atk_radius: f64, explicit_ai: u32) -> u32 {
        let ai = if explicit_ai <= 3 {
            explicit_ai as u8
        } else {
            CHOICE_AI_NONE
        };
        if npc_id == 0 {
            return mob_ai_type(ai, &[], atk_radius) as u32;
        }
        let guard = self.world.read_npc_cold();
        let skills: &[NpcCombatSkill] = guard
            .get(&npc_id)
            .map(|r| r.combat_skills.as_ref())
            .unwrap_or(&[]);
        mob_ai_type(ai, skills, atk_radius) as u32
    }

    /// Zero-alloc `ColdMobAction.actionMix` writing 8 floats into `out_f64`.
    #[napi]
    pub fn action_mix(
        &self,
        npc_id: u32,
        params_f64: Float64Array,
        flags_u32: Uint32Array,
        defender_vulns: Float64Array,
        mut out_f64: Float64Array,
    ) -> Result<()> {
        if params_f64.len() < ACTION_MIX_PARAMS_LEN {
            return Err(Error::from_reason("action_mix params_f64 too small"));
        }
        if flags_u32.len() < ACTION_MIX_FLAGS_LEN {
            return Err(Error::from_reason("action_mix flags_u32 too small"));
        }
        if out_f64.len() < ACTION_MIX_OUT_LEN {
            return Err(Error::from_reason("action_mix out_f64 too small"));
        }
        let vulns = parse_vulns(&defender_vulns)?;
        let p = params_f64.as_ref();
        let (mob, defender) = read_combat_views(p);
        let input = ActionMixInput {
            mob,
            defender,
            mob_accur: p[24],
            defender_evasion: p[25],
            defender_max_hp: p[26],
            defender_level: p[27],
            reflect_dam: p[28],
            mob_level: p[29],
            mob_pack: p[30],
            mob_atk_spd: p[31],
            mob_cast_spd: p[32],
            mob_atk_radius: p[33],
            mob_is_bow: flags_u32[0] != 0,
            mob_wpn_vuln_idx: (flags_u32[1] & 0xFF) as u8,
            mob_explicit_ai: if flags_u32[2] <= 3 {
                flags_u32[2] as u8
            } else {
                CHOICE_AI_NONE
            },
            defender_has_m_def: flags_u32[3] != 0,
            defender_vulns: vulns,
        };
        let guard = self.world.read_npc_cold();
        let skills: &[NpcCombatSkill] = if npc_id == 0 {
            &[]
        } else {
            guard
                .get(&npc_id)
                .map(|r| r.combat_skills.as_ref())
                .unwrap_or(&[])
        };
        let res = action_mix(&input, skills);
        out_f64[0] = res.per_action;
        out_f64[1] = res.square_per_action;
        out_f64[2] = res.action_ms;
        out_f64[3] = res.per_second;
        out_f64[4] = res.actions_per_second;
        out_f64[5] = res.spell_share;
        out_f64[6] = res.spell_per_action;
        out_f64[7] = res.spell_square_per_action;
        Ok(())
    }

    /// Execute one cold monster combat action (`ColdMobAction.coldMobAction`).
    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn cold_mob_action(
        &self,
        env: Env,
        npc_id: u32,
        params_f64: Float64Array,
        flags_u32: Uint32Array,
        defender_vulns: Float64Array,
        cd_ids: Uint32Array,
        cd_untils: Float64Array,
        held_buffs: Vec<String>,
        js_resist_cb: Option<JsFunction>,
        js_rng: Option<JsFunction>,
    ) -> Result<JsColdMobActionOut> {
        if params_f64.len() < MOB_ACTION_PARAMS_LEN {
            return Err(Error::from_reason("cold_mob_action params_f64 too small"));
        }
        if flags_u32.len() < MOB_ACTION_FLAGS_LEN {
            return Err(Error::from_reason("cold_mob_action flags_u32 too small"));
        }
        if cd_untils.len() < cd_ids.len() {
            return Err(Error::from_reason("cd_untils shorter than cd_ids"));
        }
        let vulns = parse_vulns(&defender_vulns)?;
        let p = params_f64.as_ref();
        let (mob, defender) = read_combat_views(p);
        let imp_bits = flags_u32[4];
        let input = ColdMobActionInput {
            mob,
            defender,
            mob_accur: p[24],
            defender_evasion: p[25],
            defender_max_hp: p[26],
            defender_level: p[27],
            reflect_dam: p[28],
            mob_level: p[29],
            mob_pack: p[30],
            mob_atk_spd: p[31],
            mob_cast_spd: p[32],
            mob_hp: p[33],
            mob_max_hp: p[34],
            mob_mp: p[35],
            mob_mp_at: p[36],
            mob_max_mp: p[37],
            mob_rev_mp: p[38],
            mob_last_debuff_at: p[39],
            mob_is_bow: flags_u32[0] != 0,
            mob_wpn_vuln_idx: (flags_u32[1] & 0xFF) as u8,
            mob_ai_type: (flags_u32[2] & 0xFF) as u8,
            target_has_vitals: flags_u32[3] != 0,
            time: p[40],
            impairments: TargetImpairments {
                disabled: (imp_bits & 1) != 0,
                rooted: (imp_bits & 2) != 0,
                silenced: (imp_bits & 4) != 0,
            },
            defender_vulns: vulns,
        };

        // Snapshot skill slice via O(1) Arc::clone out of read lock before invoking any JS
        // callback (`js_rng` / `js_resist_cb`) so re-entrant JS calls can never deadlock on
        // `StaticWorldData.npc_cold` without heap-cloning per combat turn.
        let skills_arc: Option<Arc<[NpcCombatSkill]>> = if npc_id == 0 {
            None
        } else {
            self.world
                .read_npc_cold()
                .get(&npc_id)
                .map(|r| Arc::clone(&r.combat_skills))
        };
        let skills: &[NpcCombatSkill] = skills_arc.as_deref().unwrap_or(&[]);

        let cd_id_slice = cd_ids.as_ref();
        let cd_until_slice = cd_untils.as_ref();
        let mut resist_err: Option<Error> = None;

        let out_res = self.with_rng(js_rng, |r| {
            let mut dr = DynRng(r);
            cold_mob_action(
                &input,
                skills,
                |sid| {
                    for i in 0..cd_id_slice.len() {
                        if cd_id_slice[i] == sid {
                            return cd_until_slice[i];
                        }
                    }
                    f64::NEG_INFINITY
                },
                |eff| held_buffs.iter().any(|b| b == eff),
                |sk| {
                    let Some(cb) = js_resist_cb.as_ref() else {
                        return Some((0.0, 1.0, None));
                    };
                    if resist_err.is_some() {
                        return None;
                    }
                    let call_res = (|| -> Result<(f64, f64, Option<f64>)> {
                        let a = env.create_string(&sk.resist_stat_name)?.into_unknown();
                        let b = env.create_string(&sk.vuln_stat_name)?.into_unknown();
                        let c = env.create_uint32(sk.resist_stat_code as u32)?.into_unknown();
                        let ret = cb.call(None, &[a, b, c])?;
                        let obj: JsObject = ret.coerce_to_object()?;
                        let res_add = obj
                            .get_element::<napi::JsUnknown>(0)?
                            .coerce_to_number()?
                            .get_double()?;
                        let vuln_m = obj
                            .get_element::<napi::JsUnknown>(1)?
                            .coerce_to_number()?
                            .get_double()?;
                        let base_st = obj
                            .get_element::<napi::JsUnknown>(2)?
                            .coerce_to_number()?
                            .get_double()?;
                        let base_opt = if base_st.is_finite() && base_st > 0.0 {
                            Some(base_st)
                        } else {
                            None
                        };
                        Ok((res_add, vuln_m, base_opt))
                    })();
                    match call_res {
                        Ok(tuple) => Some(tuple),
                        Err(e) => {
                            resist_err = Some(e);
                            None
                        }
                    }
                },
                &mut dr,
            )
        });

        if let Some(err) = resist_err {
            return Err(err);
        }
        let out = out_res?;

        let (buff_effect_name, buff_muls, buff_adds) = if out.buff_applied {
            if let Some(idx) = out.used_skill_idx {
                let sk = &skills[idx];
                (
                    sk.effect_name.clone(),
                    sk.buff_muls.to_vec(),
                    sk.buff_adds.to_vec(),
                )
            } else {
                (String::new(), Vec::new(), Vec::new())
            }
        } else {
            (String::new(), Vec::new(), Vec::new())
        };

        Ok(JsColdMobActionOut {
            damage: out.damage,
            reflected: out.reflected,
            delay_ms: out.delay_ms,
            spell: out.spell,
            new_mp: out.new_mp,
            new_mp_at: out.new_mp_at,
            new_last_debuff_at: out.new_last_debuff_at,
            used_skill_id: out.used_skill_id,
            used_skill_reuse_until: out.used_skill_reuse_until,
            skill_kind_code: out
                .skill_kind
                .map(SelectedActionKind::as_code)
                .map(|c| c as u32)
                .unwrap_or(255),
            buff_applied: out.buff_applied,
            buff_effect_name,
            buff_muls,
            buff_adds,
            effect_landed: out.effect_landed,
            impairment_kind: out.impairment_kind as u32,
            impairment_until: out.impairment_until,
            dot_applied: out.dot_applied,
            dot_effect_name: out.dot_effect_name,
            dot_count: out.dot_count,
            dot_interval_ms: out.dot_interval_ms,
            dot_damage: out.dot_damage,
            dot_landed_at: out.dot_landed_at,
        })
    }

    /// Evaluate control/debuff effect land chance in percent (`ColdMobAction.controlLandChance`).
    #[napi]
    pub fn control_land_chance(
        &self,
        params_f64: Float64Array,
        flags_u32: Uint32Array,
    ) -> Result<f64> {
        if params_f64.len() < CONTROL_LAND_PARAMS_LEN {
            return Err(Error::from_reason("control_land_chance params_f64 too small"));
        }
        if flags_u32.len() < CONTROL_LAND_FLAGS_LEN {
            return Err(Error::from_reason("control_land_chance flags_u32 too small"));
        }
        let p = params_f64.as_ref();
        let bits = flags_u32[0];
        let resist_stat_code = (flags_u32[1] & 0xFF) as u8;
        let resist_mod = trait_resist_modifier(p[7], p[8]);
        let target_base = if p[9].is_finite() && p[9] > 0.0 {
            Some(p[9])
        } else {
            None
        };
        Ok(effect_land_chance(
            p[0],
            (bits & 1) != 0,
            p[1],
            p[2],
            (bits & 2) != 0,
            (bits & 4) != 0,
            (bits & 8) != 0,
            p[3],
            p[4],
            p[5],
            p[6],
            resist_mod,
            resist_stat_code,
            target_base,
        ))
    }
}
