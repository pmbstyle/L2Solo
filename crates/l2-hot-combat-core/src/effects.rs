//! Pure-safe Chronicle 4 effect stacking, slot limits, abnormal mask, and stat modifiers.
//!
//! Mirrors `src/GameServer/Effects/EffectStore.js`,
//! `src/GameServer/Actor/Generics/CalculateStats.js`, and
//! `src/GameServer/Npc/Npc.js::effectAdjusted`.

use crate::js_round;

pub const BUFF_LIMIT: usize = 20;
pub const DEBUFF_RESERVED_SLOTS: usize = 0;
pub const SELF_PACKET_LIMIT: usize = 30;
pub const PARTY_PACKET_LIMIT: usize = 20;

pub const ABNORMAL_MASK_BLEED: u32 = 0x0001;
pub const ABNORMAL_MASK_POISON: u32 = 0x0002;
pub const ABNORMAL_MASK_STUN: u32 = 0x0040;
pub const ABNORMAL_MASK_SLEEP: u32 = 0x0080;
pub const ABNORMAL_MASK_SILENCE: u32 = 0x0100;
pub const ABNORMAL_MASK_ROOT: u32 = 0x0200;
pub const ABNORMAL_MASK_PARALYZE: u32 = 0x0400;
pub const ABNORMAL_MASK_PETRIFICATION: u32 = 0x0800;

/// Effect classification matching `EffectStore.js`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectKind {
    Buff,
    Debuff,
    ItemPassive,
}

/// Lightweight stack metadata for C4 `CancelLesserEffect` displacement & slot limits.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectStackMeta<'a> {
    pub key: &'a str,
    pub id: u32,
    pub level: i32,
    pub kind: EffectKind,
    pub toggle: bool,
    pub stack_family: Option<&'a str>,
    pub stack_order: f64,
    pub sequence: u64,
}

/// Accumulated C4 stat modifiers from active effects.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectStatModifiers {
    pub str_add: f64,
    pub dex_add: f64,
    pub con_add: f64,
    pub int_add: f64,
    pub wit_add: f64,
    pub men_add: f64,
    pub str_mul: f64,
    pub dex_mul: f64,
    pub con_mul: f64,
    pub int_mul: f64,
    pub wit_mul: f64,
    pub men_mul: f64,
    pub p_atk_mul: f64,
    pub p_atk_add: f64,
    pub m_atk_mul: f64,
    pub m_atk_add: f64,
    pub p_def_mul: f64,
    pub p_def_add: f64,
    pub m_def_mul: f64,
    pub m_def_add: f64,
    pub max_hp_mul: f64,
    pub max_hp_add: f64,
    pub max_mp_mul: f64,
    pub max_mp_add: f64,
    pub max_cp_mul: f64,
    pub max_cp_add: f64,
    pub p_atk_spd_mul: f64,
    pub cast_spd_mul: f64,
    pub p_accuracy_combat_add: f64,
    pub p_evasion_rate_add: f64,
    pub p_evasion_mul: f64,
    pub p_crit_rate_mul: f64,
    pub p_crit_rate_add: f64,
    pub m_crit_rate_mul: f64,
    pub m_crit_rate_add: f64,
    pub max_load_mul: f64,
    pub max_load_add: f64,
    pub run_spd_add: f64,
    pub run_spd_mul: f64,
    pub reg_hp_mul: f64,
    pub reg_hp_add: f64,
    pub reg_mp_mul: f64,
    pub reg_mp_add: f64,
    pub reg_cp_mul: f64,
    /// Flat bonus added to incoming `manaRecharge` amounts (`gainMp`), e.g.
    /// passive skill 285 (Higher Mana Gain).
    pub gain_mp: f64,
    pub p_crit_damage_mul: f64,
    pub p_crit_damage_add: f64,
    /// Blow land-rate multiplier (`EffectStats.multiplier(actor, 'blowRateMul')`),
    /// e.g. Dagger Focus 355 and Focus Chance 356/357.
    pub blow_rate_mul: f64,
    /// Attacker bonus against undead targets (`pAtkUndeadMul`): Holy Blade 196,
    /// Dance of Light 277, Holy Weapon 1043.
    pub p_atk_undead_mul: f64,
    /// Attacker race bonuses (`pAtk-animals` .. `pAtk-plants`): Eye of Hunter 359,
    /// Eye of Slayer 360, Detect * Weakness 75/80/87/88/104.
    pub p_atk_animals_mul: f64,
    pub p_atk_monsters_mul: f64,
    pub p_atk_mcreatures_mul: f64,
    pub p_atk_dragons_mul: f64,
    pub p_atk_giants_mul: f64,
    pub p_atk_insects_mul: f64,
    pub p_atk_plants_mul: f64,
    /// Target weapon/element vulnerability multipliers (`HitRules.DAMAGE_VULN_STATS`):
    /// Deflect Arrow 112, NPC passives 4071/4273-4276, Surrender to * 1071/1074/1083/1223,
    /// Flame/Ice/Wind/Light/Dark Vortex 1339-1343, etc.
    pub bow_wpn_vuln_mul: f64,
    pub blunt_wpn_vuln_mul: f64,
    pub dagger_wpn_vuln_mul: f64,
    pub fire_vuln_mul: f64,
    pub water_vuln_mul: f64,
    pub wind_vuln_mul: f64,
    pub earth_vuln_mul: f64,
    pub holy_vuln_mul: f64,
    pub dark_vuln_mul: f64,
    /// PvP damage multipliers read only between two playable actors
    /// (`C4WeaponSA.pvpMultiplier`): weapon SAs (`weapon_sa.json`, 48 weapons)
    /// and equipment item skills.
    pub pvp_phys_dmg_mul: f64,
    pub pvp_phys_skills_dmg_mul: f64,
    pub pvp_magical_dmg_mul: f64,
    /// Trait resistance additions (percent) accumulated for the effect-land
    /// consumers: data-present `*Resist` keys, cancel family and elemental traits.
    pub bleed_resist: f64,
    pub poison_resist: f64,
    pub root_resist: f64,
    pub sleep_resist: f64,
    pub mental_resist: f64,
    pub stun_resist: f64,
    pub cancel_resist: f64,
    /// Additive cast-break chance modifier (`cancelAdd`, e.g., Concentration /
    /// Dance of Concentration / robe sets). Negative values reduce break chance.
    pub cancel_add: f64,
    /// Additive polearm/cone multi-target cap bonus (`atkCountMaxAdd`, e.g., Polearm Mastery 216).
    pub atk_count_max_add: f64,
    pub fire_resist: f64,
    pub water_resist: f64,
    pub wind_resist: f64,
    pub earth_resist: f64,
    pub holy_resist: f64,
    pub dark_resist: f64,
    pub s_def_mul: f64,
    pub s_def_add: f64,
    pub r_shld_mul: f64,
    pub reflect_dam: f64,
    /// Skill reflection chance (overwrite semantics, NOT additive).
    pub reflect_skill_magic: f64,
    pub reflect_skill_physic: f64,
    /// Dance MP consumption multiplier (multiplicative `*=`).
    pub dance_mp_consume_mul: f64,
    /// Song MP consumption multiplier (multiplicative `*=`).
    pub song_mp_consume_mul: f64,
    pub absorb_dam: f64,
    pub absorb_dam_mul: f64,
    pub m_reuse_mul: f64,
    pub m_reuse_div: f64,
    pub p_reuse_mul: f64,
    pub p_reuse_div: f64,
    pub magic_mp_consume_mul: f64,
    pub physical_mp_consume_mul: f64,
    /// Experience-gain multiplier from active effects and the Expertise grade
    /// penalty (`EffectStats.multiplier(actor, 'expMul')`).
    pub exp_mul: f64,
    /// Underwater breath duration modifiers (`breathAdd` / `breathMul`).
    pub breath_add: f64,
    pub breath_mul: f64,
    /// Fall-damage modifiers (`fallAdd` / `fallMul`).
    pub fall_add: f64,
    pub fall_mul: f64,
    /// Additive bow/attack range bonus (`pAtkRangeAdd`, e.g. Long Shot 113).
    pub p_atk_range_add: f64,
    /// Bow attack-reuse multiplier (`atkReuseMul`, Quick Recovery SA).
    pub atk_reuse_mul: f64,
    /// Incoming active-heal multiplier (`gainHpMul` / `gainHp`, Dark Crystal Heavy Set 3530).
    pub gain_hp_mul: f64,
    /// Trait vulnerability multipliers (armor sets and equipment skills; `< 1.0` resists).
    pub bleed_vuln_mul: f64,
    pub poison_vuln_mul: f64,
    pub sleep_vuln_mul: f64,
    pub root_vuln_mul: f64,
    pub stun_vuln_mul: f64,
    pub paralyze_vuln_mul: f64,
    /// Percent of incoming HP damage redirected to an active servitor (`transDam`, Transfer Pain 1262, `0..=100`).
    pub trans_dam: f64,
    /// Effective shield defense cone angle in degrees (`shieldDefAngle`, Aegis 316 / Aegis Stance 318).
    pub shield_def_angle: f64,
    /// Suppresses polearm multi-target cleave so swings hit only the main target (`hitMainTarget`, Focus Attack 317).
    pub hit_main_target: bool,
    /// Additive Skill Mastery chance factor (`skillMastery`, e.g. 330/331).
    pub skill_mastery: f64,
    /// Multiplicative Skill Mastery chance factor (`skillMasteryMul`, e.g. Focus Skill Mastery 334).
    pub skill_mastery_mul: f64,
    /// Multiplicative debuff vulnerability (`debuffVuln`, e.g. Touch of Life 341 = 0.7).
    pub debuff_vuln_mul: f64,
    /// Multiplicative cancel/dispel vulnerability (`cancelVuln`, e.g. Touch of Life 341 = 0.4).
    pub cancel_vuln_mul: f64,
}

impl Default for EffectStatModifiers {
    fn default() -> Self {
        Self {
            str_add: 0.0,
            dex_add: 0.0,
            con_add: 0.0,
            int_add: 0.0,
            wit_add: 0.0,
            men_add: 0.0,
            str_mul: 1.0,
            dex_mul: 1.0,
            con_mul: 1.0,
            int_mul: 1.0,
            wit_mul: 1.0,
            men_mul: 1.0,
            p_atk_mul: 1.0,
            p_atk_add: 0.0,
            m_atk_mul: 1.0,
            m_atk_add: 0.0,
            p_def_mul: 1.0,
            p_def_add: 0.0,
            m_def_mul: 1.0,
            m_def_add: 0.0,
            max_hp_mul: 1.0,
            max_hp_add: 0.0,
            max_mp_mul: 1.0,
            max_mp_add: 0.0,
            max_cp_mul: 1.0,
            max_cp_add: 0.0,
            p_atk_spd_mul: 1.0,
            cast_spd_mul: 1.0,
            p_accuracy_combat_add: 0.0,
            p_evasion_rate_add: 0.0,
            p_evasion_mul: 1.0,
            p_crit_rate_mul: 1.0,
            p_crit_rate_add: 0.0,
            m_crit_rate_mul: 1.0,
            m_crit_rate_add: 0.0,
            max_load_mul: 1.0,
            max_load_add: 0.0,
            run_spd_add: 0.0,
            run_spd_mul: 1.0,
            reg_hp_mul: 1.0,
            reg_hp_add: 0.0,
            reg_mp_mul: 1.0,
            reg_mp_add: 0.0,
            reg_cp_mul: 1.0,
            gain_mp: 0.0,
            p_crit_damage_mul: 1.0,
            p_crit_damage_add: 0.0,
            blow_rate_mul: 1.0,
            p_atk_undead_mul: 1.0,
            p_atk_animals_mul: 1.0,
            p_atk_monsters_mul: 1.0,
            p_atk_mcreatures_mul: 1.0,
            p_atk_dragons_mul: 1.0,
            p_atk_giants_mul: 1.0,
            p_atk_insects_mul: 1.0,
            p_atk_plants_mul: 1.0,
            bow_wpn_vuln_mul: 1.0,
            blunt_wpn_vuln_mul: 1.0,
            dagger_wpn_vuln_mul: 1.0,
            fire_vuln_mul: 1.0,
            water_vuln_mul: 1.0,
            wind_vuln_mul: 1.0,
            earth_vuln_mul: 1.0,
            holy_vuln_mul: 1.0,
            dark_vuln_mul: 1.0,
            pvp_phys_dmg_mul: 1.0,
            pvp_phys_skills_dmg_mul: 1.0,
            pvp_magical_dmg_mul: 1.0,
            bleed_resist: 0.0,
            poison_resist: 0.0,
            root_resist: 0.0,
            sleep_resist: 0.0,
            mental_resist: 0.0,
            stun_resist: 0.0,
            cancel_resist: 0.0,
            cancel_add: 0.0,
            atk_count_max_add: 0.0,
            fire_resist: 0.0,
            water_resist: 0.0,
            wind_resist: 0.0,
            earth_resist: 0.0,
            holy_resist: 0.0,
            dark_resist: 0.0,
            s_def_mul: 1.0,
            s_def_add: 0.0,
            r_shld_mul: 1.0,
            reflect_dam: 0.0,
            reflect_skill_magic: 0.0,
            reflect_skill_physic: 0.0,
            dance_mp_consume_mul: 1.0,
            song_mp_consume_mul: 1.0,
            absorb_dam: 0.0,
            absorb_dam_mul: 1.0,
            m_reuse_mul: 1.0,
            m_reuse_div: 1.0,
            p_reuse_mul: 1.0,
            p_reuse_div: 1.0,
            magic_mp_consume_mul: 1.0,
            physical_mp_consume_mul: 1.0,
            exp_mul: 1.0,
            breath_add: 0.0,
            breath_mul: 1.0,
            fall_add: 0.0,
            fall_mul: 1.0,
            p_atk_range_add: 0.0,
            atk_reuse_mul: 1.0,
            gain_hp_mul: 1.0,
            bleed_vuln_mul: 1.0,
            poison_vuln_mul: 1.0,
            sleep_vuln_mul: 1.0,
            root_vuln_mul: 1.0,
            stun_vuln_mul: 1.0,
            paralyze_vuln_mul: 1.0,
            trans_dam: 0.0,
            shield_def_angle: 0.0,
            hit_main_target: false,
            skill_mastery: 0.0,
            skill_mastery_mul: 1.0,
            debuff_vuln_mul: 1.0,
            cancel_vuln_mul: 1.0,
        }
    }
}

impl EffectStatModifiers {
    /// Accumulates a single C4 effect stat key/value into these modifiers.
    pub fn apply_stat(&mut self, key: &str, value: f64) {
        if !value.is_finite() {
            return;
        }
        match key {
            "STR" => self.str_add += value,
            "DEX" => self.dex_add += value,
            "CON" => self.con_add += value,
            "INT" => self.int_add += value,
            "WIT" => self.wit_add += value,
            "MEN" => self.men_add += value,
            "STRMul" => self.str_mul *= value,
            "DEXMul" => self.dex_mul *= value,
            "CONMul" => self.con_mul *= value,
            "INTMul" => self.int_mul *= value,
            "WITMul" => self.wit_mul *= value,
            "MENMul" => self.men_mul *= value,
            "pAtkMul" => self.p_atk_mul *= value,
            "pAtkAdd" => self.p_atk_add += value,
            "mAtkMul" => self.m_atk_mul *= value,
            "mAtkAdd" => self.m_atk_add += value,
            "pDefMul" => self.p_def_mul *= value,
            "pDefAdd" => self.p_def_add += value,
            "mDefMul" => self.m_def_mul *= value,
            "mDefAdd" => self.m_def_add += value,
            "maxHpMul" => self.max_hp_mul *= value,
            "maxHpAdd" => self.max_hp_add += value,
            "maxMpMul" => self.max_mp_mul *= value,
            "maxMpAdd" => self.max_mp_add += value,
            "maxCpMul" => self.max_cp_mul *= value,
            "maxCpAdd" => self.max_cp_add += value,
            "pAtkSpdMul" => self.p_atk_spd_mul *= value,
            "castSpdMul" => self.cast_spd_mul *= value,
            "pAccuracyCombatAdd" => self.p_accuracy_combat_add += value,
            "pEvasionRateAdd" => self.p_evasion_rate_add += value,
            "pEvasionMul" => self.p_evasion_mul *= value,
            "pCritRateMul" => self.p_crit_rate_mul *= value,
            "pCritRateAdd" => self.p_crit_rate_add += value,
            "mCritRateMul" => self.m_crit_rate_mul *= value,
            "mCritRateAdd" => self.m_crit_rate_add += value,
            "maxLoadMul" => self.max_load_mul *= value,
            "maxLoad" => self.max_load_add += value,
            "runSpdAdd" => self.run_spd_add += value,
            "runSpdMul" => self.run_spd_mul *= value,
            "regHp" => self.reg_hp_mul *= value,
            "regHpAdd" => self.reg_hp_add += value,
            "regMp" => self.reg_mp_mul *= value,
            "regMpAdd" => self.reg_mp_add += value,
            "regCp" => self.reg_cp_mul *= value,
            "gainMp" => self.gain_mp += value,
            "pCritDamageMul" => self.p_crit_damage_mul *= value,
            "pCritDamageAdd" => self.p_crit_damage_add += value,
            "blowRateMul" => self.blow_rate_mul *= value,
            "pAtkUndeadMul" => self.p_atk_undead_mul *= value,
            "pAtk-animals" => self.p_atk_animals_mul *= value,
            "pAtk-monsters" => self.p_atk_monsters_mul *= value,
            "pAtk-mcreatures" => self.p_atk_mcreatures_mul *= value,
            "pAtk-dragons" => self.p_atk_dragons_mul *= value,
            "pAtk-giants" => self.p_atk_giants_mul *= value,
            "pAtk-insects" => self.p_atk_insects_mul *= value,
            "pAtk-plants" => self.p_atk_plants_mul *= value,
            "bowWpnVuln" => self.bow_wpn_vuln_mul *= value,
            "bluntWpnVuln" => self.blunt_wpn_vuln_mul *= value,
            "daggerWpnVuln" => self.dagger_wpn_vuln_mul *= value,
            "fireVuln" => self.fire_vuln_mul *= value,
            "waterVuln" => self.water_vuln_mul *= value,
            "windVuln" => self.wind_vuln_mul *= value,
            "earthVuln" => self.earth_vuln_mul *= value,
            "holyVuln" => self.holy_vuln_mul *= value,
            "darkVuln" => self.dark_vuln_mul *= value,
            "pvpPhysDmg" => self.pvp_phys_dmg_mul *= value,
            "pvpPhysSkillsDmg" => self.pvp_phys_skills_dmg_mul *= value,
            "pvpMagicalDmg" => self.pvp_magical_dmg_mul *= value,
            "bleedResist" => self.bleed_resist += value,
            "poisonResist" => self.poison_resist += value,
            "rootResist" => self.root_resist += value,
            "sleepResist" => self.sleep_resist += value,
            "mentalResist" => self.mental_resist += value,
            "stunResist" => self.stun_resist += value,
            "cancelResist" => self.cancel_resist += value,
            "cancelAdd" => self.cancel_add += value,
            "fireResist" => self.fire_resist += value,
            "waterResist" => self.water_resist += value,
            "windResist" => self.wind_resist += value,
            "earthResist" => self.earth_resist += value,
            "holyResist" => self.holy_resist += value,
            "darkResist" => self.dark_resist += value,
            "sDefMul" => self.s_def_mul *= value,
            "sDefAdd" => self.s_def_add += value,
            "rShldMul" => self.r_shld_mul *= value,
            "reflectDam" => self.reflect_dam += value,
            "reflectSkillMagic" => self.reflect_skill_magic = value,
            "reflectSkillPhysic" => self.reflect_skill_physic = value,
            "danceMpConsumeMul" | "danceMpConsume" | "danceMpConsumeRate" => {
                self.dance_mp_consume_mul *= value
            }
            "songMpConsumeMul" | "songMpConsume" | "songMpConsumeRate" => {
                self.song_mp_consume_mul *= value
            }
            "musicMpConsumeMul" | "musicMpConsume" | "musicMpConsumeRate" => {
                self.dance_mp_consume_mul *= value;
                self.song_mp_consume_mul *= value;
            }
            "absorbDam" => self.absorb_dam += value,
            "absorbDamMul" => self.absorb_dam_mul *= value,
            "mReuseMul" => self.m_reuse_mul *= value,
            "mReuseDiv" => self.m_reuse_div *= value,
            "pReuseMul" => self.p_reuse_mul *= value,
            "pReuseDiv" => self.p_reuse_div *= value,
            "magicalMpConsumeMul" | "magicalMpConsumeRateMul" => {
                self.magic_mp_consume_mul *= value
            }
            "physicalMpConsumeMul" => self.physical_mp_consume_mul *= value,
            "expMul" => self.exp_mul *= value,
            "atkCountMaxAdd" => self.atk_count_max_add += value,
            "breathAdd" => self.breath_add += value,
            "breathMul" => self.breath_mul *= value,
            "fallAdd" => self.fall_add += value,
            "fallMul" => self.fall_mul *= value,
            "pAtkRangeAdd" => self.p_atk_range_add += value,
            "atkReuseMul" => self.atk_reuse_mul *= value,
            "gainHpMul" | "gainHp" => self.gain_hp_mul *= value,
            "bleedVuln" => self.bleed_vuln_mul *= value,
            "poisonVuln" => self.poison_vuln_mul *= value,
            "sleepVuln" => self.sleep_vuln_mul *= value,
            "rootVuln" => self.root_vuln_mul *= value,
            "stunVuln" => self.stun_vuln_mul *= value,
            "paralyzeVuln" => self.paralyze_vuln_mul *= value,
            "transDam" => self.trans_dam += value,
            "shieldDefAngle" => {
                if value > self.shield_def_angle {
                    self.shield_def_angle = value;
                }
            }
            "hitMainTarget" => self.hit_main_target = value != 0.0,
            "skillMastery" => self.skill_mastery += value,
            "skillMasteryMul" => self.skill_mastery_mul *= value,
            "debuffVuln" => self.debuff_vuln_mul *= value,
            "cancelVuln" => self.cancel_vuln_mul *= value,
            _ => {}
        }
    }

    /// Trait vulnerability multiplier for a lowercased `*vuln` key (`1.0` when absent).
    #[inline]
    pub fn trait_vuln_mul(&self, vuln_key_lower: &str) -> f64 {
        let raw = match vuln_key_lower {
            "bleedvuln" => self.bleed_vuln_mul,
            "poisonvuln" => self.poison_vuln_mul,
            "sleepvuln" => self.sleep_vuln_mul,
            "rootvuln" => self.root_vuln_mul,
            "stunvuln" => self.stun_vuln_mul,
            "paralyzevuln" => self.paralyze_vuln_mul,
            _ => 1.0,
        };
        if raw.is_finite() && raw >= 0.0 {
            raw
        } else {
            1.0
        }
    }

    /// Trait resistance addition (`EffectStats.add`) for a supported `*Resist`
    /// key (0.0 when absent). The effect-land consumer is a separate D3a slice.
    #[inline]
    pub fn trait_resist_add(&self, stat: &str) -> f64 {
        match stat {
            "bleedResist" => self.bleed_resist,
            "poisonResist" => self.poison_resist,
            "rootResist" => self.root_resist,
            "sleepResist" => self.sleep_resist,
            "mentalResist" => self.mental_resist,
            "stunResist" => self.stun_resist,
            "cancelResist" => self.cancel_resist,
            "fireResist" => self.fire_resist,
            "waterResist" => self.water_resist,
            "windResist" => self.wind_resist,
            "earthResist" => self.earth_resist,
            "holyResist" => self.holy_resist,
            "darkResist" => self.dark_resist,
            _ => 0.0,
        }
    }

    /// Effective melee life-steal percent (`absorbDam * absorbDamMul`, finite-safe, >= 0).
    #[inline]
    pub fn effective_absorb_dam(&self) -> f64 {
        let base = if self.absorb_dam.is_finite() {
            self.absorb_dam.max(0.0)
        } else {
            0.0
        };
        let mul = if self.absorb_dam_mul.is_finite() {
            self.absorb_dam_mul.max(0.0)
        } else {
            1.0
        };
        let eff = base * mul;
        if eff.is_finite() {
            eff.max(0.0)
        } else {
            0.0
        }
    }
}

/// Applies base stat modifiers (`Math.max(1, Math.round((base + add) * mul))`, `EffectStats.baseStat`).
#[inline]
pub fn apply_base_stat_mod(base: i32, add: f64, mul: f64) -> i32 {
    let eff_add = if add.is_finite() { add } else { 0.0 };
    let eff_mul = if mul.is_finite() { mul } else { 1.0 };
    let v = js_round((f64::from(base) + eff_add) * eff_mul);
    (v.max(1.0).min(f64::from(i32::MAX))) as i32
}

/// Computes an NPC/Summon effect-adjusted stat (`Npc.js::effectAdjusted`).
#[inline]
pub fn npc_effect_adjusted(base: f64, add: f64, mul: f64, speed: bool) -> f64 {
    let b = if base.is_finite() { base } else { 0.0 };
    let a = if add.is_finite() { add } else { 0.0 };
    let m = if mul.is_finite() { mul } else { 1.0 };
    let adjusted = if speed { (b + a) * m } else { (b * m) + a };
    js_round(adjusted).max(1.0)
}

/// Resolves C4 abnormal visual mask bit for an effect key or category (`EffectStore.js::ABNORMAL_MASKS`).
#[inline]
pub fn abnormal_mask_for_key(key_or_category: &str) -> u32 {
    match key_or_category {
        "bleed" => ABNORMAL_MASK_BLEED,
        "poison" => ABNORMAL_MASK_POISON,
        "stun" => ABNORMAL_MASK_STUN,
        "sleep" => ABNORMAL_MASK_SLEEP,
        "silence" => ABNORMAL_MASK_SILENCE,
        "root" => ABNORMAL_MASK_ROOT,
        "paralyze" => ABNORMAL_MASK_PARALYZE,
        "petrification" => ABNORMAL_MASK_PETRIFICATION,
        _ => 0,
    }
}

/// C4 abnormal-effect control/impairment flags derived from active debuffs
/// (`EffectStore.impairments`). Physical and magic mutes are deliberately
/// separate: `physicalMute` silences physical skills only and never blocks a
/// normal weapon auto-attack or monster chase AI (TON14/L2Solo#193).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EffectImpairments {
    pub disabled: bool,
    pub petrified: bool,
    pub afraid: bool,
    pub confused: bool,
    pub rooted: bool,
    pub silenced: bool,
    pub physical_muted: bool,
    pub magic_muted: bool,
    pub immobile: bool,
    pub fake_death: bool,
}

impl EffectImpairments {
    /// Folds one active debuff's key/category into the control flags.
    pub fn absorb_control(&mut self, key: &str, category: &str) {
        let k = key.trim();
        let c = category.trim();
        let is = |needle: &str| k == needle || c == needle;
        if ["stun", "sleep", "paralyze", "fear"].iter().any(|n| is(n)) {
            self.disabled = true;
        }
        if is("petrification") {
            self.disabled = true;
            self.petrified = true;
        }
        if is("fear") {
            self.afraid = true;
        }
        if is("confusion") {
            self.confused = true;
        }
        if is("root") {
            self.rooted = true;
        }
        if is("silence") {
            self.silenced = true;
        }
    }

    /// Folds one boolean effect stat (`physicalMute`, `magicMute`, `immobile`, ...).
    pub fn absorb_bool_stat(&mut self, key: &str, value: bool) {
        if !value {
            return;
        }
        match key {
            "physicalMute" => self.physical_muted = true,
            "magicMute" => self.magic_muted = true,
            "immobile" => self.immobile = true,
            "stunned" => self.disabled = true,
            _ => {}
        }
    }

}

/// Normal auto-attack / monster AI attack permission (`EffectRestrictions.canAttack`).
/// `physicalMute` must not block it (TON14/L2Solo#193).
#[inline]
pub fn can_attack(impairments: &EffectImpairments) -> bool {
    !(impairments.disabled || impairments.fake_death)
}

/// Movement permission (`EffectRestrictions.canMove`): control and root/immobile
/// stop travel; `physicalMute`/`magicMute` do not.
#[inline]
pub fn can_move(impairments: &EffectImpairments) -> bool {
    !(impairments.disabled || impairments.fake_death || impairments.rooted || impairments.immobile)
}

/// Skill cast permission (`EffectRestrictions.canCast` + physical/magic mute split):
/// `silence`/control block every cast, `magicMute` blocks magic skills and
/// `physicalMute` blocks physical skills only.
#[inline]
pub fn can_cast(impairments: &EffectImpairments, magic_skill: bool) -> bool {
    if impairments.disabled || impairments.fake_death || impairments.silenced {
        return false;
    }
    if magic_skill {
        !impairments.magic_muted
    } else {
        !impairments.physical_muted
    }
}

/// Host-loop transition emitted when a target fakes death or hard control expires
/// (`npc.ai.control_suspend`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlSuspendOutcome {
    pub action: &'static str,
    pub preserve_aggro: bool,
}

/// Pure transition for NPC combat control suspension (`npc.ai.control_suspend`).
#[inline]
pub const fn control_suspend_transition(
    target_fake_dead: bool,
    control_expired: bool,
    pending_path: bool,
) -> ControlSuspendOutcome {
    if target_fake_dead {
        ControlSuspendOutcome {
            action: "end_fight_preserve_aggro",
            preserve_aggro: true,
        }
    } else if control_expired && pending_path {
        ControlSuspendOutcome {
            action: "restart_chase_reset_retries",
            preserve_aggro: true,
        }
    } else {
        ControlSuspendOutcome {
            action: "continue",
            preserve_aggro: true,
        }
    }
}

/// Basic social/pickup action permission (`EffectRestrictions.canUseBasicAction`).
#[inline]
pub fn can_use_basic_action(impairments: &EffectImpairments) -> bool {
    !(impairments.disabled || impairments.fake_death)
}

/// Incoming damage permission: C4 petrification (`Dance of Medusa` 367)
/// renders the target immune to damage while turned to stone.
#[inline]
pub fn can_take_damage(impairments: &EffectImpairments) -> bool {
    !impairments.petrified
}

/// Computes one flee step directly away from `source` for a feared actor.
/// Falls back to `+X` when the actor and fear source share exact coordinates.
#[inline]
pub fn fear_flee_destination(
    actor_x: f64,
    actor_y: f64,
    source_x: f64,
    source_y: f64,
    step_dist: f64,
) -> (f64, f64) {
    let dist = if step_dist.is_finite() && step_dist > 0.0 {
        step_dist
    } else {
        0.0
    };
    let dx = actor_x - source_x;
    let dy = actor_y - source_y;
    let len = (dx * dx + dy * dy).sqrt();
    if !len.is_finite() || len <= 1e-6 {
        (actor_x + dist, actor_y)
    } else {
        (actor_x + (dx / len) * dist, actor_y + (dy / len) * dist)
    }
}

/// Resolves C4 stack order for an effect (`EffectStore.js::resolveStackOrder`).
pub fn resolve_effect_stack_order(
    explicit_order: Option<f64>,
    stack_family: Option<&str>,
    stats: &[(&str, f64)],
    level: i32,
) -> f64 {
    let find_stat = |name: &str| -> f64 {
        stats
            .iter()
            .rev()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| if v.is_finite() { *v } else { 0.0 })
            .unwrap_or(0.0)
    };
    if stack_family == Some("HP_REGEN_UP") {
        return find_stat("regHp");
    }
    if let Some(exp) = explicit_order.filter(|v| v.is_finite()) {
        return exp;
    }
    match stack_family {
        Some("SpeedUp") => find_stat("runSpdAdd"),
        Some("pAtk") => find_stat("pAtkMul"),
        Some("pDef") => find_stat("pDefMul"),
        Some("pAtkSpeedUp") => find_stat("pAtkSpdMul"),
        Some("mAtkSpeedUp") => find_stat("castSpdMul"),
        Some("mAtk") => find_stat("mAtkMul"),
        _ => f64::from(level.max(1)),
    }
}

/// Maps a raw wire skill level to a comparable `(enchant_tier, rank)` pair so
/// enchanted Cost-route levels (`141..=170`) never outrank higher Power-route
/// levels (`101..=130`), and equal enchant steps on either route refresh cleanly.
#[inline]
pub fn effect_level_rank(level: i32) -> (i32, i32) {
    if (101..=130).contains(&level) {
        (1, level - 100)
    } else if (141..=170).contains(&level) {
        (1, level - 140)
    } else {
        (0, level.max(1))
    }
}

/// Checks C4 stack displacement (`EffectStore.js::displacedBy`).
///
/// Returns `None` if `incoming` is blocked by a strictly stronger existing effect.
/// Equal-level debuffs refresh (return `Some(displaced)`) per C4 unified pool rules.
pub fn check_effect_displacement(
    existing: &[EffectStackMeta<'_>],
    incoming: &EffectStackMeta<'_>,
) -> Option<Vec<usize>> {
    if let Some(fam) = incoming.stack_family {
        let mut displaced = Vec::new();
        for (idx, entry) in existing.iter().enumerate() {
            if entry.stack_family != Some(fam) {
                continue;
            }
            if entry.stack_order > incoming.stack_order {
                return None;
            }
            displaced.push(idx);
        }
        return Some(displaced);
    }

    for (idx, entry) in existing.iter().enumerate() {
        if entry.key == incoming.key {
            if effect_level_rank(entry.level) > effect_level_rank(incoming.level) {
                return None;
            }
            return Some(vec![idx]);
        }
    }

    Some(Vec::new())
}

/// Returns `true` when an effect counts toward the 20-buff slot cap (`EffectStore.js::includedInBuffCount`).
#[inline]
pub fn included_in_buff_count(meta: &EffectStackMeta<'_>) -> bool {
    meta.kind == EffectKind::Buff
        && !meta.toggle
        && !matches!(meta.stack_family, Some("hp_recover" | "life_force_orc"))
}

/// Orders effect indices by category (`commonBuffs`, `specialBuffs`, `debuffs`), each sorted by `sequence`
/// (`EffectStore.js::orderedEffects`).
pub fn ordered_effect_indices(effects: &[EffectStackMeta<'_>]) -> Vec<usize> {
    let mut common = Vec::new();
    let mut special = Vec::new();
    let mut debuffs = Vec::new();
    for (idx, e) in effects.iter().enumerate() {
        if e.kind == EffectKind::Debuff {
            debuffs.push((e.sequence, idx));
        } else if e.toggle || (e.id > 4360 && e.id < 4367) {
            special.push((e.sequence, idx));
        } else {
            common.push((e.sequence, idx));
        }
    }
    common.sort_by_key(|&(seq, _)| seq);
    special.sort_by_key(|&(seq, _)| seq);
    debuffs.sort_by_key(|&(seq, _)| seq);

    let mut out = Vec::with_capacity(effects.len());
    out.extend(common.into_iter().map(|(_, idx)| idx));
    out.extend(special.into_iter().map(|(_, idx)| idx));
    out.extend(debuffs.into_iter().map(|(_, idx)| idx));
    out
}

/// Selects oldest buff indices to evict to satisfy `BUFF_LIMIT` and `DEBUFF_RESERVED_SLOTS`
/// (`EffectStore.js::enforceSlotLimits`).
pub fn select_slot_evictions(effects: &[EffectStackMeta<'_>]) -> Vec<usize> {
    let ordered = ordered_effect_indices(effects);
    let debuff_count = ordered
        .iter()
        .filter(|&&idx| effects[idx].kind == EffectKind::Debuff)
        .count();
    let allowed_buffs = BUFF_LIMIT.saturating_sub(debuff_count.saturating_sub(DEBUFF_RESERVED_SLOTS));
    let counted: Vec<usize> = ordered
        .into_iter()
        .filter(|&idx| included_in_buff_count(&effects[idx]))
        .collect();
    let excess = counted.len().saturating_sub(allowed_buffs);
    counted.into_iter().take(excess).collect()
}

/// Limits packet-visible effects to `capacity` via circular overwrite (`EffectStore.js::limitPacketEffects`).
pub fn limit_packet_effects<T: Clone>(effects: &[T], capacity: usize) -> Vec<T> {
    if capacity == 0 {
        return Vec::new();
    }
    if effects.len() <= capacity {
        return effects.to_vec();
    }
    let mut visible = effects[..capacity].to_vec();
    for (i, item) in effects[capacity..].iter().enumerate() {
        visible[i % capacity] = item.clone();
    }
    visible
}

/// Canonical C4 `HP_REGEN_UP` skill ids exempt from generic stack displacement.
pub const HP_REGEN_UP_SKILL_IDS: [u32; 3] = [1044, 2139, 4326];

/// Canonical stack-family -> primary stat key mapping used by `resolve_effect_stack_order`.
pub const STACK_FAMILY_ORDER_STATS: [(&str, &str); 6] = [
    ("SpeedUp", "runSpdAdd"),
    ("pAtk", "pAtkMul"),
    ("pDef", "pDefMul"),
    ("pAtkSpeedUp", "pAtkSpdMul"),
    ("mAtkSpeedUp", "castSpdMul"),
    ("mAtk", "mAtkMul"),
];

/// Whether a target may reflect incoming skills (`effect.damage_reflection`): raid bosses never reflect skills.
#[inline]
pub fn skill_reflect_allowed(is_raid_boss: bool) -> bool {
    !is_raid_boss
}

/// Pure C4 skill-reflection probability check (`effect.damage_reflection`).
#[inline]
pub fn skill_reflects(chance_pct: f64, roll: f64) -> bool {
    chance_pct.is_finite() && roll.is_finite() && chance_pct > 0.0 && roll * 100.0 < chance_pct
}

/// Pure C4 residence regeneration rate multiplier (`regen.posture_residence`).
#[inline]
pub fn residence_regen_rate(base_rate: f64, hall_pct: f64, castle_pct: f64) -> f64 {
    if !base_rate.is_finite() || base_rate <= 0.0 {
        return 0.0;
    }
    let h = if hall_pct.is_finite() && hall_pct > 0.0 {
        hall_pct
    } else {
        0.0
    };
    let c = if castle_pct.is_finite() && castle_pct > 0.0 {
        castle_pct
    } else {
        0.0
    };
    base_rate * (1.0 + (h + c) / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_displacement_enforces_cancel_lesser_effect_and_slot_limits() {
        let m1 = EffectStackMeta {
            key: "might",
            id: 1068,
            level: 1,
            kind: EffectKind::Buff,
            toggle: false,
            stack_family: Some("pAtk"),
            stack_order: 1.08,
            sequence: 1,
        };
        let m3 = EffectStackMeta {
            key: "might",
            id: 1068,
            level: 3,
            kind: EffectKind::Buff,
            toggle: false,
            stack_family: Some("pAtk"),
            stack_order: 1.15,
            sequence: 2,
        };
        // Stronger replaces weaker
        assert_eq!(check_effect_displacement(&[m1.clone()], &m3), Some(vec![0]));
        // Negative control: weaker cannot displace stronger
        assert_eq!(check_effect_displacement(&[m3.clone()], &m1), None);
        // Equal stack_order refreshes (family match)
        assert_eq!(check_effect_displacement(&[m1.clone()], &m1), Some(vec![0]));
        // Non-matching family does not displace
        let other_fam = EffectStackMeta {
            key: "shield",
            id: 1040,
            level: 1,
            kind: EffectKind::Buff,
            toggle: false,
            stack_family: Some("pDef"),
            stack_order: 1.08,
            sequence: 3,
        };
        assert_eq!(check_effect_displacement(&[m1.clone()], &other_fam), Some(vec![]));

        // Equal-order debuff refreshes; strictly higher order blocks
        let d1 = EffectStackMeta {
            key: "slow",
            id: 1160,
            level: 1,
            kind: EffectKind::Debuff,
            toggle: false,
            stack_family: Some("SpeedDown"),
            stack_order: 1.0,
            sequence: 4,
        };
        let d2 = EffectStackMeta { level: 2, stack_order: 2.0, sequence: 5, ..d1.clone() };
        assert_eq!(check_effect_displacement(&[d1.clone()], &d1), Some(vec![0]));
        assert_eq!(check_effect_displacement(&[d2.clone()], &d1), None);
        assert_eq!(check_effect_displacement(&[d1.clone()], &d2), Some(vec![0]));

        // No stack_family: matches by key; lower blocks, equal refreshes, higher replaces, mismatch keeps.
        let k1 = EffectStackMeta { key: "poison", stack_family: None, level: 1, ..d1.clone() };
        let k2 = EffectStackMeta { key: "poison", stack_family: None, level: 2, ..d1.clone() };
        let k_other = EffectStackMeta { key: "bleed", stack_family: None, level: 1, ..d1.clone() };
        assert_eq!(check_effect_displacement(&[k2.clone()], &k1), None);
        assert_eq!(check_effect_displacement(&[k1.clone()], &k1), Some(vec![0]));
        assert_eq!(check_effect_displacement(&[k1.clone()], &k2), Some(vec![0]));
        assert_eq!(check_effect_displacement(&[k1.clone()], &k_other), Some(vec![]));
        let cost_p1 = EffectStackMeta { key: "mental_shield", stack_family: None, level: 141, ..d1.clone() };
        let power_p1 = EffectStackMeta { key: "mental_shield", stack_family: None, level: 101, ..d1.clone() };
        let power_p30 = EffectStackMeta { key: "mental_shield", stack_family: None, level: 130, ..d1.clone() };
        assert_eq!(check_effect_displacement(&[cost_p1.clone()], &power_p30), Some(vec![0]));
        assert_eq!(check_effect_displacement(&[power_p30], &cost_p1), None);
        assert_eq!(check_effect_displacement(&[cost_p1], &power_p1), Some(vec![0]));

        // Slot limit: 21 counted buffs evicts oldest (index 0)
        let mut buffs = Vec::new();
        for i in 0..21u32 {
            buffs.push(EffectStackMeta {
                key: "b",
                id: 1000 + i,
                level: 1,
                kind: EffectKind::Buff,
                toggle: false,
                stack_family: None,
                stack_order: 1.0,
                sequence: u64::from(i + 1),
            });
        }
        assert_eq!(select_slot_evictions(&buffs), vec![0]);
    }

    #[test]
    fn stat_modifiers_and_npc_effect_adjusted_match_js() {
        let mut mods = EffectStatModifiers::default();
        mods.apply_stat("pAtkMul", 1.08);
        mods.apply_stat("pDefMul", 1.08);
        mods.apply_stat("runSpdAdd", 20.0);
        mods.apply_stat("expMul", 0.22);
        assert!((mods.p_atk_mul - 1.08).abs() < 1e-12);
        assert!((mods.p_def_mul - 1.08).abs() < 1e-12);
        assert_eq!(mods.run_spd_add, 20.0);
        assert!((mods.exp_mul - 0.22).abs() < 1e-12);

        // Cat The Cat A: base pAtk=53.4233694157268 * 1.08 = 57.6972... -> 58
        assert_eq!(npc_effect_adjusted(53.4233694157268, 0.0, 1.08, false), 58.0);
        assert_eq!(npc_effect_adjusted(120.0, 20.0, 1.0, true), 140.0);
    }

    #[test]
    fn target_pvp_race_vuln_and_resist_stat_keys_accumulate_by_js_rules() {
        let mut mods = EffectStatModifiers::default();
        // Multiplicative keys multiply (EffectStats.multiplier).
        mods.apply_stat("pAtkUndeadMul", 1.3);
        mods.apply_stat("pAtkUndeadMul", 1.2);
        mods.apply_stat("pAtk-animals", 1.5);
        mods.apply_stat("pAtk-monsters", 1.5);
        mods.apply_stat("pAtk-mcreatures", 1.5);
        mods.apply_stat("pAtk-dragons", 1.5);
        mods.apply_stat("pAtk-giants", 1.5);
        mods.apply_stat("pAtk-insects", 1.5);
        mods.apply_stat("pAtk-plants", 1.5);
        mods.apply_stat("bowWpnVuln", 0.84);
        mods.apply_stat("bowWpnVuln", 0.5);
        mods.apply_stat("bluntWpnVuln", 1.1);
        mods.apply_stat("daggerWpnVuln", 0.7);
        mods.apply_stat("fireVuln", 1.2);
        mods.apply_stat("waterVuln", 1.3);
        mods.apply_stat("windVuln", 1.4);
        mods.apply_stat("earthVuln", 1.5);
        mods.apply_stat("holyVuln", 0.8);
        mods.apply_stat("darkVuln", 0.9);
        mods.apply_stat("pvpPhysDmg", 1.05);
        mods.apply_stat("pvpPhysDmg", 1.02);
        mods.apply_stat("pvpPhysSkillsDmg", 1.05);
        mods.apply_stat("pvpMagicalDmg", 1.05);
        // Additive resist keys sum (EffectStats.add), including duplicates.
        mods.apply_stat("bleedResist", 30.0);
        mods.apply_stat("bleedResist", 10.0);
        mods.apply_stat("poisonResist", 40.0);
        mods.apply_stat("rootResist", 50.0);
        mods.apply_stat("sleepResist", 60.0);
        mods.apply_stat("mentalResist", 70.0);
        mods.apply_stat("stunResist", 20.0);
        mods.apply_stat("cancelResist", 5.0);
        mods.apply_stat("cancelAdd", -18.0);
        mods.apply_stat("cancelAdd", -25.0);
        mods.apply_stat("fireResist", 15.0);
        mods.apply_stat("waterResist", 16.0);
        mods.apply_stat("windResist", 17.0);
        mods.apply_stat("earthResist", 18.0);
        mods.apply_stat("holyResist", 19.0);
        mods.apply_stat("darkResist", 20.0);
        // Non-finite values are ignored like every other stat key.
        mods.apply_stat("pvpPhysDmg", f64::NAN);
        mods.apply_stat("stunResist", f64::INFINITY);

        assert!((mods.p_atk_undead_mul - 1.56).abs() < 1e-12);
        assert!((mods.p_atk_animals_mul - 1.5).abs() < 1e-12);
        assert!((mods.p_atk_monsters_mul - 1.5).abs() < 1e-12);
        assert!((mods.p_atk_mcreatures_mul - 1.5).abs() < 1e-12);
        assert!((mods.p_atk_dragons_mul - 1.5).abs() < 1e-12);
        assert!((mods.p_atk_giants_mul - 1.5).abs() < 1e-12);
        assert!((mods.p_atk_insects_mul - 1.5).abs() < 1e-12);
        assert!((mods.p_atk_plants_mul - 1.5).abs() < 1e-12);
        assert!((mods.bow_wpn_vuln_mul - 0.42).abs() < 1e-12);
        assert!((mods.blunt_wpn_vuln_mul - 1.1).abs() < 1e-12);
        assert!((mods.dagger_wpn_vuln_mul - 0.7).abs() < 1e-12);
        assert!((mods.fire_vuln_mul - 1.2).abs() < 1e-12);
        assert!((mods.water_vuln_mul - 1.3).abs() < 1e-12);
        assert!((mods.wind_vuln_mul - 1.4).abs() < 1e-12);
        assert!((mods.earth_vuln_mul - 1.5).abs() < 1e-12);
        assert!((mods.holy_vuln_mul - 0.8).abs() < 1e-12);
        assert!((mods.dark_vuln_mul - 0.9).abs() < 1e-12);
        assert!((mods.pvp_phys_dmg_mul - 1.071).abs() < 1e-12);
        assert!((mods.pvp_phys_skills_dmg_mul - 1.05).abs() < 1e-12);
        assert!((mods.pvp_magical_dmg_mul - 1.05).abs() < 1e-12);
        assert_eq!(mods.bleed_resist, 40.0);
        assert_eq!(mods.poison_resist, 40.0);
        assert_eq!(mods.root_resist, 50.0);
        assert_eq!(mods.sleep_resist, 60.0);
        assert_eq!(mods.mental_resist, 70.0);
        assert_eq!(mods.stun_resist, 20.0);
        assert_eq!(mods.cancel_resist, 5.0);
        assert_eq!(mods.cancel_add, -43.0);
        let mut gear = EffectStatModifiers::default();
        gear.apply_stat("atkReuseMul", 0.8);
        gear.apply_stat("magicalMpConsumeRateMul", 1.15);
        gear.apply_stat("gainHpMul", 1.04);
        gear.apply_stat("bleedVuln", 0.2);
        gear.apply_stat("poisonVuln", 0.8);
        gear.apply_stat("sleepVuln", 0.3);
        gear.apply_stat("rootVuln", 0.3);
        gear.apply_stat("stunVuln", 0.5);
        gear.apply_stat("paralyzeVuln", 0.5);
        assert!((gear.atk_reuse_mul - 0.8).abs() < 1e-12);
        assert!((gear.magic_mp_consume_mul - 1.15).abs() < 1e-12);
        assert!((gear.gain_hp_mul - 1.04).abs() < 1e-12);
        assert!((gear.trait_vuln_mul("bleedvuln") - 0.2).abs() < 1e-12);
        assert!((gear.trait_vuln_mul("poisonvuln") - 0.8).abs() < 1e-12);
        assert!((gear.trait_vuln_mul("sleepvuln") - 0.3).abs() < 1e-12);
        assert!((gear.trait_vuln_mul("rootvuln") - 0.3).abs() < 1e-12);
        assert!((gear.trait_vuln_mul("stunvuln") - 0.5).abs() < 1e-12);
        assert!((gear.trait_vuln_mul("paralyzevuln") - 0.5).abs() < 1e-12);
        assert_eq!(mods.fire_resist, 15.0);
        assert_eq!(mods.water_resist, 16.0);
        assert_eq!(mods.wind_resist, 17.0);
        assert_eq!(mods.earth_resist, 18.0);
        assert_eq!(mods.holy_resist, 19.0);
        assert_eq!(mods.dark_resist, 20.0);

        let snapshot = crate::DamageModifierStats::from_modifiers(&mods);
        assert!((snapshot.p_atk_undead_mul - 1.56).abs() < 1e-12);
        assert!((snapshot.target_vuln_mul("darkVuln") - 0.9).abs() < 1e-12);
        assert_eq!(snapshot.target_vuln_mul("stunVuln"), 1.0);
        assert_eq!(snapshot.attacker_bonus_mul("pAtk-insects"), 1.5);
        assert_eq!(snapshot.attacker_bonus_mul("pAtkUndeadMul"), 1.56);
        assert_eq!(snapshot.attacker_bonus_mul("unrelated"), 1.0);
        assert!((snapshot.pvp_damage_mul(crate::PvpDamageKind::Melee) - 1.071).abs() < 1e-12);
        assert!((snapshot.pvp_damage_mul(crate::PvpDamageKind::Magic) - 1.05).abs() < 1e-12);
    }

    #[test]
    fn impairments_split_physical_mute_from_auto_attacks() {
        // Positive control: Stun disables move, auto-attack, and casting.
        let mut stunned = EffectImpairments::default();
        stunned.absorb_control("stun", "shock");
        assert!(stunned.disabled);
        assert!(!can_move(&stunned));
        assert!(!can_attack(&stunned));
        assert!(!can_cast(&stunned, true));
        assert!(!can_cast(&stunned, false));
        assert!(!can_use_basic_action(&stunned));

        // Curse of Doom (1336): magicMute + physicalMute silences skills but
        // must NOT freeze normal auto-attacks or monster chase AI (#193).
        let mut doomed = EffectImpairments::default();
        doomed.absorb_control("curse_of_doom", "mute");
        doomed.absorb_bool_stat("magicMute", true);
        doomed.absorb_bool_stat("physicalMute", true);
        assert!(!doomed.disabled);
        assert!(can_move(&doomed));
        assert!(can_attack(&doomed), "physicalMute must allow normal auto-attacks");
        assert!(!can_cast(&doomed, true));
        assert!(!can_cast(&doomed, false));

        // Shield Slam (353): physicalMute only blocks physical skills; magic
        // skills and auto-attacks remain available.
        let mut phys_mute = EffectImpairments::default();
        phys_mute.absorb_control("physical_mute", "mute");
        phys_mute.absorb_bool_stat("physicalMute", true);
        assert!(can_attack(&phys_mute));
        assert!(can_cast(&phys_mute, true));
        assert!(!can_cast(&phys_mute, false));

        // Root blocks travel only; Sleep disables auto-attack, movement and casts.
        let mut rooted = EffectImpairments::default();
        rooted.absorb_control("root", "root");
        assert!(!can_move(&rooted));
        assert!(can_attack(&rooted));
        assert!(can_cast(&rooted, true));

        let mut asleep = EffectImpairments::default();
        asleep.absorb_control("sleep", "sleep");
        assert!(!can_move(&asleep));
        assert!(!can_attack(&asleep));
        assert!(!can_cast(&asleep, true));

        // Silence key blocks all casts; magicMute alone leaves physical skills usable.
        let mut silence = EffectImpairments::default();
        silence.absorb_control("silence", "silence");
        assert!(can_attack(&silence));
        assert!(!can_cast(&silence, true));
        assert!(!can_cast(&silence, false));

        let mut magic_mute = EffectImpairments::default();
        magic_mute.absorb_bool_stat("magicMute", true);
        assert!(can_cast(&magic_mute, false));
        assert!(!can_cast(&magic_mute, true));

        // Immobile stops locomotion but not attacking/casting.
        let mut immobile = EffectImpairments::default();
        immobile.absorb_bool_stat("immobile", true);
        assert!(!can_move(&immobile));
        assert!(can_attack(&immobile));
        assert!(can_cast(&immobile, true));

        let mut vamp = EffectStatModifiers::default();
        assert_eq!(vamp.effective_absorb_dam(), 0.0);
        vamp.apply_stat("absorbDam", 3.0);
        vamp.apply_stat("absorbDam", 6.0);
        vamp.apply_stat("absorbDamMul", 1.02);
        assert!((vamp.effective_absorb_dam() - 9.18).abs() < 1e-12);
        vamp.apply_stat("absorbDam", f64::NAN);
        vamp.apply_stat("absorbDamMul", f64::INFINITY);
        assert!((vamp.effective_absorb_dam() - 9.18).abs() < 1e-12);
        vamp.absorb_dam = f64::NAN;
        assert_eq!(vamp.effective_absorb_dam(), 0.0);
        vamp.absorb_dam = -5.0;
        assert_eq!(vamp.effective_absorb_dam(), 0.0);
        vamp.absorb_dam = 4.0;
        vamp.absorb_dam_mul = f64::INFINITY;
        assert_eq!(vamp.effective_absorb_dam(), 4.0);
        vamp.absorb_dam_mul = -2.0;
        assert_eq!(vamp.effective_absorb_dam(), 0.0);
        assert!(is_effect_active(None, 1000));
        assert!(!is_effect_active(Some(999), 1000));
        assert!(!is_effect_active(Some(1000), 1000));
        assert!(is_effect_active(Some(1001), 1000));
        assert!(should_persist_effect_all(Some(1001), 1000));
        assert!(!should_persist_effect_all(Some(1000), 1000));
        assert_eq!(cubic_slots(0), 1);
        assert_eq!(cubic_slots(1), 2);
        assert_eq!(cubic_slots(2), 3);
        assert_eq!(cubic_slots(3), 4);
        assert_eq!(cubic_slots(5), 6);
        assert_eq!(cubic_slots(-1), 1);
        assert_eq!(cubic_slots_capped(0), 1);
        assert_eq!(cubic_slots_capped(1), 2);
        assert_eq!(cubic_slots_capped(2), 3);
        assert_eq!(cubic_slots_capped(3), 3);
        assert_eq!(cubic_slots_capped(5), 3);
        assert_eq!(cubic_slots_capped(-1), 1);
        assert_eq!(life_cubic_heal_chance_pct(1.0), 0);
        assert_eq!(life_cubic_heal_chance_pct(0.85), 13);
        assert_eq!(life_cubic_heal_chance_pct(0.60), 13);
        assert_eq!(life_cubic_heal_chance_pct(0.59), 33);
        assert_eq!(life_cubic_heal_chance_pct(0.30), 33);
        assert_eq!(life_cubic_heal_chance_pct(0.29), 53);
        assert_eq!(life_cubic_heal_chance_pct(-0.1), 0);
        assert_eq!(life_cubic_heal_chance_pct(f64::NAN), 0);
    }

    #[test]
    fn fake_death_gates_all_permissions_without_setting_disabled() {
        let mut imp = EffectImpairments {
            fake_death: true,
            ..Default::default()
        };
        assert!(!imp.disabled);
        assert!(!can_attack(&imp));
        assert!(!can_move(&imp));
        assert!(!can_cast(&imp, false));
        assert!(!can_cast(&imp, true));
        assert!(!can_use_basic_action(&imp));

        imp.fake_death = false;
        assert!(can_attack(&imp));
        assert!(can_move(&imp));
        assert!(can_cast(&imp, false));
        assert!(can_cast(&imp, true));
        assert!(can_use_basic_action(&imp));
    }
}

/// Whether an effect with optional expiry timestamp is active at `now_ms`.
///
/// Effects without an expiry (`None`, e.g., toggles) remain active; timed
/// effects expire inclusively at `expires_at_ms <= now_ms`.
#[inline]
pub fn is_effect_active(expires_at_ms: Option<u64>, now_ms: u64) -> bool {
    expires_at_ms.is_none_or(|exp| exp > now_ms)
}

/// Canonical field order for persist-all serialized effect rows (`effect.expiry_persistence`).
pub const PERSISTED_EFFECT_FIELDS: &[&str] = &[
    "key",
    "id",
    "level",
    "type",
    "name",
    "category",
    "stackFamily",
    "stackOrder",
    "dispellable",
    "toggle",
    "toggleActive",
    "toggleMpDrain",
    "stats",
    "conditionalStats",
    "expiresAt",
    "periodic",
    "sequence",
];

/// Chronicle 4 hard cap on simultaneously active cubics per character
/// (Cubic Mastery skill 143 has max level 2 in C4 data).
pub const MAX_CUBIC_SLOTS: i32 = 3;

/// Number of active cubic slots granted by Cubic Mastery (skill 143).
/// Mirrors `C4Spec.Summons.cubicSlots` (`max(1, mastery143Level + 1)`) for
/// conformance parity; runtime enforces the C4 cap of 3 via [`cubic_slots_capped`].
#[inline]
pub fn cubic_slots(mastery_143_level: i32) -> i32 {
    1_i32.saturating_add(mastery_143_level.max(0))
}

/// Number of active cubic slots allowed at Chronicle 4 runtime, capping
/// [`cubic_slots`] at [`MAX_CUBIC_SLOTS`] (`3`).
#[inline]
pub fn cubic_slots_capped(mastery_143_level: i32) -> i32 {
    cubic_slots(mastery_143_level).min(MAX_CUBIC_SLOTS)
}

/// Chronicle 4 Life Cubic action skill ID (Cubic Heal).
pub const CUBIC_HEAL_SKILL_ID: i32 = 4051;

/// Action skill specification for a Chronicle 4 cubic type (`1..=8`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubicActionSpec {
    pub action_skill_id: i32,
    pub power: f64,
    pub buff_duration_ms: u64,
}

/// Returns the C4 cubic action skill specification for cubic type `1..=8`,
/// cubic level (`1..`), and random index (used by Phantom Cubic `5`).
#[inline]
pub fn cubic_action_spec(cubic_id: i16, level: i32, roll_idx: usize) -> Option<CubicActionSpec> {
    let idx = usize::try_from(level.max(1).saturating_sub(1)).unwrap_or(0);
    let pick = |arr: &[f64]| arr.get(idx).or_else(|| arr.last()).copied().unwrap_or(0.0);
    let (action_skill_id, power, buff_duration_ms) = match cubic_id {
        1 => (4049, pick(&[26.0, 31.0, 36.0, 41.0, 45.0, 48.0, 51.0, 54.0]), 0),
        2 => (4050, pick(&[29.0, 33.0, 39.0, 43.0, 46.0, 50.0, 53.0]), 0),
        3 => (CUBIC_HEAL_SKILL_ID, pick(&[201.0, 241.0, 281.0, 314.0, 339.0, 361.0, 382.0]), 0),
        4 => (4052, 70.0, 30_000),
        5 => {
            let sid = match roll_idx % 3 {
                0 => 4053,
                1 => 4054,
                _ => 4055,
            };
            (sid, 80.0, 120_000)
        }
        6 => (4164, 15.0, 120_000),
        7 => (4165, pick(&[77.0, 77.0, 77.0, 94.0, 94.0, 108.0, 108.0, 118.0, 118.0]), 15_000),
        8 => (4166, 80.0, 9_000),
        _ => return None,
    };
    Some(CubicActionSpec {
        action_skill_id,
        power,
        buff_duration_ms,
    })
}

/// Chronicle 4 Life Cubic (skill 4051) activation chance (%) for a target HP
/// fraction in `[0.0, 1.0)`: `<30% -> 53%`, `30%..60% -> 33%`, `60%..100% -> 13%`.
/// Full HP (`>= 1.0`), negative, or non-finite values return `0`.
#[inline]
pub fn life_cubic_heal_chance_pct(hp_ratio: f64) -> u32 {
    if !hp_ratio.is_finite() || hp_ratio < 0.0 || hp_ratio >= 1.0 {
        0
    } else if hp_ratio < 0.30 {
        53
    } else if hp_ratio < 0.60 {
        33
    } else {
        13
    }
}

/// Whether an effect is eligible for persist-all serialization at `now_ms`
/// (`effect.expiry_persistence` target policy).
#[inline]
pub fn should_persist_effect_all(expires_at_ms: Option<u64>, now_ms: u64) -> bool {
    is_effect_active(expires_at_ms, now_ms)
}

/// Wall-clock state for a periodic effect tick (`HOT`, `MANA_HOT`, `DoT`,
/// `MANA_DOT`) scheduled at fixed intervals without catch-up bursts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PeriodicTick {
    pub interval_ms: u64,
    pub remaining: u32,
    pub amount: f64,
    pub next_at_ms: u64,
}

impl PeriodicTick {
    /// Advances one due tick, returning its amount and whether ticks remain.
    /// Like a delayed JS `setInterval`, a stalled tick fires once and the next
    /// one is scheduled a full interval out (no catch-up burst).
    #[inline]
    pub fn fire(&mut self, now_ms: u64) -> (f64, bool) {
        let amount = self.amount;
        self.remaining = self.remaining.saturating_sub(1);
        self.next_at_ms = now_ms.saturating_add(self.interval_ms.max(1));
        (amount, self.remaining > 0)
    }
}

/// Periodic effect channel simulated by [`simulate_periodic_effect_schedule`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeriodicEffectKind {
    Dot,
    Hot,
    ManaDot,
    ManaHot,
}

/// Simulates a `dot` / `hot` / `manaDot` / `manaHot` periodic tick schedule over
/// `elapsed_ms` using [`PeriodicTick::fire`] (single source of truth).
/// For `Dot`, delegates per-tick HP loss to `dot_damage(hp, amount, kills)`.
/// Returns `(ticks_fired, final_value)`.
#[allow(clippy::too_many_arguments)]
pub fn simulate_periodic_effect_schedule(
    kind: PeriodicEffectKind,
    count: u32,
    interval_ms: u64,
    elapsed_ms: u64,
    amount: f64,
    current: f64,
    max: f64,
    kills: bool,
    mut dot_damage: impl FnMut(f64, f64, bool) -> f64,
) -> (u32, f64) {
    if count == 0
        || !amount.is_finite()
        || amount <= 0.0
        || !current.is_finite()
        || !max.is_finite()
    {
        return (0, current);
    }
    let step = interval_ms.max(1);
    let mut tick = PeriodicTick {
        interval_ms: step,
        remaining: count,
        amount,
        next_at_ms: step,
    };
    let mut fired = 0u32;
    let mut val = current;
    // Walk exact due timestamps while remaining > 0 and elapsed_ms >= next_at_ms.
    while tick.remaining > 0 && tick.next_at_ms <= elapsed_ms {
        let prev_due = tick.next_at_ms;
        let (delta, more) = tick.fire(prev_due);
        fired = fired.saturating_add(1);
        val = match kind {
            PeriodicEffectKind::Dot => val - dot_damage(val, delta, kills),
            PeriodicEffectKind::ManaDot => (val - delta).max(0.0),
            PeriodicEffectKind::Hot | PeriodicEffectKind::ManaHot => (val + delta).min(max),
        };
        // Guard against u64::MAX saturation spinning on remaining ticks.
        if !more || tick.next_at_ms == prev_due {
            break;
        }
    }
    (fired, val)
}

/// Simulates a HOT / MANA_HOT periodic tick schedule over `elapsed_ms`, firing
/// at most once per `interval_ms` step and clamping the running vital to `max`.
/// Returns `(ticks_fired, final_value)`.
pub fn simulate_periodic_heal_schedule(
    count: u32,
    interval_ms: u64,
    elapsed_ms: u64,
    amount: f64,
    current: f64,
    max: f64,
) -> (u32, f64) {
    simulate_periodic_effect_schedule(
        PeriodicEffectKind::Hot,
        count,
        interval_ms,
        elapsed_ms,
        amount,
        current,
        max,
        false,
        |_, _, _| 0.0,
    )
}

#[cfg(test)]
mod periodic_tick_tests {
    use super::*;

    fn test_dot_damage(hp: f64, damage: f64, kills: bool) -> f64 {
        let dealt = if damage.is_finite() { damage.max(0.0) } else { 0.0 };
        if kills {
            dealt
        } else {
            dealt.min(hp - 1.0).max(0.0)
        }
    }

    #[test]
    fn periodic_tick_schedule_fires_once_per_interval_and_clamps() {
        assert_eq!(
            simulate_periodic_heal_schedule(7, 2000, 14000, 16.0, 50.0, 100.0),
            (7, 100.0)
        );
        assert_eq!(
            simulate_periodic_heal_schedule(7, 2000, 2500, 16.0, 50.0, 100.0),
            (1, 66.0)
        );
        assert_eq!(
            simulate_periodic_heal_schedule(4, 5000, 20000, 15.0, 10.0, 100.0),
            (4, 70.0)
        );
        assert_eq!(
            simulate_periodic_heal_schedule(3, 1000, 100000, 10.0, 10.0, 100.0),
            (3, 40.0)
        );
        // DoT floor, kills=true, ManaDot, and no-tick-leaves-value-unchanged.
        assert_eq!(
            simulate_periodic_effect_schedule(
                PeriodicEffectKind::Dot, 10, 3000, 30000, 18.0, 50.0, 500.0, false, test_dot_damage
            ),
            (10, 1.0)
        );
        assert_eq!(
            simulate_periodic_effect_schedule(
                PeriodicEffectKind::Dot, 10, 3000, 3000, 30.0, 20.0, 500.0, true, test_dot_damage
            ),
            (1, -10.0)
        );
        assert_eq!(
            simulate_periodic_effect_schedule(
                PeriodicEffectKind::ManaDot, 4, 3000, 9000, 15.0, 100.0, 100.0, false, test_dot_damage
            ),
            (3, 55.0)
        );
        assert_eq!(
            simulate_periodic_heal_schedule(5, 3000, 1000, 20.0, 120.0, 100.0),
            (0, 120.0)
        );
        // u64::MAX saturation guard does not spin past the saturated step.
        let (fired_max, _) = simulate_periodic_heal_schedule(10, u64::MAX, u64::MAX, 10.0, 0.0, 100.0);
        assert_eq!(fired_max, 1);
        // Negative controls: stalled single poll advances next_at_ms to now + interval (no burst),
        // and zero count / negative amount fires 0 ticks.
        let mut t = PeriodicTick {
            interval_ms: 1000,
            remaining: 3,
            amount: 10.0,
            next_at_ms: 1000,
        };
        assert_eq!(t.fire(100_000), (10.0, true));
        assert_eq!(t.remaining, 2);
        assert_eq!(t.next_at_ms, 101_000);
        assert_eq!(
            simulate_periodic_heal_schedule(0, 1000, 10000, 10.0, 10.0, 100.0),
            (0, 10.0)
        );
        assert_eq!(
            simulate_periodic_heal_schedule(3, 1000, 10000, -5.0, 10.0, 100.0),
            (0, 10.0)
        );
    }

    #[test]
    fn gain_mp_accumulates_additively() {
        let mut mods = EffectStatModifiers::default();
        assert_eq!(mods.gain_mp, 0.0);
        mods.apply_stat("gainMp", 22.0);
        mods.apply_stat("gainMp", 5.0);
        mods.apply_stat("gainMp", f64::NAN);
        assert_eq!(mods.gain_mp, 27.0);
    }

    #[test]
    fn breath_and_fall_modifiers_accumulate_and_ignore_non_finite() {
        let mut mods = EffectStatModifiers::default();
        assert_eq!(mods.breath_add, 0.0);
        assert_eq!(mods.breath_mul, 1.0);
        assert_eq!(mods.fall_add, 0.0);
        assert_eq!(mods.fall_mul, 1.0);

        mods.apply_stat("breathAdd", 180_000.0);
        mods.apply_stat("breathAdd", 200_000.0);
        mods.apply_stat("breathMul", 1.2);
        mods.apply_stat("fallAdd", -60.0);
        mods.apply_stat("fallMul", 0.6);
        mods.apply_stat("fallMul", 0.7);
        mods.apply_stat("breathAdd", f64::NAN);
        mods.apply_stat("breathMul", f64::INFINITY);
        mods.apply_stat("fallAdd", f64::NEG_INFINITY);
        mods.apply_stat("fallMul", f64::NAN);

        assert_eq!(mods.breath_add, 380_000.0);
        assert!((mods.breath_mul - 1.2).abs() < 1e-12);
        assert_eq!(mods.fall_add, -60.0);
        assert!((mods.fall_mul - 0.42).abs() < 1e-12);
    }

    #[test]
    fn petrification_blocks_damage_and_fear_flees_away() {
        let mut pet = EffectImpairments::default();
        pet.absorb_control("petrification", "paralyze");
        assert!(pet.disabled && pet.petrified);
        assert!(!can_take_damage(&pet));
        assert!(!can_attack(&pet));
        assert!(!can_move(&pet));
        assert!(!can_cast(&pet, false));
        assert!(can_take_damage(&EffectImpairments::default()));

        let (fx, fy) = fear_flee_destination(10.0, 20.0, 10.0, 10.0, 100.0);
        assert!((fx - 10.0).abs() < 1e-9 && (fy - 120.0).abs() < 1e-9);
        let (sx, sy) = fear_flee_destination(5.0, 5.0, 5.0, 5.0, 50.0);
        assert!((sx - 55.0).abs() < 1e-9 && (sy - 5.0).abs() < 1e-9);
    }

    #[test]
    fn mp_consume_rate_splits_dance_and_song_buckets() {
        let mut mods = EffectStatModifiers::default();
        mods.apply_stat("danceMpConsumeRate", 0.8);
        assert!((mods.dance_mp_consume_mul - 0.8).abs() < 1e-12);
        assert!((mods.song_mp_consume_mul - 1.0).abs() < 1e-12);
        mods.apply_stat("songMpConsumeRate", 0.7);
        assert!((mods.song_mp_consume_mul - 0.7).abs() < 1e-12);
        mods.apply_stat("musicMpConsumeRate", 0.5);
        assert!((mods.dance_mp_consume_mul - 0.4).abs() < 1e-12);
        assert!((mods.song_mp_consume_mul - 0.35).abs() < 1e-12);
    }
}
