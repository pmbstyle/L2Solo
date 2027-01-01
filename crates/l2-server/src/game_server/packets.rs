//! Wire-packet builders for character lists, user info, items and char info.

use super::*;

/// C4 UserInfo relation field bit set for a clan leader (JS UserInfo
/// `(isLeader ? 0x40 : 0) | siege`); RelationChanged uses its own 0x40/0x80 mask.
const USER_INFO_RELATION_LEADER: i32 = 0x40;

/// JS `SendPacket.writeD` truncates fractional numbers toward zero
/// (`Buffer.writeInt32LE`). `UserInfo` writes several unrounded collective
/// stats directly, so match that conversion when packing wire ints.
fn js_wire_d_i32(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    value.trunc().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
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

pub(super) fn build_paperdoll(items: &[crate::persistence::ItemRecord]) -> [PaperdollSlot; PAPERDOLL_SLOTS] {
    let mut paperdoll = [PaperdollSlot::default(); PAPERDOLL_SLOTS];
    let mut best_id = [i64::MIN; PAPERDOLL_SLOTS];
    let mut alldress = PaperdollSlot::default();
    let mut best_alldress_id = i64::MIN;

    for item in items {
        if !item.equipped {
            continue;
        }
        if item.slot == l2_items_core::paperdoll::SLOT_ALLDRESS {
            if item.id > best_alldress_id {
                best_alldress_id = item.id;
                alldress = PaperdollSlot {
                    id: item.id as i32,
                    self_id: item.self_id as i32,
                    enchant: item.enchant,
                };
            }
            continue;
        }
        let Ok(slot) = usize::try_from(item.slot) else {
            continue;
        };
        if slot >= PAPERDOLL_SLOTS {
            continue;
        }
        if item.id > best_id[slot] {
            best_id[slot] = item.id;
            paperdoll[slot] = PaperdollSlot {
                id: item.id as i32,
                self_id: item.self_id as i32,
                enchant: item.enchant,
            };
        }
    }

    // Slot 14 is two-handed weapon; suppress left-hand shield slot 8 if both are marked equipped.
    if paperdoll[14].id != 0 && paperdoll[8].id != 0 {
        paperdoll[8] = PaperdollSlot::default();
    }
    // Slot 15 is full-body armor; mirror onto chest slot 10 for wire display.
    if paperdoll[15].id != 0 {
        paperdoll[10] = paperdoll[15];
    }
    // Slot 17 is all-dress (Formal Wear); mirror onto chest slot 10 and clear slots 6..=15.
    if alldress.id != 0 {
        for slot in &mut paperdoll[6..=15] {
            *slot = PaperdollSlot::default();
        }
        paperdoll[10] = alldress;
    }

    paperdoll
}

pub(super) fn weapon_enchant_effect(paperdoll: &[PaperdollSlot; PAPERDOLL_SLOTS]) -> i32 {
    let slot = if paperdoll[7].id != 0 {
        paperdoll[7]
    } else {
        paperdoll[14]
    };
    if slot.id != 0 && slot.enchant >= 4 {
        i32::from(slot.enchant.min(127))
    } else {
        0
    }
}

pub(super) fn build_char_select_packet(username: &str, store: &WorldStore) -> Vec<u8> {
    let chars = store.characters_for_account(username);
    let mut names = Vec::with_capacity(chars.len());
    let mut usernames = Vec::with_capacity(chars.len());
    let mut ints = vec![0i32; chars.len() * CHAR_SELECT_INT_STRIDE];
    let mut f64s = vec![0.0f64; chars.len() * CHAR_SELECT_F64_STRIDE];

    for (idx, ch) in chars.iter().enumerate() {
        names.push(ch.name.as_str());
        usernames.push(ch.username.as_str());

        let bi = idx * CHAR_SELECT_INT_STRIDE;
        let bf = idx * CHAR_SELECT_F64_STRIDE;
        let paperdoll = build_paperdoll(&ch.items);
        let weapon_id = if paperdoll[7].id != 0 {
            paperdoll[7].id
        } else {
            paperdoll[14].id
        };
        let weapon_self_id = if paperdoll[7].self_id != 0 {
            paperdoll[7].self_id
        } else {
            paperdoll[14].self_id
        };

        ints[bi] = ch.id as i32;
        ints[bi + 1] = ch.sex;
        ints[bi + 2] = ch.race;
        ints[bi + 3] = ch.class_id;
        ints[bi + 4] = ch.loc_x;
        ints[bi + 5] = ch.loc_y;
        ints[bi + 6] = ch.loc_z;
        ints[bi + 7] = bounded_i64_to_i32(ch.sp);
        ints[bi + 8] = bounded_i64_to_i32(ch.exp);
        ints[bi + 9] = ch.level;
        ints[bi + 10] = ch.karma;

        for s in 0..14 {
            ints[bi + 11 + s] = paperdoll[s].id;
            ints[bi + 27 + s] = paperdoll[s].self_id;
        }
        ints[bi + 25] = weapon_id;
        ints[bi + 26] = paperdoll[16].id;
        ints[bi + 41] = weapon_self_id;
        ints[bi + 42] = paperdoll[16].self_id;
        ints[bi + 43] = ch.hair;
        ints[bi + 44] = ch.hair_color;
        ints[bi + 45] = ch.face;
        ints[bi + 46] = weapon_enchant_effect(&paperdoll);

        f64s[bf] = ch.hp;
        f64s[bf + 1] = ch.mp;
        f64s[bf + 2] = ch.max_hp;
        f64s[bf + 3] = ch.max_mp;
    }

    encode_char_select_info(&names, &usernames, &ints, &f64s)
}

pub(super) fn build_char_selected_packet(
    ch: &CharacterRecord,
    world_data: &LoadedWorldData,
    wall_ms: u64,
) -> Vec<u8> {
    let tmpl = world_data
        .static_world
        .get_class_template(ch.class_id as u32)
        .or_else(|| world_data.static_world.get_class_template(0));

    let (base_int, base_str, base_con, base_men, base_dex, base_wit) = tmpl
        .map(|t| {
            (
                f64_to_i32(t.base_int),
                f64_to_i32(t.base_str),
                f64_to_i32(t.base_con),
                f64_to_i32(t.base_men),
                f64_to_i32(t.base_dex),
                f64_to_i32(t.base_wit),
            )
        })
        .unwrap_or((21, 40, 43, 25, 30, 11));

    let game_minute = ((wall_ms / 10_000) % 1440) as i32;
    let mut ints = [0i32; CHAR_SELECTED_INTS_LEN];
    ints[0] = ch.id as i32;
    ints[1] = bounded_i64_to_i32(ch.clan_id); // clan_id
    ints[2] = ch.sex;
    ints[3] = ch.race;
    ints[4] = ch.class_id;
    ints[5] = 1; // is_active
    ints[6] = ch.loc_x;
    ints[7] = ch.loc_y;
    ints[8] = ch.loc_z;
    ints[9] = bounded_i64_to_i32(ch.sp);
    ints[10] = bounded_i64_to_i32(ch.exp);
    ints[11] = ch.level;
    ints[12] = ch.karma;
    ints[13] = ch.pk;
    ints[14] = base_int;
    ints[15] = base_str;
    ints[16] = base_con;
    ints[17] = base_men;
    ints[18] = base_dex;
    ints[19] = base_wit;
    ints[20] = game_minute;

    encode_char_selected(&ints, ch.hp, ch.mp, &ch.name, &ch.title)
}

/// C4 inventory capacity matching `InventoryLimits.capacity(race, expandLevel)`.
pub(super) fn inventory_limit(race: i32, expand_inventory_level: i32) -> i32 {
    crate::warehouse_limits::inventory_capacity(race, expand_inventory_level) as i32
}

#[cfg(test)]
pub(super) fn build_user_info_and_view(
    ch: &CharacterRecord,
    world_data: &LoadedWorldData,
    expand_inventory_level: i32,
) -> (Vec<u8>, PlayerActorView) {
    build_user_info_and_view_with_stats(ch, world_data, expand_inventory_level, false)
}

pub(super) fn build_user_info_and_view_with_stats(
    ch: &CharacterRecord,
    world_data: &LoadedWorldData,
    expand_inventory_level: i32,
    use_computed_stats: bool,
) -> (Vec<u8>, PlayerActorView) {
    build_user_info_and_view_with_posture(
        ch,
        world_data,
        expand_inventory_level,
        use_computed_stats,
        0,
        false,
        false,
    )
}

pub(super) fn build_user_info_and_view_with_posture(
    ch: &CharacterRecord,
    world_data: &LoadedWorldData,
    expand_inventory_level: i32,
    use_computed_stats: bool,
    private_store_type: u8,
    seated: bool,
    walking: bool,
) -> (Vec<u8>, PlayerActorView) {
    let default_mods = l2_hot_combat_core::EffectStatModifiers::default();
    let (pkt, view, _, _, _) = build_user_info_and_view_with_effects(
        ch,
        world_data,
        expand_inventory_level,
        use_computed_stats,
        private_store_type,
        seated,
        &default_mods,
        0,
        walking,
    );
    (pkt, view)
}

/// Runtime player stat/packet inputs beyond the persisted character record:
/// active effects (conditional stats, HP thresholds), posture/movement state,
/// the build clock used to ignore expired effects, and the PvP flag.
#[derive(Clone, Copy)]
pub(super) struct PlayerStatContext<'a> {
    pub expand_inventory_level: i32,
    pub use_computed_stats: bool,
    pub private_store_type: u8,
    pub seated: bool,
    pub walking: bool,
    pub moving: bool,
    pub mods: &'a l2_hot_combat_core::EffectStatModifiers,
    pub abnormal_mask: u32,
    pub effects: &'a [super::effects::ActiveEffect],
    pub now_ms: u64,
    pub pvp_flag: i32,
    /// Active-siege relation bits (0x200 participant / 0x400 attacker) for the
    /// UserInfo relation field, computed from the live CastleState and position.
    pub siege_relation: i32,
    /// C4 Noblesse and active Hero aura flags encoded into UserInfo/CharInfo.
    pub is_noble: bool,
    pub is_hero: bool,
    /// Authoritative game-clock night flag (`None` falls back to wall clock).
    pub is_night: Option<bool>,
    /// Mounted NPC template id (`0` = unmounted, `12526..=12528` = Strider, `12621` = Wyvern).
    pub mount_npc_id: i32,
    /// Active cubic type ids (1..=8) serialized in UserInfo/CharInfo.
    pub cubics: &'a [i16],
}

fn mount_wire_fields(mount_npc_id: i32) -> (i32, i32) {
    // encode_user_info / encode_char_info already add the 1_000_000 C4 NPC offset.
    if mount_npc_id == l2_siege_core::rules::WYVERN_NPC_ID {
        (2, mount_npc_id)
    } else if mount_npc_id > 0 {
        (1, mount_npc_id)
    } else {
        (0, 0)
    }
}

/// Base `(walk_speed, run_speed)` for a mounted Strider (`12526..=12528`) or
/// Wyvern (`12621`), read from `pet_catalog` with canonical C4 fallbacks.
fn mounted_base_speeds(
    world_data: &LoadedWorldData,
    mount_npc_id: i32,
    level: i32,
) -> Option<(i32, i32)> {
    if mount_npc_id <= 0 {
        return None;
    }
    let npc_u32 = u32::try_from(mount_npc_id).ok()?;
    let run_spd = world_data
        .pet_catalog
        .stats_for(npc_u32, level)
        .map(|s| s.run_spd)
        .filter(|&r| r > 0)
        .or(match npc_u32 {
            12526..=12528 => Some(187),
            12621 => Some(220),
            _ => None,
        })?;
    Some(((run_spd * 2 / 3).max(1), run_spd))
}

/// Backwards-compatible wrapper for static callers without active effects.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_user_info_and_view_with_effects(
    ch: &CharacterRecord,
    world_data: &LoadedWorldData,
    expand_inventory_level: i32,
    use_computed_stats: bool,
    private_store_type: u8,
    seated: bool,
    mods: &l2_hot_combat_core::EffectStatModifiers,
    abnormal_mask: u32,
    walking: bool,
) -> (Vec<u8>, PlayerActorView, f64, f64, f64) {
    build_user_info_and_view_with_effects_and_pvp(
        ch,
        world_data,
        expand_inventory_level,
        use_computed_stats,
        private_store_type,
        seated,
        mods,
        abnormal_mask,
        walking,
        0,
    )
}

/// Backwards-compatible PvP-flagged wrapper for static callers without active
/// effects (e.g. PvP flag refresh and peace-zone tests).
#[allow(clippy::too_many_arguments)]
pub(super) fn build_user_info_and_view_with_effects_and_pvp(
    ch: &CharacterRecord,
    world_data: &LoadedWorldData,
    expand_inventory_level: i32,
    use_computed_stats: bool,
    private_store_type: u8,
    seated: bool,
    mods: &l2_hot_combat_core::EffectStatModifiers,
    abnormal_mask: u32,
    walking: bool,
    pvp_flag: i32,
) -> (Vec<u8>, PlayerActorView, f64, f64, f64) {
    let ctx = PlayerStatContext {
        expand_inventory_level,
        use_computed_stats,
        private_store_type,
        seated,
        walking,
        moving: false,
        mods,
        abnormal_mask,
        effects: &[],
        now_ms: 0,
        pvp_flag,
        siege_relation: 0,
        is_noble: false,
        is_hero: false,
        is_night: None,
        mount_npc_id: 0,
        cubics: &[],
    };
    build_user_info_and_view_with_context(ch, world_data, &ctx)
}

/// Builds UserInfo (0x04), PlayerActorView, and effective max HP/MP/CP from the
/// character record plus the full runtime stat context (active-effect
/// conditional stats, movement/posture situation and clan display fields).
pub(super) fn build_user_info_and_view_with_context(
    ch: &CharacterRecord,
    world_data: &LoadedWorldData,
    ctx: &PlayerStatContext<'_>,
) -> (Vec<u8>, PlayerActorView, f64, f64, f64) {
    let expand_inventory_level = ctx.expand_inventory_level;
    let use_computed_stats = ctx.use_computed_stats;
    let private_store_type = ctx.private_store_type;
    let seated = ctx.seated;
    let walking = ctx.walking;
    let mods = ctx.mods;
    let abnormal_mask = ctx.abnormal_mask;
    let pvp_flag = ctx.pvp_flag;
    let class_u32 = ch.class_id as u32;
    let tmpl = world_data
        .static_world
        .get_class_template(class_u32)
        .or_else(|| world_data.static_world.get_class_template(0));
    let motion = world_data
        .class_motion
        .get(&class_u32)
        .or_else(|| world_data.class_motion.get(&0));

    // Everything that feeds the collective stats beyond active effects:
    // passive skills, armor sets, equipment item skills, weapon SAs and the
    // Expertise grade penalty (CalculateStats.js + EffectStats.js).
    let (additions, hp_condition_thresholds, has_movement_conditioned_stats, gear_stats) =
        if use_computed_stats {
            let resolved = super::stat_sources::resolve_stat_additions_with_effects_and_night(
                world_data,
                ch,
                mods,
                ctx.effects,
                ctx.now_ms,
                seated,
                walking,
                ctx.moving,
                ctx.is_night,
            );
            let gear_stats = super::stat_sources::compute_non_effect_multipliers(
                world_data,
                ch,
                &resolved.situation,
            );
            let thresholds = super::stat_sources::hp_condition_thresholds_with_effects(
                world_data,
                ch,
                &resolved.situation,
                ctx.effects,
                ctx.now_ms,
            );
            let movement = super::stat_sources::has_movement_conditioned_stats(
                world_data,
                ch,
                ctx.effects,
                ctx.now_ms,
            );
            (resolved.additions, thresholds, movement, gear_stats)
        } else {
            (
                super::stat_sources::StatSourceAdditions {
                    mods: *mods,
                    armor_bonus_mp: 0.0,
                    weight_penalty: 0,
                    gear_reflect_skill_magic: 0.0,
                    gear_reflect_skill_physic: 0.0,
                },
                Vec::new(),
                false,
                super::stat_sources::GearCombatMultipliers::default(),
            )
        };
    let mods = &additions.mods;

    let paperdoll = build_paperdoll(&ch.items);
    let weapon_id = if paperdoll[7].id != 0 {
        paperdoll[7].id
    } else {
        paperdoll[14].id
    };
    let weapon_self_id = if paperdoll[7].self_id != 0 {
        paperdoll[7].self_id
    } else {
        paperdoll[14].self_id
    };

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

    let p_atk = tmpl.map(|t| t.p_atk).unwrap_or(4.0);
    let m_atk = tmpl.map(|t| t.m_atk).unwrap_or(6.0);
    let p_def = tmpl.map(|t| t.p_def).unwrap_or(80.0);
    let m_def = tmpl.map(|t| t.m_def).unwrap_or(41.0);
    let crit = tmpl.map(|t| t.crit).unwrap_or(40.0);
    let atk_spd = tmpl.map(|t| t.atk_spd).unwrap_or(300.0);
    let cast_spd = tmpl.map(|t| t.cast_spd).unwrap_or(333.0);
    let base_p_atk = tmpl.map(|t| t.p_atk).unwrap_or(4.0);
    let base_m_atk = tmpl.map(|t| t.m_atk).unwrap_or(6.0);
    let base_p_def = tmpl.map(|t| t.p_def).unwrap_or(80.0);
    let base_m_def = tmpl.map(|t| t.m_def).unwrap_or(41.0);
    let base_crit = tmpl.map(|t| t.crit).unwrap_or(40.0);
    let base_atk_spd = tmpl.map(|t| t.atk_spd).unwrap_or(300.0);

    let total_load = super::stat_sources::total_item_load(world_data, ch);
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
                    let def_bonus =
                        f64::from(l2_c4_rules_core::armor_enchant_def_bonus(i32::from(
                            item.enchant.max(0),
                        )));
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
                            shield_rate = if it.shield_rate > 0.0 {
                                it.shield_rate
                            } else {
                                l2_hot_combat_core::DEFAULT_SHIELD_RATE
                            };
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

    let (tmpl_walk_speed, tmpl_run_speed) =
        if let Some((mwalk, mrun)) = mounted_base_speeds(world_data, ctx.mount_npc_id, ch.level) {
            (mwalk, mrun)
        } else {
            (
                motion.map(|m| m.walk_speed).unwrap_or(80).max(1),
                motion.map(|m| m.run_speed).unwrap_or(115).max(1),
            )
        };
    let tmpl_swim_speed = motion.map(|m| m.swim_speed).unwrap_or(50).max(1);
    let max_load = if use_computed_stats {
        (world_data.max_load_for_con(eff_con) * mods.max_load_mul) + mods.max_load_add
    } else {
        motion.map(|m| m.max_load).unwrap_or(69000.0)
    };
    let (radius, size) = motion
        .map(|m| m.collision_for_sex(ch.sex))
        .unwrap_or_else(|| if ch.sex == 1 { (8.0, 23.5) } else { (9.0, 23.0) });
    let is_crafter = i32::from(motion.map(|m| m.is_crafter).unwrap_or(false));
    let is_spellcaster = matches!(
        ch.class_id,
        10..=17 | 25..=30 | 38..=43 | 49..=52 | 94..=98 | 103..=105 | 110..=112 | 115..=116
    );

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
    combat.gear_reflect_skill_magic = additions.gear_reflect_skill_magic;
    combat.gear_reflect_skill_physic = additions.gear_reflect_skill_physic;

    let run_speed = combat.run_speed;
    let walk_speed = combat.walk_speed;
    let swim_speed = combat.swim_speed;
    let cast_spd_i32 = combat.cast_spd;
    let atk_spd_i32 = combat.atk_spd;

    let (base_calc_max_hp, base_calc_max_mp, base_calc_max_cp) = world_data.vitals_for_stats(
        class_u32,
        ch.level.max(1) as u32,
        eff_con,
        eff_men,
    );
    let calc_max_hp = (base_calc_max_hp * mods.max_hp_mul + mods.max_hp_add).max(1.0);
    let calc_max_mp =
        ((base_calc_max_mp + additions.armor_bonus_mp) * mods.max_mp_mul + mods.max_mp_add)
            .max(1.0);
    let eff_max_cp = (base_calc_max_cp * mods.max_cp_mul + mods.max_cp_add).max(0.0);

    let (
        ui_str,
        ui_dex,
        ui_con,
        ui_int,
        ui_wit,
        ui_men,
        ui_max_hp,
        ui_hp,
        ui_max_mp,
        ui_mp,
        ui_max_cp,
        ui_cp,
        ui_p_atk,
        ui_atk_spd,
        ui_p_def,
        ui_evasion,
        ui_accur,
        ui_crit,
        ui_m_atk,
        ui_cast_spd,
        ui_m_def,
        ui_swim_speed,
        move_mult,
        atk_spd_mult,
    ) = if use_computed_stats {
        // C4 CharacterMovementInfo: template speeds go on the wire, while the
        // multiplier comes from the active gait's clamped collective speed
        // (0..250) divided by its base template speed; UserInfo and CharInfo
        // carry the same multiplier.
        let (active_collective, active_base) = if walking {
            (combat.walk_speed_raw, f64::from(tmpl_walk_speed))
        } else {
            (combat.run_speed_raw, f64::from(tmpl_run_speed))
        };
        let raw_mult = if active_base > 0.0 && active_collective >= 0.0 {
            active_collective / active_base
        } else {
            1.0
        };
        let mult = if raw_mult.is_finite() && raw_mult >= 0.0 {
            raw_mult
        } else {
            1.0
        };
        let swim_wire = if tmpl_swim_speed > 0 && mult > 0.0 {
            f64_to_i32(f64::from(tmpl_swim_speed) / mult)
        } else {
            tmpl_swim_speed
        };
        (
            eff_str,
            eff_dex,
            eff_con,
            eff_int,
            eff_wit,
            eff_men,
            js_wire_d_i32(calc_max_hp),
            js_wire_d_i32(ch.hp.min(calc_max_hp)),
            js_wire_d_i32(calc_max_mp),
            js_wire_d_i32(ch.mp.min(calc_max_mp)),
            js_wire_d_i32(eff_max_cp),
            js_wire_d_i32(ch.cp.min(eff_max_cp)),
            js_wire_d_i32(combat.p_atk),
            combat.atk_spd,
            js_wire_d_i32(combat.p_def),
            js_wire_d_i32(combat.evasion),
            js_wire_d_i32(combat.accur),
            js_wire_d_i32(combat.crit_rate),
            js_wire_d_i32(combat.m_atk),
            combat.cast_spd,
            js_wire_d_i32(combat.m_def),
            swim_wire,
            mult,
            combat.atk_spd_mult,
        )
    } else {
        let tmpl_atk_spd_mult = if atk_spd > 0.0 {
            (1.1 * atk_spd) / atk_spd
        } else {
            1.1
        };
        (
            base_str,
            base_dex,
            base_con,
            base_int,
            base_wit,
            base_men,
            f64_to_i32(ch.max_hp),
            f64_to_i32(ch.hp),
            f64_to_i32(ch.max_mp),
            f64_to_i32(ch.mp),
            0,
            0,
            f64_to_i32(p_atk),
            f64_to_i32(atk_spd),
            f64_to_i32(p_def),
            0,
            0,
            f64_to_i32(crit),
            f64_to_i32(m_atk),
            f64_to_i32(cast_spd),
            f64_to_i32(m_def),
            tmpl_swim_speed,
            1.0,
            tmpl_atk_spd_mult,
        )
    };

    // JS UserInfo relation: (isLeader ? 0x40 : 0) | siege; the native server has
    // no siege relation state, so a clan leader carries 0x40 and members 0.
    // (RelationChanged uses its own 0x40 member / 0x80 leader mask.)
    let clan_relation = if ch.clan_id != 0 && ch.clan_leader_id == ch.id {
        USER_INFO_RELATION_LEADER
    } else {
        0
    };

    let mut ints = [0i32; USER_INFO_INTS_LEN];
    ints[0] = ch.loc_x;
    ints[1] = ch.loc_y;
    ints[2] = ch.loc_z;
    ints[3] = 0; // boat_id
    ints[4] = ch.id as i32;
    ints[5] = ch.race;
    ints[6] = ch.sex;
    ints[7] = ch.class_id;
    ints[8] = ch.level;
    ints[9] = bounded_i64_to_i32(ch.exp);
    ints[10] = ui_str;
    ints[11] = ui_dex;
    ints[12] = ui_con;
    ints[13] = ui_int;
    ints[14] = ui_wit;
    ints[15] = ui_men;
    ints[16] = ui_max_hp;
    ints[17] = ui_hp;
    ints[18] = ui_max_mp;
    ints[19] = ui_mp;
    ints[20] = bounded_i64_to_i32(ch.sp);

    for s in 0..14 {
        ints[21 + s] = if s == 7 { weapon_id } else { paperdoll[s].id };
        ints[37 + s] = if s == 7 {
            weapon_self_id
        } else {
            paperdoll[s].self_id
        };
    }
    ints[35] = weapon_id;
    ints[36] = paperdoll[16].id;
    ints[51] = weapon_self_id;
    ints[52] = paperdoll[16].self_id;

    ints[53] = ui_p_atk;
    ints[54] = ui_atk_spd;
    ints[55] = ui_p_def;
    ints[56] = ui_evasion;
    ints[57] = ui_accur;
    ints[58] = ui_crit;
    ints[59] = ui_m_atk;
    ints[60] = ui_cast_spd;
    ints[61] = ui_m_def;
    ints[62] = pvp_flag;
    ints[63] = ch.karma;
    ints[64] = tmpl_run_speed;
    ints[65] = tmpl_walk_speed;
    ints[66] = ui_swim_speed;
    ints[67] = ui_swim_speed;
    ints[68] = ch.hair;
    ints[69] = ch.hair_color;
    ints[70] = ch.face;
    ints[71] = 0; // is_gm
    ints[72] = bounded_i64_to_i32(ch.clan_id); // clan_id
    ints[73] = ch.clan_crest_id; // clan crest id
    ints[74] = bounded_i64_to_i32(ch.clan_ally_id); // ally id
    ints[75] = ch.clan_ally_crest_id; // ally crest id
    ints[76] = clan_relation | ctx.siege_relation; // leader/siege relation flags
    let (mount_type, mount_npc_wire) = mount_wire_fields(ctx.mount_npc_id);
    ints[77] = mount_type; // mount_type
    ints[78] = i32::from(private_store_type);
    ints[79] = is_crafter;
    ints[80] = ch.pk;
    ints[81] = ch.pvp;
    ints[82] = if use_computed_stats {
        abnormal_mask as i32
    } else {
        0
    };
    ints[83] = ch.clan_privileges; // clan privileges
    ints[84] = ch.rec_remain.clamp(0, i16::MAX as i32); // rec_remain
    ints[85] = ch.eval_score.clamp(0, i16::MAX as i32); // eval_score
    ints[86] = mount_npc_wire; // mount_npc_id
    ints[87] = inventory_limit(ch.race, expand_inventory_level);
    ints[88] = ui_max_cp;
    ints[89] = ui_cp;
    ints[90] = weapon_enchant_effect(&paperdoll);
    ints[91] = ch.clan_large_crest_id;
    ints[92] = i32::from(ctx.is_noble);
    ints[93] = i32::from(ctx.is_hero);

    let f64s: [f64; USER_INFO_F64S_LEN] = [total_load, max_load, move_mult, atk_spd_mult, radius, size];
    let packet = encode_user_info(&ints, &f64s, &ch.name, &ch.title, ctx.cubics);

    let view = PlayerActorView {
        char_id: ch.id,
        name: ch.name.clone(),
        title: ch.title.clone(),
        class_id: ch.class_id,
        race: ch.race,
        sex: ch.sex,
        level: ch.level,
        karma: ch.karma,
        eval_score: ch.eval_score.clamp(0, i16::MAX as i32),
        pvp_flag,
        hair: ch.hair,
        hair_color: ch.hair_color,
        face: ch.face,
        head: ch.head,
        run_speed,
        walk_speed,
        base_run_speed: tmpl_run_speed,
        base_walk_speed: tmpl_walk_speed,
        move_mult: if move_mult.is_finite() && move_mult >= 0.0 {
            move_mult
        } else {
            1.0
        },
        atk_spd_mult: if atk_spd_mult.is_finite() && atk_spd_mult > 0.0 {
            atk_spd_mult
        } else {
            1.0
        },
        walking,
        moving: ctx.moving,
        swim_speed,
        cast_spd: cast_spd_i32,
        atk_spd: atk_spd_i32,
        radius,
        size,
        cur_load: total_load,
        max_load,
        expand_inventory_level,
        clan_id: ch.clan_id,
        clan_privileges: ch.clan_privileges,
        clan_crest_id: ch.clan_crest_id,
        clan_large_crest_id: ch.clan_large_crest_id,
        clan_ally_id: ch.clan_ally_id,
        clan_ally_crest_id: ch.clan_ally_crest_id,
        private_store_type,
        seated,
        abnormal_mask,
        paperdoll,
        combat,
        hp_condition_thresholds,
        hp_regen_per_s,
        mp_regen_per_s,
        cp_regen_per_s,
        has_movement_conditioned_stats,
        weight_penalty: additions.weight_penalty,
        gear_stats,
        is_noble: ctx.is_noble,
        is_hero: ctx.is_hero,
        mount_npc_id: ctx.mount_npc_id,
        cubics: ctx.cubics.to_vec(),
    };

    (packet, view, calc_max_hp, calc_max_mp, eff_max_cp)
}

pub(super) fn build_char_info_packet(
    view: &PlayerActorView,
    x: i32,
    y: i32,
    z: i32,
    is_dead: bool,
) -> Vec<u8> {
    let weapon_self_id = if view.paperdoll[7].self_id != 0 {
        view.paperdoll[7].self_id
    } else {
        view.paperdoll[14].self_id
    };

    let mut ints = [0i32; CHAR_INFO_INTS_LEN];
    ints[0] = x;
    ints[1] = y;
    ints[2] = z;
    ints[3] = 0; // boat_id
    ints[4] = view.char_id as i32;
    ints[5] = view.race;
    ints[6] = view.sex;
    ints[7] = view.class_id;
    ints[8] = view.paperdoll[6].self_id;
    ints[9] = weapon_self_id;
    ints[10] = view.paperdoll[8].self_id;
    ints[11] = view.paperdoll[9].self_id;
    ints[12] = view.paperdoll[10].self_id;
    ints[13] = view.paperdoll[11].self_id;
    ints[14] = view.paperdoll[12].self_id;
    ints[15] = view.paperdoll[16].self_id;
    ints[16] = view.pvp_flag;
    ints[17] = view.karma;
    ints[18] = view.cast_spd;
    ints[19] = view.atk_spd;
    ints[20] = view.base_run_speed;
    ints[21] = view.base_walk_speed;
    ints[22] = view.swim_speed;
    ints[23] = view.swim_speed;
    ints[24] = view.hair;
    ints[25] = view.hair_color;
    ints[26] = view.face;
    ints[27] = bounded_i64_to_i32(view.clan_id); // clan_id
    ints[28] = view.clan_crest_id; // clan crest id
    ints[29] = bounded_i64_to_i32(view.clan_ally_id); // ally id
    ints[30] = view.clan_ally_crest_id; // ally crest id
    ints[31] = i32::from(!view.seated); // standing
    ints[32] = i32::from(!view.walking); // running gait (0 while walking)
    ints[33] = i32::from(is_dead);
    let (mount_type, mount_npc_wire) = mount_wire_fields(view.mount_npc_id);
    ints[34] = mount_type; // mount_type
    ints[35] = i32::from(view.private_store_type); // private_store_type
    ints[36] = view.abnormal_mask as i32; // abnormal_mask
    ints[37] = 0; // swimming
    ints[38] = view.eval_score.clamp(0, i16::MAX as i32); // eval_score
    ints[39] = mount_npc_wire; // mount_npc_id
    ints[40] = weapon_enchant_effect(&view.paperdoll);
    ints[41] = view.clan_large_crest_id;
    ints[42] = i32::from(view.is_noble);
    ints[43] = i32::from(view.is_hero);

    let f64s: [f64; CHAR_INFO_F64S_LEN] = [
        view.move_mult,
        view.atk_spd_mult,
        view.radius,
        view.size,
    ];
    encode_char_info(&ints, &f64s, &view.name, &view.title, &view.cubics)
}

pub(super) fn item_body_part(item: &crate::persistence::ItemRecord) -> f64 {
    let wearable = item.class1 == 0 || item.class1 == 1;
    if !wearable || item.slot < 0 || item.slot >= 31 {
        return 0.0;
    }
    f64::from(1u32 << (item.slot as u32))
}

pub(super) fn build_items_list_packet(popup: bool, items: &[crate::persistence::ItemRecord]) -> Vec<u8> {
    let mut rows = Vec::with_capacity(items.len() * ITEM_LIST_F64_STRIDE);
    for it in items {
        rows.push(f64::from(it.class1));
        rows.push(it.id as f64);
        rows.push(f64::from(it.self_id));
        rows.push(it.amount as f64);
        rows.push(f64::from(it.class2));
        rows.push(if it.equipped { 1.0 } else { 0.0 });
        rows.push(item_body_part(it));
        rows.push(f64::from(it.enchant));
    }
    encode_items_list(popup, &rows)
}

/// Mirror JS `Database.fetchItems` ordering (`items_characterId_selfId` index: `(selfId, id)`)
/// and `amount > 0` filtering for wire `ItemsList`.
pub(super) fn build_items_list_sorted_packet(
    popup: bool,
    items: &[crate::persistence::ItemRecord],
) -> Vec<u8> {
    let mut sorted: Vec<crate::persistence::ItemRecord> =
        items.iter().filter(|it| it.amount > 0).cloned().collect();
    sorted.sort_by_key(|it| (it.self_id, it.id));
    build_items_list_packet(popup, &sorted)
}

/// Builds an `NpcInfo` (0x16) packet matching `Response/index.js::npcInfo`.
#[cfg(test)]
pub(super) fn build_npc_info_packet(
    npc: &super::npc_world::NpcInstance,
    snap: &l2_hot_world_core::EntitySnapshot,
    show_monster_level: bool,
) -> Vec<u8> {
    build_npc_info_packet_with_effects(npc, snap, show_monster_level, &[], 0)
}

/// Builds an `NpcInfo` (0x16) packet with active abnormal effects & speed modifiers applied.
pub(super) fn build_npc_info_packet_with_effects(
    npc: &super::npc_world::NpcInstance,
    snap: &l2_hot_world_core::EntitySnapshot,
    show_monster_level: bool,
    effects: &[super::effects::ActiveEffect],
    now_ms: u64,
) -> Vec<u8> {
    let tmpl = &npc.template;
    let attackable = tmpl.is_attackable();
    let title_buf;
    let title: &str = if show_monster_level && attackable && tmpl.title.is_empty() {
        title_buf = if tmpl.hostile {
            format!("Lv {} @", tmpl.level)
        } else {
            format!("Lv {}", tmpl.level)
        };
        &title_buf
    } else {
        &tmpl.title
    };

    let (eff_cast_spd, eff_atk_spd, eff_run_spd, eff_walk_spd, abnormal_mask) = if effects.is_empty()
    {
        (
            tmpl.cast_spd,
            tmpl.atk_spd,
            tmpl.run_spd,
            tmpl.walk_spd,
            0u32,
        )
    } else {
        let mods = super::effects::compute_modifiers(effects, now_ms);
        let cast = l2_hot_combat_core::npc_effect_adjusted(
            f64::from(tmpl.cast_spd),
            0.0,
            mods.cast_spd_mul,
            false,
        ) as i32;
        let atk = l2_hot_combat_core::npc_effect_adjusted(
            f64::from(tmpl.atk_spd),
            0.0,
            mods.p_atk_spd_mul,
            false,
        ) as i32;
        let run = l2_hot_combat_core::npc_effect_adjusted(
            f64::from(tmpl.run_spd),
            mods.run_spd_add,
            mods.run_spd_mul,
            true,
        ) as i32;
        let walk = l2_hot_combat_core::npc_effect_adjusted(
            f64::from(tmpl.walk_spd),
            mods.run_spd_add,
            mods.run_spd_mul,
            true,
        ) as i32;
        (
            cast,
            atk,
            run,
            walk,
            super::effects::compute_abnormal_mask(effects, now_ms),
        )
    };
    let atk_spd_mult = l2_hot_combat_core::calc_atk_spd_multiplier(
        f64::from(tmpl.atk_spd),
        f64::from(eff_atk_spd),
    );
    // C4 NpcInfo carries the current movement speed ratio, not a fixed 1.1.
    let (base_move_spd, eff_move_spd) = if npc.state_run {
        (tmpl.run_spd, eff_run_spd)
    } else {
        (tmpl.walk_spd, eff_walk_spd)
    };
    let move_spd_mult = if base_move_spd > 0 {
        f64::from(eff_move_spd) / f64::from(base_move_spd)
    } else {
        1.0
    };

    let mut ints = [0i32; NPC_INFO_INTS_LEN];
    ints[0] = npc.id as i32;
    ints[1] = tmpl.disp_self_id();
    ints[2] = i32::from(attackable);
    ints[3] = f64_to_i32(f64::from(snap.x));
    ints[4] = f64_to_i32(f64::from(snap.y));
    ints[5] = f64_to_i32(f64::from(snap.z));
    ints[6] = npc.head;
    ints[7] = eff_cast_spd;
    ints[8] = eff_atk_spd;
    ints[9] = eff_run_spd;
    ints[10] = eff_walk_spd;
    ints[11] = tmpl.weapon;
    ints[12] = tmpl.armor;
    ints[13] = tmpl.shield;
    ints[14] = i32::from(npc.state_run);
    ints[15] = i32::from(npc.state_attack);
    ints[16] = i32::from(npc.dead);
    // C4 state_invisible: 0 normal/teleported, 1 invisible, 2 summoned spawn animation.
    ints[17] = if npc.show_summon_animation { 2 } else { 0 };
    ints[18] = abnormal_mask as i32;

    let f64s: [f64; NPC_INFO_F64S_LEN] = [atk_spd_mult, tmpl.radius, tmpl.size, move_spd_mult];
    encode_npc_info(&ints, &f64s, &tmpl.name, title)
}

/// Builds a `StatusUpdate` (0x0e) packet carrying HP/MP/CP vitals (`Actor.vitalsPacket`).
pub(super) fn build_vitals_status_update(
    id: i32,
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    cp: f64,
    max_cp: f64,
) -> Vec<u8> {
    encode_status_update(
        id,
        &[0x09, 0x0a, 0x0b, 0x0c, 0x21, 0x22],
        &[hp, max_hp, mp, max_mp, cp, max_cp],
    )
}

/// Builds a `StatusUpdate` (0x0e) packet carrying self vitals plus load (`Actor.vitalsPacket(actor, actor)`).
#[allow(clippy::too_many_arguments)]
pub(super) fn build_self_vitals_and_load_status_update(
    id: i32,
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    cp: f64,
    max_cp: f64,
    cur_load: f64,
    max_load: f64,
) -> Vec<u8> {
    encode_status_update(
        id,
        &[0x09, 0x0a, 0x0b, 0x0c, 0x21, 0x22, 0x0e, 0x0f],
        &[hp, max_hp, mp, max_mp, cp, max_cp, cur_load, max_load],
    )
}

/// Builds a `ShortCutInit` (0x45) packet mirroring `Response/index.js::shortcutInit`.
pub(super) fn build_shortcut_init_packet(
    shortcuts: &[NewShortcutSpec],
    skills: &[(i32, i32, bool)],
) -> Vec<u8> {
    let mut entries = Vec::with_capacity(shortcuts.len() * 5);
    for sc in shortcuts {
        let level = if sc.kind == 2 {
            skills
                .iter()
                .find(|&&(id, _, _)| id == sc.id)
                .map_or(1, |&(_, lv, _)| lv)
        } else {
            0
        };
        entries.extend_from_slice(&[sc.kind, sc.slot, sc.id, level, sc.unknown]);
    }
    encode_shortcut_init(&entries)
}



#[cfg(test)]
mod tests {
    use super::*;
    use l2_c4_protocol::wire::PacketReader;
    use crate::persistence::{CharacterRecord, ItemRecord};

    /// Extracts `(base_run, base_walk, move_mult, atk_spd_mult)` from a C4 UserInfo.
    fn read_user_info_movement(pkt: &[u8]) -> (i32, i32, f64, f64) {
        let mut r = PacketReader::new(pkt);
        assert_eq!(r.opcode(), Some(0x04));
        for _ in 0..5 {
            r.read_d().unwrap();
        }
        let _ = r.read_s().unwrap();
        for _ in 0..11 {
            r.read_d().unwrap(); // race..MEN
        }
        for _ in 0..5 {
            r.read_d().unwrap(); // max_hp, hp, max_mp, mp, sp
        }
        let _ = (r.read_d().unwrap(), r.read_d().unwrap()); // total/max load (C4 dwords)
        let _ = r.read_d().unwrap(); // 0x28
        for _ in 0..32 {
            r.read_d().unwrap(); // paperdoll ids + self ids
        }
        for _ in 0..10 {
            r.read_d().unwrap(); // p_atk, atk_spd, p_def, evasion, acc, crit, m_atk, cast_spd, atk_spd, m_def
        }
        let _ = (r.read_d().unwrap(), r.read_d().unwrap()); // pvp_flag, karma
        let run = r.read_d().unwrap();
        let walk = r.read_d().unwrap();
        for _ in 0..6 {
            r.read_d().unwrap(); // swim run/walk + floating/flying run/walk
        }
        let move_mult = r.read_f().unwrap();
        let atk_spd_mult = r.read_f().unwrap();
        (run, walk, move_mult, atk_spd_mult)
    }

    /// Extracts `(base_run, base_walk, move_mult, atk_spd_mult, running)` from a C4 CharInfo.
    fn read_char_info_movement(pkt: &[u8]) -> (i32, i32, f64, f64, u8) {
        let mut r = PacketReader::new(pkt);
        assert_eq!(r.opcode(), Some(0x03));
        for _ in 0..5 {
            r.read_d().unwrap();
        }
        let _ = r.read_s().unwrap();
        for _ in 0..14 {
            r.read_d().unwrap(); // race..hair slot
        }
        for _ in 0..6 {
            r.read_d().unwrap(); // pvp, karma, cast_spd, atk_spd, pvp, karma
        }
        let run = r.read_d().unwrap();
        let walk = r.read_d().unwrap();
        for _ in 0..6 {
            r.read_d().unwrap(); // swim run/walk + floating/flying run/walk
        }
        let move_mult = r.read_f().unwrap();
        let atk_spd_mult = r.read_f().unwrap();
        let _ = (r.read_f().unwrap(), r.read_f().unwrap()); // radius, size
        for _ in 0..3 {
            r.read_d().unwrap(); // hair, hair_color, face
        }
        let _ = r.read_s().unwrap(); // title
        for _ in 0..5 {
            r.read_d().unwrap(); // clan, crest, ally, ally_crest, 0
        }
        let _standing = r.read_c().unwrap();
        let running = r.read_c().unwrap();
        (run, walk, move_mult, atk_spd_mult, running)
    }

    fn fighter_with(items: Vec<ItemRecord>) -> CharacterRecord {
        CharacterRecord {
            id: 7,
            username: "headless_1".to_string(),
            name: "Fighter".to_string(),
            title: String::new(),
            class_id: 0,
            race: 0,
            sex: 0,
            face: 0,
            hair: 0,
            hair_color: 0,
            level: 1,
            exp: 0,
            sp: 0,
            hp: 80.0,
            max_hp: 80.0,
            mp: 30.0,
            max_mp: 30.0,
            cp: 32.0,
            max_cp: 32.0,
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            head: 0,
            pvp: 0,
            pk: 0,
            karma: 0,
            eval_score: 0,
            rec_remain: 0,
            clan_id: 0,
            clan_privileges: 0,
            clan_crest_id: 0,
            clan_large_crest_id: 0,
            clan_ally_id: 0,
            clan_ally_crest_id: 0,
            clan_leader_id: 0,
            clan_join_expiry_time: 0,
            clan_create_expiry_time: 0,
            items,
            passive_skills: Vec::new(),
        }
    }

    fn equipped(id: i64, self_id: u32, slot: i32) -> ItemRecord {
        ItemRecord {
            id,
            self_id,
            name: String::new(),
            amount: 1,
            enchant: 0,
            equipped: true,
            slot,
            class1: 0,
            class2: 0,
        }
    }

    #[test]
    fn equipped_jewelry_is_armor_not_weapon() {
        let world = LoadedWorldData::minimal_builtin();
        let sword = fighter_with(vec![equipped(1, 2369, 7)]);
        let with_ring = fighter_with(vec![equipped(1, 2369, 7), equipped(2, 112, 1)]);
        let (_, base) = build_user_info_and_view(&sword, &world, 0);
        let (_, ringed) = build_user_info_and_view(&with_ring, &world, 0);
        // Positive control: the weapon stats are identical with and without jewelry.
        assert!(base.combat.weapon_kind.is_armed());
        assert!(ringed.combat.weapon_kind.is_armed());
        assert_eq!(base.combat.p_atk, ringed.combat.p_atk);
        assert_eq!(base.combat.atk_spd, ringed.combat.atk_spd);
        assert_eq!(base.combat.attack_range, ringed.combat.attack_range);
        // The earring counts as magic defense (not weapon).
        assert!(ringed.combat.m_def > base.combat.m_def);
    }

    #[test]
    fn jewelry_alone_does_not_arm_the_player() {
        let world = LoadedWorldData::minimal_builtin();
        let (_, unarmed) = build_user_info_and_view(&fighter_with(vec![]), &world, 0);
        let (_, ring) = build_user_info_and_view(&fighter_with(vec![equipped(2, 112, 1)]), &world, 0);
        assert!(!ring.combat.weapon_kind.is_armed());
        assert_eq!(unarmed.combat.p_atk, ring.combat.p_atk);
    }

    #[test]
    fn enchanted_weapon_and_armor_increase_computed_stats() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load world data");
        // Positive control: graded D-grade Sword of Revolution (129) gets P.Atk/M.Atk enchant bonus.
        let mut sword_plus4 = equipped(1, 129, 7);
        sword_plus4.enchant = 4;
        let mut shirt_plus4 = equipped(2, 1146, 10);
        shirt_plus4.enchant = 4;

        let (_, plain) = build_user_info_and_view(
            &fighter_with(vec![equipped(1, 129, 7), equipped(2, 1146, 10)]),
            &world,
            0,
        );
        let (_, enchanted) =
            build_user_info_and_view(&fighter_with(vec![sword_plus4, shirt_plus4]), &world, 0);

        assert!(enchanted.combat.p_atk > plain.combat.p_atk);
        assert!(enchanted.combat.m_atk > plain.combat.m_atk);
        assert!(enchanted.combat.p_def > plain.combat.p_def);
        assert_eq!(weapon_enchant_effect(&enchanted.paperdoll), 4);

        // Negative control: No-Grade Squire's Sword (2369) has 0 weapon enchant bonus in C4.
        let mut ng_plus4 = equipped(1, 2369, 7);
        ng_plus4.enchant = 4;
        let (_, ng_plain) = build_user_info_and_view(&fighter_with(vec![equipped(1, 2369, 7)]), &world, 0);
        let (_, ng_ench) = build_user_info_and_view(&fighter_with(vec![ng_plus4]), &world, 0);
        assert_eq!(ng_ench.combat.p_atk, ng_plain.combat.p_atk);
        assert_eq!(ng_ench.combat.m_atk, ng_plain.combat.m_atk);
    }


    #[test]
    fn walking_and_running_movement_multipliers_match_between_user_info_and_char_info() {
        let world = LoadedWorldData::minimal_builtin();
        let ch = fighter_with(vec![equipped(1, 2369, 7)]);
        // Additive run-speed buff makes the walking and running ratios differ.
        let mods = l2_hot_combat_core::EffectStatModifiers {
            run_spd_add: 20.0,
            ..Default::default()
        };
        let (run_ui, running_view, ..) =
            build_user_info_and_view_with_effects(&ch, &world, 0, true, 0, false, &mods, 0, false);
        let (walk_ui, walking_view, ..) =
            build_user_info_and_view_with_effects(&ch, &world, 0, true, 0, false, &mods, 0, true);
        assert!(!running_view.walking);
        assert!(walking_view.walking);

        let run_ci = build_char_info_packet(&running_view, 0, 0, 0, false);
        let walk_ci = build_char_info_packet(&walking_view, 0, 0, 0, false);
        let (run_ui_run, run_ui_walk, run_ui_mult, run_ui_atk) = read_user_info_movement(&run_ui);
        let (walk_ui_run, walk_ui_walk, walk_ui_mult, walk_ui_atk) =
            read_user_info_movement(&walk_ui);
        let (run_ci_run, run_ci_walk, run_ci_mult, run_ci_atk, run_flag) =
            read_char_info_movement(&run_ci);
        let (walk_ci_run, walk_ci_walk, walk_ci_mult, walk_ci_atk, walk_flag) =
            read_char_info_movement(&walk_ci);

        // Both modes carry the same base template speeds in UserInfo and CharInfo.
        assert!(run_ui_run > 0 && run_ui_walk > 0);
        assert_eq!(
            (walk_ui_run, walk_ui_walk),
            (run_ui_run, run_ui_walk),
            "base speeds are gait-independent"
        );
        assert_eq!((run_ci_run, run_ci_walk), (run_ui_run, run_ui_walk));
        assert_eq!((walk_ci_run, walk_ci_walk), (run_ui_run, run_ui_walk));

        // Own UserInfo and public CharInfo carry the same movement/attack multipliers.
        // Multipliers use the clamped raw collective speed while the view keeps
        // the integer wire speed for packets.
        let expected_run = running_view.combat.run_speed_raw / f64::from(running_view.base_run_speed);
        let expected_walk =
            walking_view.combat.walk_speed_raw / f64::from(walking_view.base_walk_speed);
        assert!((run_ui_mult - expected_run).abs() < 1e-9);
        assert!((walk_ui_mult - expected_walk).abs() < 1e-9);
        assert!((run_ci_mult - run_ui_mult).abs() < 1e-9);
        assert!((walk_ci_mult - walk_ui_mult).abs() < 1e-9);
        assert!((run_ci_atk - run_ui_atk).abs() < 1e-9);
        assert!((walk_ci_atk - walk_ui_atk).abs() < 1e-9);
        assert_eq!(run_flag, 1, "running gait flag");
        assert_eq!(walk_flag, 0, "walking gait flag");

        // Negative controls: the walk ratio is not the run ratio under a speed buff,
        // and neither equals the old hardcoded 1.0 multiplier.
        assert!((walk_ui_mult - run_ui_mult).abs() > 1e-6);
        assert!((walk_ui_mult - 1.0).abs() > 1e-6);
        assert!((run_ui_mult - 1.0).abs() > 1e-6);
    }


    /// `(run, walk, swimRun, moveMult)` from a UserInfo body.
    fn user_info_movement(body: &[u8]) -> (i32, i32, i32, f64) {
        let mut off = 21usize;
        while off + 1 < body.len() && !(body[off] == 0 && body[off + 1] == 0) {
            off += 2;
        }
        off += 2 + 16 * 4 + 12 + 32 * 4 + 11 * 4 + 4;
        let read = |at: usize| -> i32 {
            i32::from_le_bytes([body[at], body[at + 1], body[at + 2], body[at + 3]])
        };
        let run = read(off);
        let walk = read(off + 4);
        let swim_run = read(off + 8);
        let mut mult_bytes = [0u8; 8];
        mult_bytes.copy_from_slice(&body[off + 32..off + 40]);
        (run, walk, swim_run, f64::from_le_bytes(mult_bytes))
    }

    /// UserInfo move_mult and swim speed derive from the clamped (0..250)
    /// collective run speed, not the unclamped raw value.
    #[test]
    fn user_info_movement_multiplier_uses_clamped_collective_speed() {
        let world = LoadedWorldData::minimal_builtin();
        let ch = fighter_with(vec![]);
        let default_mods = l2_hot_combat_core::EffectStatModifiers::default();
        let (plain_pkt, ..) = build_user_info_and_view_with_effects(
            &ch, &world, 0, true, 0, false, &default_mods, 0, false,
        );
        let (plain_run, plain_walk, plain_swim, plain_mult) = user_info_movement(&plain_pkt);
        // Template swim 50 / DEX ratio 1.10 = 45.45 -> 45.
        assert_eq!((plain_run, plain_walk, plain_swim), (115, 80, 45));
        assert!((plain_mult - 1.1).abs() < 1e-9, "plain mult {plain_mult}");

        // Wind Walk + Dash + Song of Wind style additive speed: 115*1.10 + 300 = 426.5.
        let mut mods = l2_hot_combat_core::EffectStatModifiers::default();
        mods.apply_stat("runSpdAdd", 300.0);
        let (buffed_pkt, view, _, _, _) =
            build_user_info_and_view_with_effects(&ch, &world, 0, true, 0, false, &mods, 0, false);
        let (run, walk, swim, mult) = user_info_movement(&buffed_pkt);
        assert_eq!((run, walk), (115, 80), "template speeds stay on the wire");
        assert_eq!(view.run_speed, 250);
        let expected_mult = 250.0 / 115.0;
        assert!(
            (mult - expected_mult).abs() < 1e-9,
            "move_mult should be 250/115, got {mult}"
        );
        assert_eq!(swim, (50.0 / expected_mult).round() as i32, "swim speed from clamped ratio");
        assert_eq!(swim, 23);
    }

    #[test]
    fn user_info_and_char_info_emit_zero_move_multiplier_when_immobilized() {
        let world = LoadedWorldData::minimal_builtin();
        let ch = fighter_with(vec![]);
        let mut mods = l2_hot_combat_core::EffectStatModifiers::default();
        mods.apply_stat("runSpdMul", 0.0);
        let (ui_pkt, view, ..) =
            build_user_info_and_view_with_effects(&ch, &world, 0, true, 0, false, &mods, 0, false);
        let (run, walk, swim, mult) = user_info_movement(&ui_pkt);
        assert_eq!((run, walk), (115, 80), "template speeds stay on the wire");
        assert_eq!(swim, 50, "swim speed avoids division by zero when mult == 0.0");
        assert_eq!(mult, 0.0, "UserInfo move_mult must report 0.0 when collective speed is 0");
        assert_eq!(view.move_mult, 0.0);
        let ci_pkt = build_char_info_packet(&view, 0, 0, 0, false);
        let (_, _, ci_mult, _, _) = read_char_info_movement(&ci_pkt);
        assert_eq!(ci_mult, 0.0, "CharInfo move_mult must match UserInfo 0.0");
    }

    #[test]
    fn formal_wear_slot_17_mirrors_to_chest_and_emits_alldress_body_part() {
        let make_item = |id: i64, self_id: u32, slot: i32| crate::persistence::ItemRecord {
            id,
            self_id,
            name: String::new(),
            class1: 1,
            class2: 1,
            amount: 1,
            equipped: true,
            slot,
            enchant: 0,
        };
        let dress = make_item(100, 6408, 17);
        assert_eq!(item_body_part(&dress), 131_072.0); // 1 << 17

        let pd = build_paperdoll(&[
            make_item(1, 21, 0),
            make_item(2, 112, 1),
            make_item(3, 113, 2),
            make_item(4, 906, 3),
            make_item(5, 116, 4),
            make_item(6, 875, 5),
            make_item(7, 44, 6),
            make_item(8, 2369, 7),
            make_item(9, 20, 8),
            make_item(10, 63, 9),
            make_item(11, 1146, 10),
            make_item(12, 1147, 11),
            make_item(13, 64, 12),
            make_item(14, 50, 13),
            make_item(15, 2368, 14),
            make_item(16, 396, 15),
            make_item(17, 5808, 16),
            dress,
        ]);
        assert_eq!(pd[10].self_id, 6408, "alldress must mirror onto chest slot 10");
        for slot in 0..=5 {
            assert_ne!(pd[slot].id, 0, "slot {slot} must remain equipped with alldress");
        }
        for slot in [6, 7, 8, 9, 11, 12, 13, 14, 15] {
            assert_eq!(pd[slot].id, 0, "slot {slot} must be cleared by alldress");
        }
        assert_eq!(pd[16].self_id, 5808, "hair accessory slot 16 must remain equipped");
    }

    /// Extracts `(sex, class_id, radius, size)` from a C4 UserInfo (0x04) packet.
    fn read_user_info_collision(pkt: &[u8]) -> (i32, i32, f64, f64) {
        let mut r = PacketReader::new(pkt);
        assert_eq!(r.opcode(), Some(0x04));
        for _ in 0..5 {
            r.read_d().unwrap(); // x, y, z, boat_id, actor_id
        }
        let _ = r.read_s().unwrap(); // name
        let _race = r.read_d().unwrap();
        let sex = r.read_d().unwrap();
        let class_id = r.read_d().unwrap();
        for _ in 0..8 {
            r.read_d().unwrap(); // level..MEN
        }
        for _ in 0..5 {
            r.read_d().unwrap(); // max_hp, hp, max_mp, mp, sp
        }
        let _ = (r.read_d().unwrap(), r.read_d().unwrap()); // total_load, max_load
        let _ = r.read_d().unwrap(); // 0x28
        for _ in 0..32 {
            r.read_d().unwrap(); // paperdoll ids + self ids
        }
        for _ in 0..10 {
            r.read_d().unwrap(); // combat stats including repeated atk_spd
        }
        let _ = (r.read_d().unwrap(), r.read_d().unwrap()); // pvp_flag, karma
        for _ in 0..8 {
            r.read_d().unwrap(); // run, walk, swim, floating, flying speeds
        }
        let _ = (r.read_f().unwrap(), r.read_f().unwrap()); // move_mult, atk_spd_mult
        let radius = r.read_f().unwrap();
        let size = r.read_f().unwrap();
        (sex, class_id, radius, size)
    }

    /// Extracts `(sex, class_id, radius, size)` from a C4 CharInfo (0x03) packet.
    fn read_char_info_collision(pkt: &[u8]) -> (i32, i32, f64, f64) {
        let mut r = PacketReader::new(pkt);
        assert_eq!(r.opcode(), Some(0x03));
        for _ in 0..5 {
            r.read_d().unwrap(); // x, y, z, boat_id, actor_id
        }
        let _ = r.read_s().unwrap(); // name
        let _race = r.read_d().unwrap();
        let sex = r.read_d().unwrap();
        let class_id = r.read_d().unwrap();
        for _ in 0..11 {
            r.read_d().unwrap(); // hair_all..hair_slot
        }
        for _ in 0..6 {
            r.read_d().unwrap(); // pvp, karma, cast_spd, atk_spd, pvp, karma
        }
        for _ in 0..8 {
            r.read_d().unwrap(); // run, walk, swim, floating, flying speeds
        }
        let _ = (r.read_f().unwrap(), r.read_f().unwrap()); // move_mult, atk_spd_mult
        let radius = r.read_f().unwrap();
        let size = r.read_f().unwrap();
        (sex, class_id, radius, size)
    }

    #[test]
    fn user_info_and_char_info_emit_c4_collision_by_class_and_sex() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load world data");

        // (class_id, race, male (radius, height), female (radius, height))
        let cases: &[(i32, i32, (f64, f64), (f64, f64))] = &[
            (0, 0, (9.0, 23.0), (8.0, 23.5)),   // Human Fighter
            (10, 0, (7.5, 22.8), (6.5, 22.5)),  // Human Mystic
            (18, 1, (7.5, 24.0), (7.5, 23.0)),  // Elven Fighter
            (25, 1, (7.5, 24.0), (7.5, 23.0)),  // Elven Mystic
            (31, 2, (7.5, 24.0), (7.0, 23.5)),  // Dark Elven Fighter
            (38, 2, (7.5, 24.0), (7.0, 23.5)),  // Dark Elven Mystic
            (44, 3, (11.0, 28.0), (7.0, 27.0)), // Orc Fighter
            (49, 3, (7.0, 27.5), (8.0, 25.5)),  // Orc Mystic
            (53, 4, (9.0, 18.0), (5.0, 19.0)),  // Dwarven Fighter
            (34, 2, (7.5, 24.0), (7.0, 23.5)),  // Bladedancer
            (43, 2, (7.5, 24.0), (7.0, 23.5)),  // Shillien Elder
            (55, 4, (9.0, 18.0), (5.0, 19.0)),  // Bounty Hunter
            (107, 2, (7.5, 24.0), (7.0, 23.5)), // Spectral Dancer
            (112, 2, (7.5, 24.0), (7.0, 23.5)), // Shillien Saint
            (117, 4, (9.0, 18.0), (5.0, 19.0)), // Fortune Seeker
        ];

        for &(class_id, race, male_expected, female_expected) in cases {
            assert_ne!(
                female_expected, male_expected,
                "class {class_id} negative control expects distinct male/female collision"
            );

            let mut male = fighter_with(vec![]);
            male.class_id = class_id;
            male.race = race;
            male.sex = 0;
            let (male_ui, male_view) = build_user_info_and_view_with_stats(&male, &world, 0, true);
            let male_ci = build_char_info_packet(&male_view, 0, 0, 0, false);

            let mut female = fighter_with(vec![]);
            female.class_id = class_id;
            female.race = race;
            female.sex = 1;
            let (female_ui, female_view) =
                build_user_info_and_view_with_stats(&female, &world, 0, true);
            let female_ci = build_char_info_packet(&female_view, 0, 0, 0, false);

            let (m_ui_sex, m_ui_cls, m_ui_r, m_ui_h) = read_user_info_collision(&male_ui);
            let (m_ci_sex, m_ci_cls, m_ci_r, m_ci_h) = read_char_info_collision(&male_ci);
            assert_eq!(
                (m_ui_sex, m_ui_cls, m_ui_r, m_ui_h),
                (0, class_id, male_expected.0, male_expected.1),
                "UserInfo male collision mismatch for class {class_id}"
            );
            assert_eq!(
                (m_ci_sex, m_ci_cls, m_ci_r, m_ci_h),
                (0, class_id, male_expected.0, male_expected.1),
                "CharInfo male collision mismatch for class {class_id}"
            );

            let (f_ui_sex, f_ui_cls, f_ui_r, f_ui_h) = read_user_info_collision(&female_ui);
            let (f_ci_sex, f_ci_cls, f_ci_r, f_ci_h) = read_char_info_collision(&female_ci);
            assert_eq!(
                (f_ui_sex, f_ui_cls, f_ui_r, f_ui_h),
                (1, class_id, female_expected.0, female_expected.1),
                "UserInfo female collision mismatch for class {class_id}"
            );
            assert_eq!(
                (f_ci_sex, f_ci_cls, f_ci_r, f_ci_h),
                (1, class_id, female_expected.0, female_expected.1),
                "CharInfo female collision mismatch for class {class_id}"
            );
            assert_ne!((f_ui_r, f_ui_h), (m_ui_r, m_ui_h));
            assert_ne!((f_ci_r, f_ci_h), (m_ci_r, m_ci_h));
        }

        // Non-female sex value falls back to male dimensions.
        let mut unknown_sex = fighter_with(vec![]);
        unknown_sex.class_id = 31;
        unknown_sex.race = 2;
        unknown_sex.sex = 2;
        let (unk_ui, unk_view) = build_user_info_and_view_with_stats(&unknown_sex, &world, 0, true);
        let unk_ci = build_char_info_packet(&unk_view, 0, 0, 0, false);
        assert_eq!(read_user_info_collision(&unk_ui), (2, 31, 7.5, 24.0));
        assert_eq!(read_char_info_collision(&unk_ci), (2, 31, 7.5, 24.0));
    }

    #[test]
    fn user_info_and_char_info_fallback_collision_respects_sex_when_motion_missing() {
        let mut world = LoadedWorldData::minimal_builtin();
        world.class_motion.clear();

        let mut male = fighter_with(vec![]);
        male.sex = 0;
        let (male_ui, male_view) = build_user_info_and_view_with_stats(&male, &world, 0, true);
        let male_ci = build_char_info_packet(&male_view, 0, 0, 0, false);
        assert_eq!(read_user_info_collision(&male_ui), (0, 0, 9.0, 23.0));
        assert_eq!(read_char_info_collision(&male_ci), (0, 0, 9.0, 23.0));

        let mut female = fighter_with(vec![]);
        female.sex = 1;
        let (female_ui, female_view) = build_user_info_and_view_with_stats(&female, &world, 0, true);
        let female_ci = build_char_info_packet(&female_view, 0, 0, 0, false);
        assert_eq!(read_user_info_collision(&female_ui), (1, 0, 8.0, 23.5));
        assert_eq!(read_char_info_collision(&female_ci), (1, 0, 8.0, 23.5));
    }
}
