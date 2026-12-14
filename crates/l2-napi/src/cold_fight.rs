//! Thin Node-API adapter for `l2-cold-world-core::fight_loop` (`NativeColdBotSkills`,
//! `run_solo_fight`, `run_cold_flee`), executing entire cold solo fights and flee runs
//! in-process in Rust over process-shared `Arc<StaticWorldData>` + `Arc<CompiledCombatSkillSet>`.

use crate::cold_world::NativeColdWorld;
use crate::NativeCombatSkillSet;
use l2_cold_world_core::fight_loop::{
    run_cold_flee as core_run_cold_flee, run_solo_fight as core_run_solo_fight, ActiveDot,
    ColdBotSkill, CompiledColdBotSkills, FightPace, PartyHot, PotionHot, SoloFightConfig,
    SoloFightState, STOP_DONE,
};
use l2_cold_world_core::hit_rules::CombatView;
use l2_cold_world_core::rng::ColdRng;
use l2_world_data::{CHOICE_AI_NONE, NUM_VULNS};
use napi::bindgen_prelude::*;
use napi::JsFunction;
use napi_derive::napi;

const BOT_SKILL_U32_STRIDE: usize = 9;
const BOT_SKILL_F64_STRIDE: usize = 20;
const BOT_SKILL_STR_STRIDE: usize = 2;
const CFG_F64_LEN: usize = 66;
const CFG_I32_LEN: usize = 14;
const VULNS_F64_LEN: usize = NUM_VULNS * 3;
const STATE_F64_LEN: usize = 55;
const STATE_I32_LEN: usize = 38;
const MAX_DOTS: usize = 256;
const MAX_PARTY_HOTS: usize = 128;
const MAX_MOB_CDS: usize = 256;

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

/// Precompiled per-profile cold combat skill bundle shared across fights on a profile.
#[napi]
pub struct NativeColdBotSkills {
    inner: CompiledColdBotSkills,
}

#[napi]
impl NativeColdBotSkills {
    #[napi(constructor)]
    pub fn new(
        selector: &NativeCombatSkillSet,
        u32_buf: Uint32Array,
        f64_buf: Float64Array,
        strs: Vec<String>,
    ) -> Result<Self> {
        let sel = selector.inner_arc();
        let n = sel.len();
        if u32_buf.len() != n.saturating_mul(BOT_SKILL_U32_STRIDE)
            || f64_buf.len() != n.saturating_mul(BOT_SKILL_F64_STRIDE)
            || strs.len() != n.saturating_mul(BOT_SKILL_STR_STRIDE)
        {
            return Err(Error::from_reason("NativeColdBotSkills buffer length mismatch"));
        }
        let u = u32_buf.as_ref();
        let f = f64_buf.as_ref();
        let mut str_iter = strs.into_iter();
        let mut skills = Vec::with_capacity(n);
        for i in 0..n {
            let uo = i * BOT_SKILL_U32_STRIDE;
            let fo = i * BOT_SKILL_F64_STRIDE;
            let packed_idx = u[uo + 7];
            let effect_key = str_iter.next().unwrap_or_default();
            let effect_trait = str_iter.next().unwrap_or_default();
            skills.push(ColdBotSkill {
                self_id: u[uo],
                level: u[uo + 1],
                flags: u[uo + 2],
                req_charges: u[uo + 3],
                charge_on_use: u[uo + 4],
                max_charges: u[uo + 5],
                blow_cond: u[uo + 6],
                vuln_idx: (packed_idx & 0xFF) as u8,
                resist_stat_code: ((packed_idx >> 8) & 0xFF) as u8,
                dot_count: u[uo + 8].min(10_000),
                mp: f[fo],
                reuse_ms: f[fo + 1],
                hit_time_ms: f[fo + 2],
                power: f[fo + 3],
                base_crit_rate: f[fo + 4],
                magic_level: f[fo + 5],
                level_depend: f[fo + 6],
                eff_level_depend: f[fo + 7],
                base_land_rate: f[fo + 8],
                lethal_magic_level: f[fo + 9],
                lethal_kill_chance: f[fo + 10],
                lethal_half_chance: f[fo + 11],
                absorb_part: f[fo + 12],
                absorb_abs: f[fo + 13],
                duration_ms: f[fo + 14],
                dot_interval_ms: f[fo + 15],
                dot_damage: f[fo + 16],
                heal_power: f[fo + 17],
                heal_hp_limit: f[fo + 18],
                heal_cast_ms: f[fo + 19],
                effect_key,
                effect_trait,
            });
        }
        let inner = CompiledColdBotSkills::new(sel, skills).map_err(Error::from_reason)?;
        Ok(Self { inner })
    }

    /// Return `effect_trait` strings for each debuff/control/DoT skill in `effect_skill_indices`.
    #[napi]
    pub fn effect_skill_traits(&self) -> Vec<String> {
        self.inner
            .effect_skill_indices
            .iter()
            .map(|&i| self.inner.skills[i].effect_trait.clone())
            .collect()
    }
}

#[napi(object)]
pub struct JsSoloFightDynamicOut {
    pub mob_cd_ids: Vec<u32>,
    pub mob_cd_untils: Vec<f64>,
    pub mob_buffs: Vec<String>,
    pub bot_dot_keys: Vec<String>,
    pub bot_dot_f64: Vec<f64>,
    pub mob_dot_keys: Vec<String>,
    pub mob_dot_f64: Vec<f64>,
}

#[inline]
fn read_view(s: &[f64], off: usize) -> CombatView {
    CombatView {
        p_atk: s[off],
        p_atk_rnd: s[off + 1],
        m_atk: s[off + 2],
        p_def: s[off + 3],
        m_def: s[off + 4],
        crit_rate: s[off + 5],
        crit_damage_mul: s[off + 6],
        crit_damage_add: s[off + 7],
        m_crit_rate: s[off + 8],
        dex: s[off + 9],
        shield_p_def: s[off + 10],
        shield_rate: s[off + 11],
    }
}

#[inline]
fn write_view(s: &mut [f64], off: usize, v: &CombatView) {
    s[off] = v.p_atk;
    s[off + 1] = v.p_atk_rnd;
    s[off + 2] = v.m_atk;
    s[off + 3] = v.p_def;
    s[off + 4] = v.m_def;
    s[off + 5] = v.crit_rate;
    s[off + 6] = v.crit_damage_mul;
    s[off + 7] = v.crit_damage_add;
    s[off + 8] = v.m_crit_rate;
    s[off + 9] = v.dex;
    s[off + 10] = v.shield_p_def;
    s[off + 11] = v.shield_rate;
}

fn parse_dots(keys: Vec<String>, f: &[f64]) -> Result<Vec<ActiveDot>> {
    let n = keys.len();
    if n > MAX_DOTS {
        return Err(Error::from_reason("dot count exceeds MAX_DOTS"));
    }
    if f.len() != n.saturating_mul(4) {
        return Err(Error::from_reason("dot f64 buffer length mismatch"));
    }
    let mut out = Vec::with_capacity(n);
    for (i, key) in keys.into_iter().enumerate() {
        let o = i * 4;
        let raw_iv = f[o + 3];
        let interval_ms = if raw_iv.is_finite() && raw_iv >= 1.0 { raw_iv } else { 3000.0 };
        out.push(ActiveDot {
            key,
            next: f[o],
            left: f[o + 1].clamp(0.0, 10_000.0) as u32,
            damage: f[o + 2],
            interval_ms,
        });
    }
    Ok(out)
}

fn pack_dots(dots: Vec<ActiveDot>) -> (Vec<String>, Vec<f64>) {
    let mut keys = Vec::with_capacity(dots.len());
    let mut vals = Vec::with_capacity(dots.len() * 4);
    for d in dots {
        keys.push(d.key);
        vals.push(d.next);
        vals.push(d.left as f64);
        vals.push(d.damage);
        vals.push(d.interval_ms);
    }
    (keys, vals)
}

fn parse_resist_pairs(buf: &[f64]) -> Result<Vec<(f64, f64)>> {
    if buf.len() % 2 != 0 {
        return Err(Error::from_reason("solo fight resist pairs length must be even"));
    }
    let n = buf.len() / 2;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push((buf[i * 2], buf[i * 2 + 1]));
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn parse_cfg(
    cfg_f64: &[f64],
    cfg_i32: &[i32],
    vulns_f64: &[f64],
    bot_skill_mob_resists: &[f64],
    mob_bot_resists: &[f64],
    mob_pet_resists: &[f64],
) -> Result<SoloFightConfig> {
    if cfg_f64.len() < CFG_F64_LEN {
        return Err(Error::from_reason("solo fight cfg_f64 too small"));
    }
    if cfg_i32.len() < CFG_I32_LEN {
        return Err(Error::from_reason("solo fight cfg_i32 too small"));
    }
    if vulns_f64.len() < VULNS_F64_LEN {
        return Err(Error::from_reason("solo fight vulns_f64 too small"));
    }
    let mut mob_vulns = [1.0_f64; NUM_VULNS];
    let mut bot_defender_vulns = [1.0_f64; NUM_VULNS];
    let mut summon_vulns = [1.0_f64; NUM_VULNS];
    mob_vulns.copy_from_slice(&vulns_f64[0..NUM_VULNS]);
    bot_defender_vulns.copy_from_slice(&vulns_f64[NUM_VULNS..NUM_VULNS * 2]);
    summon_vulns.copy_from_slice(&vulns_f64[NUM_VULNS * 2..NUM_VULNS * 3]);

    let mob_meta = cfg_i32[5] as u32;
    let explicit_raw = (mob_meta >> 16) & 0xFF;
    let bits = cfg_i32[6] as u32;
    let mut potion_counts = [0_u32; 5];
    for (i, slot) in potion_counts.iter_mut().enumerate() {
        *slot = cfg_i32[7 + i].max(0) as u32;
    }

    Ok(SoloFightConfig {
        timestamp: cfg_f64[24],
        fight_limit_ms: cfg_f64[25],
        stop_at_time: cfg_f64[26],
        max_actions: cfg_i32[0].max(0) as u32,
        bot_view: read_view(cfg_f64, 0),
        bot_accur: cfg_f64[27],
        bot_evasion: cfg_f64[28],
        bot_level: cfg_f64[29],
        bot_str: cfg_f64[30],
        bot_max_hp: cfg_f64[31],
        bot_max_mp: cfg_f64[32],
        bot_atk_spd: cfg_f64[33],
        bot_cast_spd: cfg_f64[34],
        bot_normal_atk_ms: cfg_f64[35],
        bot_is_bow: (bits & (1 << 0)) != 0,
        bot_uses_caster_weapon: (bits & (1 << 1)) != 0,
        bot_wpn_vuln_idx: (cfg_i32[3].max(0) & 0xFF) as u8,
        bot_role_code: cfg_i32[1],
        bot_weapon_mask: cfg_i32[2],
        bot_reserve_ratio: cfg_f64[36],
        bot_def_reserve_ratio: cfg_f64[37],
        bot_sits_for_mana: (bits & (1 << 2)) != 0,
        bot_is_servitor_purpose: (bits & (1 << 3)) != 0,
        bot_seated_mp_per_ms: cfg_f64[38],
        bot_bow_mp: cfg_f64[39],
        bot_standing_mp_per_ms: cfg_f64[40],
        bot_p_atk_undead_mul: cfg_f64[41],
        bot_race_bonus_mul: cfg_f64[42],
        bot_blow_rate_mul: cfg_f64[43],
        bot_absorb_dam: cfg_f64[44],
        bot_reflect_dam: cfg_f64[45],
        bot_gain_hp_mul: cfg_f64[46],
        bot_defender_vulns,
        potion_threshold: cfg_f64[47],
        potion_counts,
        has_summon_skills: (bits & (1 << 4)) != 0,
        has_pet_heal_skills: (bits & (1 << 5)) != 0,
        has_music_skills: (bits & (1 << 6)) != 0,
        pet_tank_binds: (bits & (1 << 7)) != 0,
        soul_crystal_eligible: (bits & (1 << 8)) != 0,
        mob_npc_id: cfg_i32[4].max(0) as u32,
        mob_level: cfg_f64[48],
        mob_max_hp: cfg_f64[49],
        mob_pull: cfg_f64[50],
        mob_pack: cfg_f64[51],
        mob_is_bow: (bits & (1 << 9)) != 0,
        mob_wpn_vuln_idx: (mob_meta & 0xFF) as u8,
        mob_ai_type: ((mob_meta >> 8) & 0xFF) as u8,
        mob_explicit_ai: if explicit_raw <= 3 {
            explicit_raw as u8
        } else {
            CHOICE_AI_NONE
        },
        mob_atk_radius: cfg_f64[52],
        mob_run_spd: cfg_f64[53],
        mob_guarded: (bits & (1 << 10)) != 0,
        mob_undead: (bits & (1 << 11)) != 0,
        mob_is_raid: (bits & (1 << 12)) != 0,
        mob_max_mp: cfg_f64[54],
        mob_rev_mp: cfg_f64[55],
        mob_base_p_def: cfg_f64[56],
        mob_base_m_def: cfg_f64[57],
        mob_vulns,
        mob_has_skills: (bits & (1 << 13)) != 0,
        bot_skill_mob_resists: bot_skill_mob_resists.to_vec(),
        mob_skill_bot_resists: parse_resist_pairs(mob_bot_resists)?,
        mob_skill_pet_resists: parse_resist_pairs(mob_pet_resists)?,
        summon_view: read_view(cfg_f64, 12),
        summon_accur: cfg_f64[58],
        summon_evasion: cfg_f64[59],
        summon_level: cfg_f64[60],
        summon_max_hp: cfg_f64[61],
        summon_atk_ms: cfg_f64[62],
        summon_expires_at: cfg_f64[63],
        summon_vulns,
        summon_reflect_dam: cfg_f64[64],
    })
}

#[allow(clippy::too_many_arguments)]
fn parse_state(
    sf: &[f64],
    si: &[i32],
    bot_cds: &[f64],
    mob_cd_ids: &[u32],
    mob_cd_untils: &[f64],
    mob_buffs: Vec<String>,
    party_hots_f64: &[f64],
    bot_dot_keys: Vec<String>,
    bot_dot_f64: &[f64],
    mob_dot_keys: Vec<String>,
    mob_dot_f64: &[f64],
) -> Result<SoloFightState> {
    if sf.len() < STATE_F64_LEN {
        return Err(Error::from_reason("solo fight state_f64 too small"));
    }
    if si.len() < STATE_I32_LEN {
        return Err(Error::from_reason("solo fight state_i32 too small"));
    }
    if mob_cd_ids.len() > MAX_MOB_CDS || mob_cd_untils.len() != mob_cd_ids.len() {
        return Err(Error::from_reason("solo fight mob cooldown buffer mismatch"));
    }
    let mut mob_cooldowns = Vec::with_capacity(mob_cd_ids.len());
    for i in 0..mob_cd_ids.len() {
        mob_cooldowns.push((mob_cd_ids[i], mob_cd_untils[i]));
    }
    if party_hots_f64.len() % 5 != 0 {
        return Err(Error::from_reason("solo fight party_hots length must be a multiple of 5"));
    }
    let n_hots = party_hots_f64.len() / 5;
    if n_hots > MAX_PARTY_HOTS {
        return Err(Error::from_reason("solo fight party_hots exceeds cap"));
    }
    let mut party_hots = Vec::with_capacity(n_hots);
    for i in 0..n_hots {
        let o = i * 5;
        party_hots.push(PartyHot {
            heal: party_hots_f64[o],
            count: party_hots_f64[o + 1].max(0.0) as u32,
            interval_ms: party_hots_f64[o + 2],
            next_at: party_hots_f64[o + 3],
            expires_at: party_hots_f64[o + 4],
        });
    }
    let flags = si[13] as u32;
    let pot_rem = si[9].clamp(0, 10_000) as u32;
    let potion_hot = if pot_rem > 0 {
        let pot_iv = if sf[42].is_finite() && sf[42] >= 1.0 { sf[42] } else { 2000.0 };
        Some(PotionHot {
            heal: sf[41],
            remaining: pot_rem,
            interval_ms: pot_iv,
            next_at: sf[43],
        })
    } else {
        None
    };
    let pace = if (flags & (1 << 4)) != 0 {
        Some(FightPace {
            at: sf[44],
            hp: sf[45],
            mob_hp: sf[46],
            healed: sf[47],
        })
    } else {
        None
    };
    let mut mob_skill_counts = [0_u32; 7];
    let mut mob_landed_counts = [0_u32; 7];
    for i in 0..7 {
        mob_skill_counts[i] = si[23 + i].max(0) as u32;
        mob_landed_counts[i] = si[30 + i].max(0) as u32;
    }

    Ok(SoloFightState {
        time: sf[12],
        actions: si[0].max(0) as u32,
        hp: sf[13],
        mp: sf[14],
        bot_ready_at: sf[15],
        mob_hp: sf[16],
        mob_ready_at: sf[17],
        mob_far: sf[18],
        mob_view: read_view(sf, 0),
        mob_accur: sf[19],
        mob_evasion: sf[20],
        mob_atk_spd: sf[21],
        mob_cast_spd: sf[22],
        mob_reflect_dam: sf[23],
        mob_buffed: (flags & (1 << 0)) != 0,
        mob_mp: sf[24],
        mob_mp_at: sf[25],
        mob_last_debuff_at: sf[26],
        mob_held_until: sf[27],
        mob_disabled_until: sf[28],
        mob_rooted_until: sf[29],
        mob_silenced_until: sf[30],
        pet_disabled_until: sf[31],
        pet_rooted_until: sf[32],
        pet_silenced_until: sf[33],
        pet_ready_at: sf[34],
        mob_cooldowns,
        mob_buffs,
        bot_cooldowns: bot_cds.to_vec(),
        charges: si[1].max(0) as u32,
        charge_expires_at: sf[35],
        hate: sf[36],
        pet_hate: sf[37],
        shot_left: si[2].max(0) as u32,
        shot_kind: (si[3].max(0) & 0xFF) as u8,
        shot_actions: si[4].max(0) as u32,
        shot_depleted: (flags & (1 << 6)) != 0,
        has_unloaded_saved_summon: (flags & (1 << 1)) != 0,
        summon_active: (flags & (1 << 2)) != 0,
        summon_hp: sf[38],
        summon_ready_at: sf[39],
        summon_actions: si[5].max(0) as u32,
        summon_deaths: si[6].max(0) as u32,
        summon_dropped: (flags & (1 << 3)) != 0,
        potions_used: si[7].max(0) as u32,
        potion_until: sf[40],
        drunk_potion_id: si[8].max(0) as u32,
        potion_hot,
        party_hots,
        bot_dots: parse_dots(bot_dot_keys, bot_dot_f64)?,
        mob_dots: parse_dots(mob_dot_keys, mob_dot_f64)?,
        pace,
        skill_uses: si[10].max(0) as u32,
        heals: si[11].max(0) as u32,
        area_pull_hits: si[12].max(0) as u32,
        taken: sf[48],
        spell_taken: sf[49],
        pet_taken: sf[50],
        rule_lethal: si[16].max(0) as u32,
        rule_reflect: si[17].max(0) as u32,
        rule_drain: si[18].max(0) as u32,
        rule_life_steal: si[19].max(0) as u32,
        rule_effect_landed: si[20].max(0) as u32,
        rule_bow_mp_wait: si[21].max(0) as u32,
        mob_skill_counts,
        mob_landed_counts,
        mana_price_rejected: si[22].max(0) as u32,
        killed_by_bot: (flags & (1 << 5)) != 0,
        overhit_skill_idx: si[14],
        overhit_target_hp_before: sf[51],
        overhit_final_damage: sf[52],
        overhit_at: sf[53],
        stop_reason: STOP_DONE,
    })
}

fn write_state_back(
    st: SoloFightState,
    sf: &mut [f64],
    si: &mut [i32],
    bot_cds: &mut [f64],
    party_hots_f64: &mut [f64],
    flee_run_ms: f64,
) -> JsSoloFightDynamicOut {
    write_view(sf, 0, &st.mob_view);
    sf[12] = st.time;
    sf[13] = st.hp;
    sf[14] = st.mp;
    sf[15] = st.bot_ready_at;
    sf[16] = st.mob_hp;
    sf[17] = st.mob_ready_at;
    sf[18] = st.mob_far;
    sf[19] = st.mob_accur;
    sf[20] = st.mob_evasion;
    sf[21] = st.mob_atk_spd;
    sf[22] = st.mob_cast_spd;
    sf[23] = st.mob_reflect_dam;
    sf[24] = st.mob_mp;
    sf[25] = st.mob_mp_at;
    sf[26] = st.mob_last_debuff_at;
    sf[27] = st.mob_held_until;
    sf[28] = st.mob_disabled_until;
    sf[29] = st.mob_rooted_until;
    sf[30] = st.mob_silenced_until;
    sf[31] = st.pet_disabled_until;
    sf[32] = st.pet_rooted_until;
    sf[33] = st.pet_silenced_until;
    sf[34] = st.pet_ready_at;
    sf[35] = st.charge_expires_at;
    sf[36] = st.hate;
    sf[37] = st.pet_hate;
    sf[38] = st.summon_hp;
    sf[39] = st.summon_ready_at;
    sf[40] = st.potion_until;
    if let Some(hot) = st.potion_hot {
        sf[41] = hot.heal;
        sf[42] = hot.interval_ms;
        sf[43] = hot.next_at;
        si[9] = hot.remaining as i32;
    } else {
        si[9] = 0;
    }
    if let Some(p) = st.pace {
        sf[44] = p.at;
        sf[45] = p.hp;
        sf[46] = p.mob_hp;
        sf[47] = p.healed;
    }
    sf[48] = st.taken;
    sf[49] = st.spell_taken;
    sf[50] = st.pet_taken;
    sf[51] = st.overhit_target_hp_before;
    sf[52] = st.overhit_final_damage;
    sf[53] = st.overhit_at;
    sf[54] = flee_run_ms;

    si[0] = st.actions as i32;
    si[1] = st.charges as i32;
    si[2] = st.shot_left as i32;
    si[3] = st.shot_kind as i32;
    si[4] = st.shot_actions as i32;
    si[5] = st.summon_actions as i32;
    si[6] = st.summon_deaths as i32;
    si[7] = st.potions_used as i32;
    si[8] = st.drunk_potion_id as i32;
    si[10] = st.skill_uses as i32;
    si[11] = st.heals as i32;
    si[12] = st.area_pull_hits as i32;
    let flags: u32 = (st.mob_buffed as u32)
        | ((st.has_unloaded_saved_summon as u32) << 1)
        | ((st.summon_active as u32) << 2)
        | ((st.summon_dropped as u32) << 3)
        | ((st.pace.is_some() as u32) << 4)
        | ((st.killed_by_bot as u32) << 5)
        | ((st.shot_depleted as u32) << 6);
    si[13] = flags as i32;
    si[14] = st.overhit_skill_idx;
    si[15] = st.stop_reason as i32;
    si[16] = st.rule_lethal as i32;
    si[17] = st.rule_reflect as i32;
    si[18] = st.rule_drain as i32;
    si[19] = st.rule_life_steal as i32;
    si[20] = st.rule_effect_landed as i32;
    si[21] = st.rule_bow_mp_wait as i32;
    si[22] = st.mana_price_rejected as i32;
    for i in 0..7 {
        si[23 + i] = st.mob_skill_counts[i] as i32;
        si[30 + i] = st.mob_landed_counts[i] as i32;
    }

    let cd_len = bot_cds.len().min(st.bot_cooldowns.len());
    bot_cds[..cd_len].copy_from_slice(&st.bot_cooldowns[..cd_len]);
    for (i, hot) in st.party_hots.iter().enumerate() {
        let o = i * 5;
        if o + 4 < party_hots_f64.len() {
            party_hots_f64[o + 1] = hot.count as f64;
            party_hots_f64[o + 3] = hot.next_at;
        }
    }

    let mut mob_cd_ids = Vec::with_capacity(st.mob_cooldowns.len());
    let mut mob_cd_untils = Vec::with_capacity(st.mob_cooldowns.len());
    for (id, until) in st.mob_cooldowns {
        mob_cd_ids.push(id);
        mob_cd_untils.push(until);
    }
    let (bot_dot_keys, bot_dot_f64) = pack_dots(st.bot_dots);
    let (mob_dot_keys, mob_dot_f64) = pack_dots(st.mob_dots);

    JsSoloFightDynamicOut {
        mob_cd_ids,
        mob_cd_untils,
        mob_buffs: st.mob_buffs,
        bot_dot_keys,
        bot_dot_f64,
        mob_dot_keys,
        mob_dot_f64,
    }
}

/// Execute the cold solo fight loop (`BackgroundResolver.resolveFight`) directly in Rust.
#[napi]
#[allow(clippy::too_many_arguments)]
pub fn run_solo_fight(
    cold_world: &NativeColdWorld,
    bot_skills: &NativeColdBotSkills,
    cfg_f64: Float64Array,
    cfg_i32: Int32Array,
    vulns_f64: Float64Array,
    bot_skill_mob_resists: Float64Array,
    mob_bot_resists: Float64Array,
    mob_pet_resists: Float64Array,
    mut state_f64: Float64Array,
    mut state_i32: Int32Array,
    mut bot_cds: Float64Array,
    mob_cd_ids: Uint32Array,
    mob_cd_untils: Float64Array,
    mob_buffs: Vec<String>,
    mut party_hots_f64: Float64Array,
    bot_dot_keys: Vec<String>,
    bot_dot_f64: Float64Array,
    mob_dot_keys: Vec<String>,
    mob_dot_f64: Float64Array,
    js_rng: Option<JsFunction>,
) -> Result<JsSoloFightDynamicOut> {
    if bot_cds.len() < bot_skills.inner.len() {
        return Err(Error::from_reason("solo fight bot_cds buffer too small"));
    }
    let cfg = parse_cfg(
        &cfg_f64,
        &cfg_i32,
        &vulns_f64,
        &bot_skill_mob_resists,
        &mob_bot_resists,
        &mob_pet_resists,
    )?;
    let mut st = parse_state(
        &state_f64,
        &state_i32,
        &bot_cds[..bot_skills.inner.len()],
        &mob_cd_ids,
        &mob_cd_untils,
        mob_buffs,
        &party_hots_f64,
        bot_dot_keys,
        &bot_dot_f64,
        mob_dot_keys,
        &mob_dot_f64,
    )?;
    let world = cold_world.world_arc();
    cold_world.with_rng_pub(js_rng, |r| {
        let mut dr = DynRng(r);
        core_run_solo_fight(&world, &bot_skills.inner, &cfg, &mut st, &mut dr);
    })?;
    Ok(write_state_back(
        st,
        &mut state_f64,
        &mut state_i32,
        &mut bot_cds,
        &mut party_hots_f64,
        0.0,
    ))
}

/// Execute cold solo flee + pet-stays + post-flee DoT/potion tail settling in Rust.
#[napi]
#[allow(clippy::too_many_arguments)]
pub fn run_cold_flee(
    cold_world: &NativeColdWorld,
    cfg_f64: Float64Array,
    cfg_i32: Int32Array,
    vulns_f64: Float64Array,
    mob_bot_resists: Float64Array,
    mob_pet_resists: Float64Array,
    mut state_f64: Float64Array,
    mut state_i32: Int32Array,
    mob_cd_ids: Uint32Array,
    mob_cd_untils: Float64Array,
    mob_buffs: Vec<String>,
    bot_dot_keys: Vec<String>,
    bot_dot_f64: Float64Array,
    chase_ms: f64,
    js_rng: Option<JsFunction>,
) -> Result<JsSoloFightDynamicOut> {
    if !chase_ms.is_finite() || chase_ms < 0.0 {
        return Err(Error::from_reason("solo flee chase_ms must be finite and non-negative"));
    }
    let cfg = parse_cfg(
        &cfg_f64,
        &cfg_i32,
        &vulns_f64,
        &[],
        &mob_bot_resists,
        &mob_pet_resists,
    )?;
    let bot_run_spd = cfg_f64[65];
    let mut st = parse_state(
        &state_f64,
        &state_i32,
        &[],
        &mob_cd_ids,
        &mob_cd_untils,
        mob_buffs,
        &[],
        bot_dot_keys,
        &bot_dot_f64,
        Vec::new(),
        &[],
    )?;
    let world = cold_world.world_arc();
    let run_ms = cold_world.with_rng_pub(js_rng, |r| {
        let mut dr = DynRng(r);
        core_run_cold_flee(&world, &cfg, &mut st, bot_run_spd, chase_ms, &mut dr)
    })?;
    let mut empty_cds: [f64; 0] = [];
    let mut empty_hots: [f64; 0] = [];
    Ok(write_state_back(
        st,
        &mut state_f64,
        &mut state_i32,
        &mut empty_cds,
        &mut empty_hots,
        run_ms,
    ))
}
