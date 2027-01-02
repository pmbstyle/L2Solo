//! Matchup inputs shared by visible pulls and economic hunting decisions.
//! Only known skills, actual gear, living pets or usable summons enter them.
use super::living_world::BotState;
use crate::data_loader::{LoadedWorldData, NpcTemplate};
use l2_cold_world_core::{hit_rules, mob_action, npc_choice};
use l2_hot_combat_core::{DamageModifierStats as Mods, DamageTrait, WeaponKind};
use l2_matchup_core::{AttackerProfile, BotAttackSkill, CombatView, NpcRecord, PetSustain};
use l2_world_data::NpcCombatSkill;

fn vulnerabilities(m: &Mods) -> [f64; 9] {
    [
        m.bow_wpn_vuln_mul,
        m.blunt_wpn_vuln_mul,
        m.dagger_wpn_vuln_mul,
        m.fire_vuln_mul,
        m.water_vuln_mul,
        m.wind_vuln_mul,
        m.earth_vuln_mul,
        m.holy_vuln_mul,
        m.dark_vuln_mul,
    ]
}

fn weapon_index(weapon: WeaponKind) -> u8 {
    match weapon {
        WeaponKind::Bow => 1,
        WeaponKind::Blunt | WeaponKind::BigBlunt => 2,
        WeaponKind::Knife => 3,
        _ => 0,
    }
}

pub(super) fn profile(b: &BotState, hp: f64, mp: f64) -> Option<AttackerProfile> {
    let p = b.profile.as_ref()?;
    let m = &p.modifiers;
    let weapon = weapon_index(p.weapon);
    let skills = p
        .tactics
        .attacks
        .iter()
        .filter(|a| a.forecast(b, hp, mp))
        .map(|a| {
            let s = a.skill;
            let vuln_idx = match s.trait_kind {
                DamageTrait::Fire => 4,
                DamageTrait::Water => 5,
                DamageTrait::Wind => 6,
                DamageTrait::Earth => 7,
                DamageTrait::Holy => 8,
                DamageTrait::Dark => 9,
                DamageTrait::Bow => 1,
                DamageTrait::Dagger => 3,
                _ if !s.magic => weapon,
                _ => 0,
            };
            BotAttackSkill {
                magic: s.magic,
                blow: a.conditions.blow.is_some(),
                area: a.conditions.area.is_some(),
                undead_only: a.conditions.undead,
                soulshot: false,
                spiritshot: false,
                blessed_spiritshot: false,
                rolls_magic_level: s.rolls_magic,
                vuln_idx,
                power: a.power(hp, b.max_hp),
                skill_crit_rate: super::tactics::blow::critical(a, p.stats.dex),
                blow_land_chance: a.conditions.blow.map_or(1., |spec| {
                    super::tactics::blow::forecast(spec, b, p.stats.dex)
                }),
                magic_level: s.magic_level,
                level_depend: s.level_depend,
                delay_ms: a.ms.max(1) as f64,
                reuse_sec: (a.reuse as f64 / 1000.).max(0.25),
                mp_cost: s.mp_cost,
                solo_score: f64::NAN,
            }
        })
        .collect();
    // Use remaining resources. Do not promise a shot or the benefit of a
    // future heal when the cast and its supplies have not been reserved.
    Some(AttackerProfile {
        level: b.level as f64,
        max_hp: b.max_hp,
        whole_bar_max_hp: hp,
        hp_effective: hp,
        p_def: p.stats.p_def,
        m_def: p.stats.m_def,
        accur: p.accuracy,
        evasion: p.evasion,
        attacker: p.stats,
        defender: p.stats,
        normal_swing_ms: p.swing_ms.max(1) as f64,
        normal_soulshot: false,
        is_bow: weapon == 1,
        // BotTargetMatchup.channels only excludes a mage's normal attack.
        // Archers and self-healers can also sit for MP and keep swinging.
        is_mage: b.role == "mage",
        servitor: false,
        solo_damage_receiver: true,
        survival_known: true,
        sits_for_mana_normal_only: !p.tactics.caster && p.tactics.sits_for_mana(false),
        has_solo_attack_scores: false,
        in_whole_bar: true,
        weapon_vuln_idx: weapon,
        attack_reach: p.attack_range,
        summon_cast_sec: 0.,
        // The older JS estimate treats reflected damage as prevention.
        // C4 deals the full hit and returns damage separately.
        reflect_dam: 0.,
        pet_sustain: None,
        attacker_bonus: [
            m.p_atk_undead_mul,
            m.p_atk_animals_mul,
            m.p_atk_monsters_mul,
            m.p_atk_mcreatures_mul,
            m.p_atk_dragons_mul,
            m.p_atk_giants_mul,
            m.p_atk_insects_mul,
            m.p_atk_plants_mul,
        ],
        defender_vuln: vulnerabilities(m),
        max_mp: b.max_mp,
        mp_reserve: 0.,
        default_spendable_mp: mp,
        potion_line_hp: 0.,
        skills,
    })
}

/// The same owner's remaining MP funds pet heals. A speculative summon
/// contributes nothing for a necromancer without a confirmed corpse.
pub(super) fn pet_profile(
    world: &LoadedWorldData,
    b: &BotState,
    now: u64,
) -> Option<AttackerProfile> {
    let kit = b.profile.as_ref()?.tactics.servitors.as_deref()?;
    let (n, hp, cast_ms, mp) = if let Some(p) = b.servitor.as_ref().filter(|p| p.alive()) {
        let n = world.npc_templates.get(&p.npc)?;
        (n, p.hp, p.arrives.saturating_sub(now as i64).max(0), b.mp)
    } else {
        if kit.corpse {
            return None;
        }
        let spell = kit.choose(false, b.hp, b.mp, |id| b.buffs.available(id, now))?;
        let n = world.npc_templates.get(&spell.npc)?;
        (n, n.max_hp, spell.ms, b.mp - spell.mp)
    };
    pet_stats(b, n, hp, cast_ms, mp)
}

pub(super) fn pet_stats(
    b: &BotState,
    n: &NpcTemplate,
    hp: f64,
    cast_ms: i64,
    mp: f64,
) -> Option<AttackerProfile> {
    let kit = b.profile.as_ref()?.tactics.servitors.as_deref()?;
    let stats = CombatView {
        p_atk: n.p_atk,
        p_atk_rnd: n.p_atk_rnd,
        m_atk: n.m_atk,
        crit_rate: n.crit,
        crit_damage_mul: 1.,
        crit_damage_add: 0.,
        m_crit_rate: 0.,
        p_def: n.p_def.max(1.),
        m_def: n.m_def.max(1.),
        shield_p_def: 0.,
        shield_rate: 0.,
        dex: n.base_dex as f64,
    };
    let heal = kit.heals.first().map(|s| PetSustain {
        amount: l2_cold_world_core::hit_rules::calc_heal_amount(s.power, false, false),
        mp: s.mp,
        cast_ms: s.ms as f64,
        reuse_ms: s.reuse as f64,
        owner_mp: mp.max(0.),
    });
    Some(AttackerProfile {
        level: n.level as f64,
        max_hp: n.max_hp,
        whole_bar_max_hp: hp,
        hp_effective: hp,
        p_def: stats.p_def,
        m_def: stats.m_def,
        accur: n.combat_accuracy(),
        evasion: n.combat_evasion(),
        attacker: stats,
        defender: stats,
        normal_swing_ms: crate::game_server::bots::servitors::swing(n) as f64,
        normal_soulshot: false,
        is_bow: false,
        is_mage: false,
        servitor: true,
        solo_damage_receiver: false,
        survival_known: true,
        sits_for_mana_normal_only: false,
        has_solo_attack_scores: false,
        in_whole_bar: true,
        weapon_vuln_idx: 0,
        attack_reach: n.atk_radius.max(40) as f64,
        summon_cast_sec: cast_ms as f64 / 1000.,
        reflect_dam: 0.,
        pet_sustain: heal,
        attacker_bonus: [1.; 8],
        defender_vuln: [1.; 9],
        max_mp: n.max_mp,
        mp_reserve: 0.,
        default_spendable_mp: 0.,
        potion_line_hp: 0.,
        skills: Vec::new(),
    })
}

/// Read one shared snapshot for the safety check and the actual fight.
/// Pack pressure and temporary effects are applied to a copy by the fight.
pub(super) struct Monster<'a> {
    pub skills: &'a [NpcCombatSkill],
    pub explicit_ai: u8,
    pub weapon: u8,
    pub stats: hit_rules::CombatView,
    pub reflect: f64,
    pub absorb: f64,
}

pub(super) fn monster<'a>(world: &'a LoadedWorldData, t: &NpcTemplate) -> Monster<'a> {
    let (shield_p_def, shield_rate) = t.shield_defense(world);
    let extra = world.npc_effect_traits.combat(t.self_id);
    let weapon = crate::game_server::damage_modifiers::npc_weapon_kind(world, t);
    Monster {
        skills: world
            .npc_combat_skills
            .get(&t.self_id)
            .map_or(&[], |list| list.as_ref()),
        explicit_ai: npc_choice::parse_npc_ai_type(world.npc_ai_type(t.self_id)),
        weapon: weapon_index(weapon),
        stats: hit_rules::CombatView {
            p_atk: t.p_atk,
            p_atk_rnd: t.p_atk_rnd,
            m_atk: t.m_atk,
            p_def: t.p_def.max(1.),
            m_def: t.m_def.max(1.),
            crit_rate: t.crit,
            crit_damage_mul: extra.crit_damage,
            crit_damage_add: 0.,
            m_crit_rate: t.magic_crit_rate(),
            dex: t.base_dex as f64,
            shield_p_def,
            shield_rate,
        },
        reflect: extra.reflect,
        absorb: extra.absorb,
    }
}

pub(super) fn npc(world: &LoadedWorldData, t: &NpcTemplate) -> NpcRecord {
    let mob = monster(world, t);
    let vuln = vulnerabilities(&t.passive_damage_modifiers);
    let bow = mob.weapon == 1;
    let (melee_only, damage, _) = mob_action::derive_damage_skills(
        mob.skills,
        t.cast_spd.max(1) as f64,
        t.atk_spd.max(1) as f64,
        t.atk_radius as f64,
        mob.explicit_ai,
        mob.weapon,
    );
    let race_idx = match l2_hot_combat_core::race_stat(&t.race) {
        Some("pAtk-animals") => 1,
        Some("pAtk-monsters") => 2,
        Some("pAtk-mcreatures") => 3,
        Some("pAtk-dragons") => 4,
        Some("pAtk-giants") => 5,
        Some("pAtk-insects") => 6,
        Some("pAtk-plants") => 7,
        _ => 0,
    };
    let p = mob.stats.p_def;
    let m = mob.stats.m_def;
    NpcRecord {
        huntable: true,
        level: t.level as f64,
        max_hp: t.effective_max_hp(),
        p_atk: t.p_atk,
        m_atk: t.m_atk,
        p_def: p,
        base_p_def: p,
        eff_base_p_def: p,
        m_def: m,
        base_m_def: m,
        eff_base_m_def: m,
        accur: t.combat_accuracy(),
        evasion: t.combat_evasion(),
        crit_rate: mob.stats.crit_rate,
        crit_damage_mul: mob.stats.crit_damage_mul,
        m_crit_rate: mob.stats.m_crit_rate,
        shield_p_def: mob.stats.shield_p_def,
        shield_rate: mob.stats.shield_rate,
        mob_weapon_vuln_idx: mob.weapon,
        dex: t.base_dex as f64,
        atk_radius: t.atk_radius as f64,
        run_spd: t.run_spd as f64,
        melee_ms: mob_action::mob_attack_ms(t.atk_spd.max(1) as f64, bow),
        melee_only,
        is_bow: bow,
        undead: t.undead,
        race_idx,
        vuln,
        max_vuln: vuln.into_iter().fold(1., f64::max),
        skills: damage,
        ..NpcRecord::unhuntable()
    }
}
