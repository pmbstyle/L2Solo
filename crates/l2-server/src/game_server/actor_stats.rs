//! Shared C4 stat calculation. No world-store reads or packet construction.
use super::{f64_to_i32, stat_sources::StatSourceAdditions};
use crate::{data_loader::LoadedWorldData, persistence::CharacterRecord};

/// Most C4 shields specify defence but omit the standard block chance.
pub(super) fn effective_shield_rate(rate: f64) -> f64 {
    if rate > 0.0 { rate } else { l2_hot_combat_core::DEFAULT_SHIELD_RATE }
}

pub(super) fn rules_weapon_kind_id(kind: &str) -> u8 {
    let lower = kind.trim().to_ascii_lowercase();
    match lower.as_str() {
        "weapon.sword" => l2_c4_rules_core::WEAPON_KIND_SWORD,
        "weapon.blunt" => l2_c4_rules_core::WEAPON_KIND_BLUNT,
        "weapon.knife" => l2_c4_rules_core::WEAPON_KIND_KNIFE,
        "weapon.bow" => l2_c4_rules_core::WEAPON_KIND_BOW,
        "weapon.greatsword" | "weapon.bigsword" => l2_c4_rules_core::WEAPON_KIND_GREAT_SWORD,
        "weapon.dual" => l2_c4_rules_core::WEAPON_KIND_DUAL,
        "weapon.fist" => l2_c4_rules_core::WEAPON_KIND_FIST,
        "weapon.dualfist" => l2_c4_rules_core::WEAPON_KIND_DUAL_FIST,
        "weapon.pole" => l2_c4_rules_core::WEAPON_KIND_POLE,
        "weapon.etc" => l2_c4_rules_core::WEAPON_KIND_ETC,
        _ if lower.contains("bow") => l2_c4_rules_core::WEAPON_KIND_BOW,
        _ => l2_c4_rules_core::WEAPON_KIND_OTHER,
    }
}

pub(super) struct ActorStats {
    pub combat: l2_hot_combat_core::PlayerCombatStats,
    pub base: [i32; 6],
    pub effective: [i32; 6],
    pub max_hp: f64,
    pub max_mp: f64,
    pub max_cp: f64,
    pub regen: (f64, f64, f64),
}

pub(super) fn calculate(
    ch: &CharacterRecord,
    world_data: &LoadedWorldData,
    additions: &StatSourceAdditions,
    use_computed_stats: bool,
    mounted: Option<(i32, i32)>,
) -> ActorStats {
    let mods = &additions.mods;
    let class_u32 = ch.class_id as u32;
    let tmpl = world_data
        .static_world
        .get_class_template(class_u32)
        .or_else(|| world_data.static_world.get_class_template(0));
    let motion = world_data
        .class_motion
        .get(&class_u32)
        .or_else(|| world_data.class_motion.get(&0));
    let (base_str, base_dex, base_con, base_int, base_wit, base_men) = tmpl
        .map(|t| {
            (
                f64_to_i32(t.base_str),
                f64_to_i32(t.base_dex),
                f64_to_i32(t.base_con),
                f64_to_i32(t.base_int),
                f64_to_i32(t.base_wit),
                f64_to_i32(t.base_men),
            )
        })
        .unwrap_or((40, 30, 43, 21, 11, 25));

    let base_p_atk = tmpl.map(|t| t.p_atk).unwrap_or(4.0);
    let base_m_atk = tmpl.map(|t| t.m_atk).unwrap_or(6.0);
    let base_p_def = tmpl.map(|t| t.p_def).unwrap_or(80.0);
    let base_m_def = tmpl.map(|t| t.m_def).unwrap_or(41.0);
    let base_crit = tmpl.map(|t| t.crit).unwrap_or(40.0);
    let base_atk_spd = tmpl.map(|t| t.atk_spd).unwrap_or(300.0);

    let mut weapon_equipped = false;
    let mut weapon_kind = l2_hot_combat_core::WeaponKind::Unarmed;
    let mut weapon_p_atk = 0.0;
    let mut weapon_p_atk_rnd = 0.0;
    let mut weapon_m_atk = 0.0;
    let mut weapon_atk_spd = 0.0;
    let mut weapon_crit = 0.0;
    let mut weapon_accur = 0.0;
    let mut weapon_attack_range = 0.0;
    let mut weapon_reuse_delay = 1500.0;
    let mut head_p_def = None;
    let mut chest_p_def = None;
    let mut pants_p_def = None;
    let mut full_armor_p_def = None;
    let mut hands_p_def = None;
    let mut feet_p_def = None;
    let mut underwear_p_def = None;
    let mut cloak_p_def = None;
    let mut shield_p_def = 0.0;
    let mut shield_rate = 0.0;
    let mut neck_m_def = None;
    let mut ear_r_m_def = None;
    let mut ear_l_m_def = None;
    let mut ring_r_m_def = None;
    let mut ring_l_m_def = None;
    let mut armor_evasion = 0.0;

    for item in &ch.items {
        if item.equipped {
            if let Some(it) = world_data.static_world.get_item(item.self_id) {
                let kind_str = world_data
                    .static_world
                    .get_item_meta(item.self_id)
                    .map(|m| m.kind.as_str())
                    .unwrap_or("");
                // Mirror JS `Item.isWeapon()` (kind contains 'Weapon'); class1 == 0 also covers
                // jewelry, so the weapon slots are the only non-kind fallback.
                if kind_str.contains("Weapon") || item.slot == 7 || item.slot == 14 {
                    let enchant_lv = i32::from(item.enchant.max(0));
                    let kind_id = rules_weapon_kind_id(kind_str);
                    let patk_bonus = l2_c4_rules_core::enchant_stat_bonus(
                        true,
                        true,
                        item.self_id,
                        kind_id,
                        it.slot,
                        it.rank_code,
                        enchant_lv,
                        it.p_atk,
                        it.m_atk,
                    );
                    let matk_bonus = l2_c4_rules_core::enchant_stat_bonus(
                        true,
                        false,
                        item.self_id,
                        kind_id,
                        it.slot,
                        it.rank_code,
                        enchant_lv,
                        it.p_atk,
                        it.m_atk,
                    );
                    weapon_equipped = true;
                    weapon_kind = l2_hot_combat_core::WeaponKind::from_kind_str(kind_str);
                    weapon_p_atk = it.p_atk + f64::from(patk_bonus);
                    weapon_p_atk_rnd = it.p_atk_rnd;
                    weapon_m_atk = it.m_atk + f64::from(matk_bonus);
                    weapon_atk_spd = it.atk_spd;
                    weapon_crit = it.crit;
                    weapon_accur = it.accur;
                    weapon_attack_range = it.attack_range;
                    if it.reuse_delay > 0.0 {
                        weapon_reuse_delay = it.reuse_delay;
                    }
                } else {
                    let def_bonus = f64::from(l2_c4_rules_core::armor_enchant_def_bonus(
                        i32::from(item.enchant.max(0)),
                    ));
                    armor_evasion += it.evasion;
                    match item.slot {
                        0 => underwear_p_def = Some(it.p_def + def_bonus),
                        1 => ear_r_m_def = Some(it.m_def + def_bonus),
                        2 => ear_l_m_def = Some(it.m_def + def_bonus),
                        3 => neck_m_def = Some(it.m_def + def_bonus),
                        4 => ring_r_m_def = Some(it.m_def + def_bonus),
                        5 => ring_l_m_def = Some(it.m_def + def_bonus),
                        6 => head_p_def = Some(it.p_def + def_bonus),
                        8 => {
                            shield_p_def = it.p_def + def_bonus;
                            shield_rate = effective_shield_rate(it.shield_rate);
                        }
                        9 => hands_p_def = Some(it.p_def + def_bonus),
                        10 => chest_p_def = Some(it.p_def + def_bonus),
                        11 => pants_p_def = Some(it.p_def + def_bonus),
                        12 => feet_p_def = Some(it.p_def + def_bonus),
                        13 => cloak_p_def = Some(it.p_def + def_bonus),
                        15 => full_armor_p_def = Some(it.p_def + def_bonus),
                        _ => {}
                    }
                }
            }
        }
    }

    let eff_str = l2_hot_combat_core::apply_base_stat_mod(base_str, mods.str_add, mods.str_mul);
    let eff_dex = l2_hot_combat_core::apply_base_stat_mod(base_dex, mods.dex_add, mods.dex_mul);
    let eff_con = l2_hot_combat_core::apply_base_stat_mod(base_con, mods.con_add, mods.con_mul);
    let eff_int = l2_hot_combat_core::apply_base_stat_mod(base_int, mods.int_add, mods.int_mul);
    let eff_wit = l2_hot_combat_core::apply_base_stat_mod(base_wit, mods.wit_add, mods.wit_mul);
    let eff_men = l2_hot_combat_core::apply_base_stat_mod(base_men, mods.men_add, mods.men_mul);

    // C4 revitalize-curve regeneration per second, before the hot-world posture
    // state multiplier (seated 1.5 / moving 0.7 / idle 1.1).
    let (hp_regen_per_s, mp_regen_per_s, cp_regen_per_s) = if use_computed_stats {
        super::stat_sources::player_regen_per_second(world_data, ch.level, eff_con, eff_men, mods)
    } else {
        (0.0, 0.0, 0.0)
    };

    let tmpl_walk_speed = motion.map(|m| m.walk_speed).unwrap_or(80).max(1);
    let tmpl_run_speed = motion.map(|m| m.run_speed).unwrap_or(115).max(1);
    let (tmpl_walk_speed, tmpl_run_speed) = mounted.unwrap_or((tmpl_walk_speed, tmpl_run_speed));
    let tmpl_swim_speed = motion.map(|m| m.swim_speed).unwrap_or(50).max(1);
    let is_spellcaster = matches!(ch.class_id, 10..=17 | 25..=30 | 38..=43 | 49..=52 | 94..=98 | 103..=105 | 110..=112 | 115..=116);

    let mut combat = l2_hot_combat_core::compute_player_combat_stats_with_effects(
        &l2_hot_combat_core::PlayerGearInputs {
            level: ch.level,
            is_spellcaster,
            base_str,
            base_dex,
            base_con,
            base_int,
            base_wit,
            base_men,
            tmpl_p_atk: base_p_atk,
            tmpl_m_atk: base_m_atk,
            tmpl_p_def: base_p_def,
            tmpl_m_def: base_m_def,
            tmpl_crit: base_crit,
            tmpl_atk_spd: base_atk_spd,
            tmpl_walk_spd: tmpl_walk_speed,
            tmpl_run_spd: tmpl_run_speed,
            tmpl_swim_spd: tmpl_swim_speed,
            weapon_equipped,
            weapon_kind,
            weapon_p_atk,
            weapon_p_atk_rnd,
            weapon_m_atk,
            weapon_atk_spd,
            weapon_crit,
            weapon_accur,
            weapon_attack_range,
            weapon_reuse_delay,
            head_p_def,
            chest_p_def,
            pants_p_def,
            full_armor_p_def,
            hands_p_def,
            feet_p_def,
            underwear_p_def,
            cloak_p_def,
            shield_p_def,
            shield_rate,
            neck_m_def,
            ear_r_m_def,
            ear_l_m_def,
            ring_r_m_def,
            ring_l_m_def,
            armor_evasion,
        },
        mods,
    );
    let (base_calc_max_hp, base_calc_max_mp, base_calc_max_cp) =
        world_data.vitals_for_stats(class_u32, ch.level.max(1) as u32, eff_con, eff_men);
    let calc_max_hp = (base_calc_max_hp * mods.max_hp_mul + mods.max_hp_add).max(1.0);
    combat.gear_reflect_skill_magic = additions.gear_reflect_skill_magic;
    combat.gear_reflect_skill_physic = additions.gear_reflect_skill_physic;
    let calc_max_mp = ((base_calc_max_mp + additions.armor_bonus_mp) * mods.max_mp_mul
        + mods.max_mp_add)
        .max(1.0);
    let eff_max_cp = (base_calc_max_cp * mods.max_cp_mul + mods.max_cp_add).max(0.0);

    ActorStats {
        combat,
        base: [base_str, base_dex, base_con, base_int, base_wit, base_men],
        effective: [eff_str, eff_dex, eff_con, eff_int, eff_wit, eff_men],
        max_hp: calc_max_hp,
        max_mp: calc_max_mp,
        max_cp: eff_max_cp,
        regen: (hp_regen_per_s, mp_regen_per_s, cp_regen_per_s),
    }
}
