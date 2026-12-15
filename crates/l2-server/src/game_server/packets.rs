//! Wire-packet builders for character lists, user info, items and char info.

use super::*;

pub(super) fn build_paperdoll(items: &[crate::persistence::ItemRecord]) -> [PaperdollSlot; PAPERDOLL_SLOTS] {
    let mut paperdoll = [PaperdollSlot::default(); PAPERDOLL_SLOTS];
    let mut best_id = [i64::MIN; PAPERDOLL_SLOTS];

    for item in items {
        if !item.equipped {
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
    ints[1] = 0; // clan_id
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
    let base = if race == 4 { 100 } else { 80 };
    base + expand_inventory_level.clamp(0, 8) * 6
}

pub(super) fn build_user_info_and_view(
    ch: &CharacterRecord,
    world_data: &LoadedWorldData,
    expand_inventory_level: i32,
) -> (Vec<u8>, PlayerActorView) {
    let class_u32 = ch.class_id as u32;
    let tmpl = world_data
        .static_world
        .get_class_template(class_u32)
        .or_else(|| world_data.static_world.get_class_template(0));
    let motion = world_data
        .class_motion
        .get(&class_u32)
        .or_else(|| world_data.class_motion.get(&0));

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

    let mut total_load = 0.0f64;
    for item in &ch.items {
        if let Some(wire) = world_data.item_wire.get(&item.self_id) {
            if item.amount > 0 && wire.mass.is_finite() && wire.mass > 0.0 {
                total_load += (item.amount as f64) * wire.mass;
            }
        }
    }

    let run_speed = motion.map(|m| m.run_speed).unwrap_or(115).max(1);
    let walk_speed = motion.map(|m| m.walk_speed).unwrap_or(80).max(1);
    let swim_speed = motion.map(|m| m.swim_speed).unwrap_or(50).max(1);
    let max_load = motion.map(|m| m.max_load).unwrap_or(69000.0);
    let radius = motion.map(|m| m.radius).unwrap_or(9.0);
    let size = motion.map(|m| m.size).unwrap_or(23.0);
    let is_crafter = i32::from(motion.map(|m| m.is_crafter).unwrap_or(false));

    let cast_spd_i32 = f64_to_i32(cast_spd);
    let atk_spd_i32 = f64_to_i32(atk_spd);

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
    ints[10] = base_str;
    ints[11] = base_dex;
    ints[12] = base_con;
    ints[13] = base_int;
    ints[14] = base_wit;
    ints[15] = base_men;
    ints[16] = f64_to_i32(ch.max_hp);
    ints[17] = f64_to_i32(ch.hp);
    ints[18] = f64_to_i32(ch.max_mp);
    ints[19] = f64_to_i32(ch.mp);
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

    ints[53] = f64_to_i32(p_atk);
    ints[54] = atk_spd_i32;
    ints[55] = f64_to_i32(p_def);
    ints[56] = 0; // evasion (CreatureModel before CalculateStats)
    ints[57] = 0; // accuracy (CreatureModel before CalculateStats)
    ints[58] = f64_to_i32(crit);
    ints[59] = f64_to_i32(m_atk);
    ints[60] = cast_spd_i32;
    ints[61] = f64_to_i32(m_def);
    ints[62] = 0; // pvp_flag
    ints[63] = ch.karma;
    ints[64] = run_speed;
    ints[65] = walk_speed;
    ints[66] = swim_speed;
    ints[67] = swim_speed;
    ints[68] = ch.hair;
    ints[69] = ch.hair_color;
    ints[70] = ch.face;
    ints[71] = 0; // is_gm
    ints[72..77].fill(0); // clan/ally/relation
    ints[77] = 0; // mount_type
    ints[78] = 0; // private_store_type
    ints[79] = is_crafter;
    ints[80] = ch.pk;
    ints[81] = ch.pvp;
    ints[82..87].fill(0);
    ints[87] = inventory_limit(ch.race, expand_inventory_level);
    ints[88] = f64_to_i32(ch.max_cp);
    ints[89] = f64_to_i32(ch.cp);
    ints[90] = weapon_enchant_effect(&paperdoll);
    ints[91] = 0;

    let atk_spd_mult = if atk_spd > 0.0 {
        (1.1 * atk_spd) / atk_spd
    } else {
        1.1
    };
    let f64s: [f64; USER_INFO_F64S_LEN] = [total_load, max_load, 1.0, atk_spd_mult, radius, size];
    let packet = encode_user_info(&ints, &f64s, &ch.name, &ch.title, &[]);

    let view = PlayerActorView {
        char_id: ch.id,
        name: ch.name.clone(),
        title: ch.title.clone(),
        class_id: ch.class_id,
        race: ch.race,
        sex: ch.sex,
        level: ch.level,
        karma: ch.karma,
        hair: ch.hair,
        hair_color: ch.hair_color,
        face: ch.face,
        head: ch.head,
        run_speed,
        walk_speed,
        swim_speed,
        cast_spd: cast_spd_i32,
        atk_spd: atk_spd_i32,
        radius,
        size,
        paperdoll,
    };

    (packet, view)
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
    ints[16] = 0; // pvp_flag
    ints[17] = view.karma;
    ints[18] = view.cast_spd;
    ints[19] = view.atk_spd;
    ints[20] = view.run_speed;
    ints[21] = view.walk_speed;
    ints[22] = view.swim_speed;
    ints[23] = view.swim_speed;
    ints[24] = view.hair;
    ints[25] = view.hair_color;
    ints[26] = view.face;
    ints[27..31].fill(0);
    ints[31] = 1; // standing
    ints[32] = 1; // running gait
    ints[33] = i32::from(is_dead);
    ints[34] = 0; // mount_type
    ints[35] = 0; // private_store_type
    ints[36..40].fill(0);
    ints[40] = weapon_enchant_effect(&view.paperdoll);
    ints[41] = 0;

    let f64s: [f64; CHAR_INFO_F64S_LEN] = [1.0, 1.0, view.radius, view.size];
    encode_char_info(&ints, &f64s, &view.name, &view.title, &[])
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

