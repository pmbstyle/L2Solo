//! Clean-room live-TCP & catalog-driven exhaustive items & quests sweep oracle
//! (`exhaustive_sweeps::sweep_all_items_quests`).
//!
//! Dynamically loads the full C4 item, recipe, henna/dye, weapon-SA, quest, and NPC-spawn
//! catalogs from `data/` + `l2-items-core` + `l2-quest-core`, classifies every item category
//! (weapons, armors, jewels, potions, scrolls, soulshots/spiritshots, arrows, dyes, recipes,
//! quest items), validates catalog referential integrity, then boots a fresh isolated 0-bot
//! `l2-server` (zero SQL seeding) and exercises a broad dynamic live-TCP sweep covering:
//! - Multi-grade Weapons, Armors, and Jewels discovered from catalog (`p_atk`/`p_def`/`m_def` delta & revert)
//! - Bow + matching-grade Arrows discovered from catalog (`ItemsList 0x1b` + equip)
//! - Soulshots & Spiritshots across grades (grade-mismatch negative control + charge positive controls)
//! - Broad dynamic batch of catalog Potions (buff potions `0x7f` + healing/mana/CP consumption `0x1b`)
//! - Scrolls (Blessed Scroll of Escape `0x48` + `0x28` + enchant scrolls with unarmed/grade-mismatch negative controls + safe `+0 -> +3`)
//! - Special Abilities (Focus SA weapon crit delta & revert)
//! - Dyes (`Other.Tattoo` from `c4-henna.json` + Symbol Maker NPC dialog)
//! - Recipes (`Other.Recipe` from `recipes.csv`: Common lv.1 learn positive control vs Dwarven negative control on Human)
//! - Quest items (`Other.Quest`: inventory verification + non-droppable negative control)
//! - Dynamic Quest catalog sweep: discovers Human-eligible quests with real spawned NPCs from
//!   `low_level_defs` + `data/Npcs/`, verifies start/progress/bogus-abort/abort lifecycle,
//!   16-quest active cap + 17th rejection + slot release, plus live greeting probes on additional
//!   registered quest NPCs.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use l2_items_core::item_skills::ITEM_SKILLS;
use l2_quest_core::low_level_defs;
use serde_json::Value;

use crate::c4_checks::catalog_dump::{
    load_henna, load_items, load_npc_spawns_map, load_quests, load_recipes, ItemDump,
};
use crate::oracles::parity_helpers::{
    admin_give_adena, admin_set_level, admin_shop_buy, admin_teleport_and_appear, fail_ev,
    fail_msg, login_or_create_char, open_admin_panel, record_check,
    spawn_parity_harness_with_extra_ini, talk_to_npc_at,
};
use crate::oracles::{OracleConfig, OracleCtx};
use crate::wire_client::{
    decode_abnormal_status_entries, decode_ex_auto_soul_shot, decode_items_list,
    decode_magic_skill_use, decode_quest_list, decode_user_info, C4WireClient, UserInfoPacket,
};

pub(crate) const CHECK_ID: &str = "exhaustive_sweeps::sweep_all_items_quests";
pub(crate) const GROUP: &str = "exhaustive_sweeps";

const OPEN_SPOT: (i32, i32, i32) = (10_000, 150_000, -3_500);

// Canonical reference IDs validated against the loaded catalog
const ITEM_C_BASE_SWORD: i32 = 72; // Stormbringer (C)
const ITEM_C_SA_FOCUS: i32 = 4682; // Stormbringer - Focus (C SA)
const ITEM_BLESSED_SOE: i32 = 1538;
const ITEM_ENCHANT_WPN_D: i32 = 955;
const ITEM_ENCHANT_ARM_D: i32 = 956;

#[derive(Clone, Debug)]
struct DynamicItemSweepPlan {
    total_items: usize,
    category_counts: CategoryCounts,
    ng_weapon: i32,
    d_weapon: i32,
    c_weapon: i32,
    d_armor: i32,
    d_jewel: i32,
    c_jewel: i32,
    d_bow: i32,
    d_arrow: i32,
    soulshot_d: i32,
    soulshot_c: i32,
    spiritshot_d: i32,
    buff_potions: Vec<i32>,
    consumable_potions: Vec<i32>,
    dye_item_id: i32,
    symbol_maker_npc: (i32, (i32, i32, i32)),
    common_recipe_item_id: i32,
    dwarven_recipe_item_id: i32,
    quest_item_id: i32,
    registered_quests_count: usize,
    quest_fixtures: Vec<(i32, i32, (i32, i32, i32))>,
    extra_quest_npcs: Vec<(i32, i32, (i32, i32, i32))>,
}

#[derive(Clone, Debug, Default)]
struct CategoryCounts {
    weapons: usize,
    armors: usize,
    jewels: usize,
    potions: usize,
    scrolls: usize,
    shots: usize,
    arrows: usize,
    dyes: usize,
    recipes: usize,
    quest_items: usize,
}

fn find_item_id<F>(items: &[ItemDump], pred: F) -> Option<i32>
where
    F: Fn(&ItemDump) -> bool,
{
    items
        .iter()
        .find(|it| pred(it))
        .and_then(|it| i32::try_from(it.self_id).ok())
}

fn build_dynamic_catalog_plan(data_dir: &Path) -> Result<DynamicItemSweepPlan, String> {
    let items = load_items(data_dir)?;
    let recipes = load_recipes(data_dir)?;
    let henna = load_henna(data_dir)?;
    let quests = load_quests(data_dir)?;

    let item_by_id: HashMap<u32, &ItemDump> = items.iter().map(|it| (it.self_id, it)).collect();

    let mut counts = CategoryCounts::default();
    for it in &items {
        if it.kind.starts_with("Weapon.") {
            counts.weapons += 1;
        } else if it.kind == "Armor.Jewel" {
            counts.jewels += 1;
        } else if it.kind.starts_with("Armor.") {
            counts.armors += 1;
        } else if it.kind == "Other.Potion" {
            counts.potions += 1;
        } else if it.kind == "Other.Scroll" {
            counts.scrolls += 1;
        } else if it.kind == "Other.Shot" {
            counts.shots += 1;
        } else if it.kind == "Other.Arrow" {
            counts.arrows += 1;
        } else if it.kind == "Other.Tattoo" {
            counts.dyes += 1;
        } else if it.kind == "Other.Recipe" {
            counts.recipes += 1;
        } else if it.kind == "Other.Quest" {
            counts.quest_items += 1;
        }
    }

    // Verify all 10 item categories are populated from the catalog.
    if counts.weapons < 200
        || counts.armors < 200
        || counts.jewels < 50
        || counts.potions < 20
        || counts.scrolls < 50
        || counts.shots < 10
        || counts.arrows < 5
        || counts.dyes < 50
        || counts.recipes < 200
        || counts.quest_items < 500
    {
        return Err(format!("item catalog category counts too low: {counts:?}"));
    }

    // Referential integrity: recipes and henna dyes must resolve into item catalog.
    let mut missing_recipe_items = 0usize;
    for r in &recipes {
        let item_ok = u32::try_from(r.item_id).is_ok_and(|id| item_by_id.contains_key(&id));
        let prod_ok = u32::try_from(r.product_id).is_ok_and(|id| item_by_id.contains_key(&id));
        if !item_ok || !prod_ok {
            missing_recipe_items += 1;
        }
    }
    if missing_recipe_items > 5 {
        return Err(format!(
            "recipes.csv has {missing_recipe_items} entries referencing missing item IDs"
        ));
    }

    let mut valid_dye_id: Option<i32> = None;
    for sym in &henna.symbols {
        let Some(dye_id) = sym
            .get("dyeSelfId")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
        else {
            continue;
        };
        if !item_by_id.contains_key(&dye_id) {
            return Err(format!("henna symbol references missing dye item {dye_id}"));
        }
        if valid_dye_id.is_none() {
            valid_dye_id = i32::try_from(dye_id).ok();
        }
    }
    let dye_item_id = valid_dye_id.ok_or("no valid dye item discovered from c4-henna.json")?;

    // Check weapon_sa.json exists and confirms SA weapon pairs exist in catalog.
    let sa_path = data_dir.join("Items").join("weapon_sa.json");
    if !sa_path.is_file() {
        return Err(format!("missing required catalog file {}", sa_path.display()));
    }
    let raw = fs::read_to_string(&sa_path)
        .map_err(|e| format!("failed to read {}: {e}", sa_path.display()))?;
    let doc: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("invalid JSON in {}: {e}", sa_path.display()))?;
    let sa_count = doc
        .get("weapons")
        .and_then(Value::as_object)
        .map_or(0, serde_json::Map::len);
    if sa_count < 100 {
        return Err(format!("weapon_sa.json has only {sa_count} weapons"));
    }

    // Dynamically pick representative items per category from the loaded catalog.
    let ng_weapon = find_item_id(&items, |it| {
        it.kind == "Weapon.Sword" && it.grade == "none" && it.p_atk > 0.0 && it.p_atk <= 20.0
    })
    .ok_or("catalog missing NG sword")?;
    let d_weapon_item = items
        .iter()
        .find(|it| it.kind == "Weapon.Sword" && it.grade == "d" && it.p_atk >= 50.0)
        .ok_or("catalog missing D sword")?;
    let d_weapon = i32::try_from(d_weapon_item.self_id).map_err(|_| "D weapon id overflow")?;
    let d_weapon_p_atk = d_weapon_item.p_atk;
    let c_weapon = find_item_id(&items, |it| {
        it.kind == "Weapon.Sword"
            && it.grade == "c"
            && it.p_atk > d_weapon_p_atk
            && it.self_id != 4682
    })
    .ok_or("catalog missing C sword stronger than selected D sword")?;
    let d_armor = find_item_id(&items, |it| {
        matches!(
            it.kind.as_str(),
            "Armor.Leather" | "Armor.Chain" | "Armor.Fabric" | "Armor.Wear"
        ) && it.grade == "d"
            && it.p_def >= 30.0
            && (it.slot == 10 || it.slot == 15)
    })
    .ok_or("catalog missing D chest/full-body armor")?;
    let d_jewel = find_item_id(&items, |it| {
        it.kind == "Armor.Jewel" && it.grade == "d" && it.m_def >= 15.0
    })
    .ok_or("catalog missing D jewel")?;
    let c_jewel = find_item_id(&items, |it| {
        it.kind == "Armor.Jewel" && it.grade == "c" && it.m_def >= 25.0
    })
    .ok_or("catalog missing C jewel")?;
    let d_bow = find_item_id(&items, |it| {
        it.kind == "Weapon.Bow" && it.grade == "d" && it.p_atk >= 80.0
    })
    .ok_or("catalog missing D bow")?;
    let d_arrow = find_item_id(&items, |it| {
        it.kind == "Other.Arrow" && it.name.to_ascii_lowercase().contains("bone")
    })
    .or_else(|| find_item_id(&items, |it| it.kind == "Other.Arrow"))
    .ok_or("catalog missing D arrow")?;

    let soulshot_d = find_item_id(&items, |it| {
        it.kind == "Other.Shot" && it.name == "Soulshot: D-grade"
    })
    .ok_or("catalog missing Soulshot: D-grade")?;
    let soulshot_c = find_item_id(&items, |it| {
        it.kind == "Other.Shot" && it.name == "Soulshot: C-grade"
    })
    .ok_or("catalog missing Soulshot: C-grade")?;
    let spiritshot_d = find_item_id(&items, |it| {
        it.kind == "Other.Shot" && it.name == "Spiritshot: D-grade"
    })
    .ok_or("catalog missing Spiritshot: D-grade")?;

    // Dynamically discover consumable potions backed by ITEM_SKILLS (buff potions + heal/mana/CP potions).
    let skill_by_item: HashMap<i32, i32> = ITEM_SKILLS
        .iter()
        .filter(|s| s.consume && s.handler.is_none() && s.teleport.is_none())
        .map(|s| (s.self_id, s.skill_id))
        .collect();
    let mut buff_potions = Vec::new();
    let mut consumable_potions = Vec::new();
    let mut seen_potion_skills: HashSet<i32> = HashSet::new();
    for it in &items {
        if it.kind != "Other.Potion" {
            continue;
        }
        let Ok(id_i32) = i32::try_from(it.self_id) else {
            continue;
        };
        let Some(&skill_id) = skill_by_item.get(&id_i32) else {
            continue;
        };
        let lower = it.name.to_ascii_lowercase();
        // Buff potions (Haste/Alacrity/Swift Attack/Magic Haste) vs instant/HoT heal/mana/CP potions.
        // Deduplicate by skill_id so back-to-back live uses do not collide on identical skill reuse timers.
        if (lower.contains("haste") || lower.contains("alacrity") || lower.contains("swift attack"))
            && buff_potions.len() < 4
            && seen_potion_skills.insert(skill_id)
        {
            buff_potions.push(id_i32);
        } else if (skill_id == 2005 || skill_id == 2037 || skill_id == 2166 || skill_id == 2031 || skill_id == 2032)
            && consumable_potions.len() < 5
            && seen_potion_skills.insert(skill_id)
        {
            consumable_potions.push(id_i32);
        }
    }
    if buff_potions.is_empty() || consumable_potions.len() < 3 {
        return Err(format!(
            "insufficient catalog potions discovered: buff={buff_potions:?}, consumable={consumable_potions:?}"
        ));
    }

    // Dynamically pick a level-1 Common recipe (positive control for Human) and a Dwarven recipe (negative control).
    let common_recipe_item_id = recipes
        .iter()
        .find(|r| {
            r.common
                && r.level == 1
                && u32::try_from(r.item_id).is_ok_and(|id| item_by_id.contains_key(&id))
        })
        .map(|r| r.item_id)
        .ok_or("catalog missing level-1 common recipe scroll")?;
    let dwarven_recipe_item_id = recipes
        .iter()
        .find(|r| {
            !r.common
                && r.level >= 1
                && u32::try_from(r.item_id).is_ok_and(|id| item_by_id.contains_key(&id))
        })
        .map(|r| r.item_id)
        .ok_or("catalog missing dwarven recipe scroll")?;

    // Dynamically pick a non-droppable quest item from Other.Quest.
    let quest_item_id = find_item_id(&items, |it| {
        it.kind == "Other.Quest" && !it.drop && it.stackable
    })
    .ok_or("catalog missing Other.Quest item")?;

    // Verify quest catalog completeness.
    if !quests.disabled_quest_ids.is_empty() {
        return Err(format!(
            "expected 0 disabled quests in catalog, got {:?}",
            quests.disabled_quest_ids
        ));
    }
    if quests.registered_quest_ids.len() < 150 {
        return Err(format!(
            "expected >= 150 registered quests, got {}",
            quests.registered_quest_ids.len()
        ));
    }

    // Load live NPC spawns to dynamically locate Symbol Maker + eligible Quest start NPCs!
    let (spawns_map, _, _) = load_npc_spawns_map(data_dir)?;
    let npc_first_coord = |npc_id: u32| -> Option<(i32, i32, i32)> {
        spawns_map
            .get(&npc_id)?
            .iter()
            .flat_map(|e| e.coords.iter())
            .next()
            .map(|c| (c.x, c.y, c.z))
    };

    let symbol_maker_npc = [8046u32, 8047, 8048, 8049, 8050, 8051]
        .iter()
        .find_map(|&nid| npc_first_coord(nid).map(|pos| (nid as i32, pos)))
        .ok_or("catalog missing spawned Symbol Maker NPC (8046..=8051)")?;

    // Dynamically discover Human Fighter (race 0, class 0, level 30) eligible quests from low_level_defs.
    let mut seen_start_npcs: HashSet<i32> = HashSet::new();
    let mut quest_fixtures: Vec<(i32, i32, (i32, i32, i32))> = Vec::new();
    let mut extra_quest_npcs: Vec<(i32, i32, (i32, i32, i32))> = Vec::new();
    for def in low_level_defs::definitions() {
        let race_ok = def.race.is_none_or(|r| r == 0)
            && (def.races.is_empty() || def.races.contains(&0));
        let class_ok = def.classes.is_empty() || def.classes.contains(&0);
        if !race_ok || !class_ok || def.min_level > 30 || !def.required_any.is_empty() {
            continue;
        }
        let Ok(npc_u32) = u32::try_from(def.start_npc) else {
            continue;
        };
        let Some(spot) = npc_first_coord(npc_u32) else {
            continue;
        };
        if !seen_start_npcs.insert(def.start_npc) {
            continue;
        }
        if quest_fixtures.len() < 17 {
            quest_fixtures.push((def.id, def.start_npc, spot));
        } else if extra_quest_npcs.len() < 10 {
            extra_quest_npcs.push((def.id, def.start_npc, spot));
        }
    }
    if quest_fixtures.len() < 17 {
        return Err(format!(
            "dynamic quest discovery found only {} Human-eligible quests with spawns (need >= 17)",
            quest_fixtures.len()
        ));
    }
    if extra_quest_npcs.len() < 5 {
        return Err(format!(
            "dynamic quest discovery found only {} extra registered quest NPCs (need >= 5)",
            extra_quest_npcs.len()
        ));
    }

    Ok(DynamicItemSweepPlan {
        total_items: items.len(),
        category_counts: counts,
        ng_weapon,
        d_weapon,
        c_weapon,
        d_armor,
        d_jewel,
        c_jewel,
        d_bow,
        d_arrow,
        soulshot_d,
        soulshot_c,
        spiritshot_d,
        buff_potions,
        consumable_potions,
        dye_item_id,
        symbol_maker_npc,
        common_recipe_item_id,
        dwarven_recipe_item_id,
        quest_item_id,
        registered_quests_count: quests.registered_quest_ids.len(),
        quest_fixtures,
        extra_quest_npcs,
    })
}

fn admin_give_item(
    client: &mut C4WireClient,
    target_name: &str,
    item_id: i32,
    amount: i32,
    timeout: Duration,
) -> Result<(), String> {
    open_admin_panel(client, timeout)?;
    let seq = client.next_seq();
    client.bypass(&format!("admin-give-item {target_name} {item_id} {amount}"))?;
    client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("admin-give-item {target_name} {item_id} {amount} wait 0x1b: {e}"))?;
    client.pump(Duration::from_millis(80));
    Ok(())
}

fn latest_item_amount(client: &C4WireClient, item_id: i32) -> u32 {
    client
        .packet_log()
        .iter()
        .rev()
        .find(|p| p.opcode == Some(0x1b))
        .and_then(|p| decode_items_list(&p.body).ok())
        .map(|inv| {
            inv.items
                .into_iter()
                .filter(|it| it.item_id == item_id)
                .fold(0u32, |acc, it| acc.saturating_add(it.amount))
        })
        .unwrap_or(0)
}

fn latest_item_entry(client: &C4WireClient, item_id: i32) -> Option<crate::wire_client::ItemListEntry> {
    client
        .packet_log()
        .iter()
        .rev()
        .find(|p| p.opcode == Some(0x1b))
        .and_then(|p| decode_items_list(&p.body).ok())
        .and_then(|inv| inv.items.into_iter().find(|it| it.item_id == item_id && it.amount > 0))
}

fn decode_user_info_with_crit(buf: &[u8]) -> Result<(UserInfoPacket, i32), String> {
    let ui = decode_user_info(buf).map_err(|e| format!("decode UserInfo: {e}"))?;
    if buf.first() != Some(&0x04) {
        return Err("UserInfo opcode mismatch".to_string());
    }
    let mut pos = 1 + 16 + 4;
    if pos > buf.len() {
        return Err("UserInfo truncated before name".to_string());
    }
    while pos + 2 <= buf.len() {
        let code = u16::from_le_bytes([buf[pos], buf[pos + 1]]);
        pos += 2;
        if code == 0 {
            break;
        }
    }
    let offset = pos + 56 * 4;
    let slice = buf
        .get(offset..offset + 4)
        .ok_or_else(|| format!("UserInfo truncated at critical offset {offset}"))?;
    let crit = i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]);
    Ok((ui, crit))
}

fn toggle_equip_and_read(
    c: &mut C4WireClient,
    obj_id: i32,
    timeout: Duration,
) -> Result<(UserInfoPacket, i32), String> {
    let seq = c.next_seq();
    c.use_item(obj_id)?;
    let pkt = c
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x04))
        .map_err(|e| format!("wait UserInfo after UseItem({obj_id}): {e}"))?;
    c.pump(Duration::from_millis(60));
    decode_user_info_with_crit(&pkt.body)
}

fn enchant_once(
    c: &mut C4WireClient,
    scroll_item_id: i32,
    target_obj: i32,
    timeout: Duration,
) -> Result<i32, String> {
    let scroll_obj = latest_item_entry(c, scroll_item_id)
        .map(|it| it.object_id)
        .ok_or_else(|| format!("scroll {scroll_item_id} missing in latest ItemsList"))?;
    let seq_u = c.next_seq();
    c.use_item(scroll_obj)?;
    c.wait_packet(seq_u, timeout, |p| {
        p.opcode == Some(0x6f)
            && p.body.len() >= 5
            && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == scroll_item_id
    })
    .map_err(|e| format!("arm enchant scroll {scroll_item_id} missing 0x6f: {e}"))?;
    let seq_e = c.next_seq();
    c.enchant_item(target_obj)?;
    let res_pkt = c
        .wait_packet(seq_e, timeout, |p| p.opcode == Some(0x81) && p.body.len() >= 5)
        .map_err(|e| format!("EnchantResult (0x81) missing: {e}"))?;
    let code = i32::from_le_bytes([
        res_pkt.body[1],
        res_pkt.body[2],
        res_pkt.body[3],
        res_pkt.body[4],
    ]);
    let _ = c.wait_packet(seq_e, Duration::from_secs(2), |p| p.opcode == Some(0x1b));
    c.pump(Duration::from_millis(60));
    Ok(code)
}

fn run_equipment_consumables_sa_enchant(
    game_port: u16,
    plan: &DynamicItemSweepPlan,
    timeout: Duration,
) -> Result<String, String> {
    let (mut c, _) = login_or_create_char(game_port, "sw_iq_eq", "SwIqEq", 0, timeout)?;
    let res = (|| -> Result<String, String> {
        admin_set_level(&mut c, 52, timeout)?; // No grade penalty for NG/D/C items
        admin_give_adena(&mut c, "SwIqEq", 10_000_000, timeout)?;
        admin_teleport_and_appear(&mut c, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;

        // Unequip starter gear to establish clean baseline.
        let seq_il = c.next_seq();
        c.send_raw(&[0x0f])?;
        if let Ok(inv_pkt) = c.wait_packet(seq_il, timeout, |p| p.opcode == Some(0x1b))
            && let Ok(inv) = decode_items_list(&inv_pkt.body)
        {
            for it in inv.items.iter().filter(|i| i.equipped) {
                let _ = toggle_equip_and_read(&mut c, it.object_id, timeout);
            }
        }
        let ui_base = c
            .packet_log()
            .iter()
            .rev()
            .find(|p| p.opcode == Some(0x04))
            .and_then(|p| decode_user_info(&p.body).ok())
            .ok_or("missing baseline UserInfo")?;

        // 1. Multi-grade Weapons (D + C discovered from catalog): p_atk jump & exact revert.
        admin_give_item(&mut c, "SwIqEq", plan.d_weapon, 1, timeout)?;
        let wpn_obj = latest_item_entry(&c, plan.d_weapon)
            .map(|i| i.object_id)
            .ok_or_else(|| format!("D weapon {} missing", plan.d_weapon))?;
        let (ui_w_on, _) = toggle_equip_and_read(&mut c, wpn_obj, timeout)?;
        if ui_w_on.p_atk <= ui_base.p_atk {
            return Err(format!("weapon {} did not raise p_atk", plan.d_weapon));
        }
        let (ui_w_off, _) = toggle_equip_and_read(&mut c, wpn_obj, timeout)?;
        if ui_w_off.p_atk != ui_base.p_atk {
            return Err(format!("weapon {} unequip p_atk mismatch", plan.d_weapon));
        }

        admin_give_item(&mut c, "SwIqEq", plan.c_weapon, 1, timeout)?;
        let c_wpn_obj = latest_item_entry(&c, plan.c_weapon)
            .map(|i| i.object_id)
            .ok_or_else(|| format!("C weapon {} missing", plan.c_weapon))?;
        let (ui_cw_on, _) = toggle_equip_and_read(&mut c, c_wpn_obj, timeout)?;
        if ui_cw_on.p_atk <= ui_w_on.p_atk {
            return Err(format!(
                "C weapon {} p_atk ({}) did not exceed D weapon ({})",
                plan.c_weapon, ui_cw_on.p_atk, ui_w_on.p_atk
            ));
        }
        let _ = toggle_equip_and_read(&mut c, c_wpn_obj, timeout)?;

        // 2. Armors (D catalog armor): p_def delta & revert.
        admin_give_item(&mut c, "SwIqEq", plan.d_armor, 1, timeout)?;
        let arm_obj = latest_item_entry(&c, plan.d_armor)
            .map(|i| i.object_id)
            .ok_or_else(|| format!("D armor {} missing", plan.d_armor))?;
        let (ui_a_on, _) = toggle_equip_and_read(&mut c, arm_obj, timeout)?;
        if ui_a_on.p_def <= ui_base.p_def {
            return Err(format!("armor {} did not raise p_def", plan.d_armor));
        }
        let (ui_a_off, _) = toggle_equip_and_read(&mut c, arm_obj, timeout)?;
        if ui_a_off.p_def != ui_base.p_def {
            return Err(format!("armor {} unequip p_def mismatch", plan.d_armor));
        }

        // 3. Multi-grade Jewels (D + C catalog jewels): m_def delta & revert.
        for jewel_id in [plan.d_jewel, plan.c_jewel] {
            admin_give_item(&mut c, "SwIqEq", jewel_id, 1, timeout)?;
            let jwl_obj = latest_item_entry(&c, jewel_id)
                .map(|i| i.object_id)
                .ok_or_else(|| format!("jewel {jewel_id} missing"))?;
            let (ui_j_on, _) = toggle_equip_and_read(&mut c, jwl_obj, timeout)?;
            if ui_j_on.m_def <= ui_base.m_def {
                return Err(format!("jewel {jewel_id} did not raise m_def"));
            }
            let (ui_j_off, _) = toggle_equip_and_read(&mut c, jwl_obj, timeout)?;
            if ui_j_off.m_def != ui_base.m_def {
                return Err(format!("jewel {jewel_id} unequip m_def mismatch"));
            }
        }

        // 4. Bow + Arrows (catalog D bow + D arrows): arrows present + bow equips cleanly.
        admin_give_item(&mut c, "SwIqEq", plan.d_bow, 1, timeout)?;
        admin_give_item(&mut c, "SwIqEq", plan.d_arrow, 50, timeout)?;
        let bow_obj = latest_item_entry(&c, plan.d_bow)
            .map(|i| i.object_id)
            .ok_or_else(|| format!("D bow {} missing", plan.d_bow))?;
        if latest_item_amount(&c, plan.d_arrow) != 50 {
            return Err(format!("D arrow {} count mismatch", plan.d_arrow));
        }
        let (ui_bow, _) = toggle_equip_and_read(&mut c, bow_obj, timeout)?;
        if ui_bow.p_atk <= ui_base.p_atk {
            return Err(format!("D bow {} did not raise p_atk", plan.d_bow));
        }
        let _ = toggle_equip_and_read(&mut c, bow_obj, timeout)?;

        // 5. Shots: D weapon equipped -> C soulshot rejected (neg) -> D soulshot & D spiritshot charge (pos).
        let _ = toggle_equip_and_read(&mut c, wpn_obj, timeout)?;
        admin_give_item(&mut c, "SwIqEq", plan.soulshot_c, 10, timeout)?;
        admin_give_item(&mut c, "SwIqEq", plan.soulshot_d, 10, timeout)?;
        admin_give_item(&mut c, "SwIqEq", plan.spiritshot_d, 10, timeout)?;
        let ssc_obj = latest_item_entry(&c, plan.soulshot_c)
            .map(|i| i.object_id)
            .ok_or("Soulshot C missing")?;
        let seq_ssc = c.next_seq();
        c.use_item(ssc_obj)?;
        c.auto_soulshot(plan.soulshot_c, true)?;
        c.pump(Duration::from_millis(250));
        let bad_auto = c.packets_from(seq_ssc).any(|p| {
            p.opcode == Some(0xfe)
                && decode_ex_auto_soul_shot(&p.body)
                    .is_ok_and(|(id, enabled)| id == plan.soulshot_c && enabled)
        });
        if bad_auto || latest_item_amount(&c, plan.soulshot_c) != 10 {
            return Err("mismatched Soulshot C was wrongly accepted on D weapon".to_string());
        }
        for shot_id in [plan.soulshot_d, plan.spiritshot_d] {
            let shot_obj = latest_item_entry(&c, shot_id)
                .map(|i| i.object_id)
                .ok_or_else(|| format!("shot {shot_id} missing"))?;
            let seq_s = c.next_seq();
            c.use_item(shot_obj)?;
            c.wait_packet(seq_s, timeout, |p| {
                p.opcode == Some(0x1b)
                    && decode_items_list(&p.body).is_ok_and(|inv| {
                        inv.items
                            .iter()
                            .filter(|i| i.item_id == shot_id)
                            .map(|i| i.amount)
                            .sum::<u32>()
                            < 10
                    })
            })
            .map_err(|e| format!("shot {shot_id} did not consume on charge: {e}"))?;
            c.pump(Duration::from_millis(80));
        }
        let _ = toggle_equip_and_read(&mut c, wpn_obj, timeout)?;

        // 6. Dynamic Potions sweep: catalog buff potions (0x7f + consume) + consumable potions (consume).
        let mut potions_exercised = 0usize;
        for &pot_id in &plan.buff_potions {
            admin_give_item(&mut c, "SwIqEq", pot_id, 2, timeout)?;
            let pot_obj = latest_item_entry(&c, pot_id)
                .map(|i| i.object_id)
                .ok_or_else(|| format!("buff potion {pot_id} missing"))?;
            let seq_p = c.next_seq();
            c.use_item(pot_obj)?;
            c.wait_packet(seq_p, timeout, |p| {
                p.opcode == Some(0x7f)
                    && decode_abnormal_status_entries(&p.body).is_ok_and(|es| !es.is_empty())
            })
            .map_err(|e| format!("buff potion {pot_id} missing AbnormalStatusUpdate 0x7f: {e}"))?;
            c.pump(Duration::from_millis(80));
            if latest_item_amount(&c, pot_id) != 1 {
                return Err(format!(
                    "buff potion {pot_id} count expected 1, got {}",
                    latest_item_amount(&c, pot_id)
                ));
            }
            potions_exercised += 1;
        }
        for &pot_id in &plan.consumable_potions {
            admin_give_item(&mut c, "SwIqEq", pot_id, 2, timeout)?;
            let pot_obj = latest_item_entry(&c, pot_id)
                .map(|i| i.object_id)
                .ok_or_else(|| format!("consumable potion {pot_id} missing"))?;
            let seq_p = c.next_seq();
            c.use_item(pot_obj)?;
            c.wait_packet(seq_p, timeout, |p| p.opcode == Some(0x1b))
                .map_err(|e| format!("consumable potion {pot_id} missing ItemsList 0x1b: {e}"))?;
            if latest_item_amount(&c, pot_id) != 1 {
                return Err(format!(
                    "consumable potion {pot_id} count expected 1, got {}",
                    latest_item_amount(&c, pot_id)
                ));
            }
            potions_exercised += 1;
        }

        // 7. Special Abilities (SA): Stormbringer (72) vs Stormbringer - Focus (4682) crit delta & revert.
        admin_give_item(&mut c, "SwIqEq", ITEM_C_BASE_SWORD, 1, timeout)?;
        admin_give_item(&mut c, "SwIqEq", ITEM_C_SA_FOCUS, 1, timeout)?;
        let sb_obj = latest_item_entry(&c, ITEM_C_BASE_SWORD)
            .map(|i| i.object_id)
            .ok_or("Stormbringer (72) missing")?;
        let sa_obj = latest_item_entry(&c, ITEM_C_SA_FOCUS)
            .map(|i| i.object_id)
            .ok_or("Stormbringer - Focus (4682) missing")?;
        let (_, crit_base) = toggle_equip_and_read(&mut c, sb_obj, timeout)?;
        let (_, crit_sa) = toggle_equip_and_read(&mut c, sa_obj, timeout)?;
        if crit_sa - crit_base < 50 {
            return Err(format!("SA Focus crit delta too small ({crit_base} -> {crit_sa})"));
        }
        let (_, crit_back) = toggle_equip_and_read(&mut c, sb_obj, timeout)?;
        if crit_back != crit_base {
            return Err(format!("SA Focus crit did not revert ({crit_back} vs {crit_base})"));
        }
        let _ = toggle_equip_and_read(&mut c, sb_obj, timeout)?;

        // 8. Recipes (catalog Common lv.1 positive control vs Dwarven negative control on Human).
        admin_give_item(&mut c, "SwIqEq", plan.common_recipe_item_id, 2, timeout)?;
        admin_give_item(&mut c, "SwIqEq", plan.dwarven_recipe_item_id, 2, timeout)?;
        let dw_obj = latest_item_entry(&c, plan.dwarven_recipe_item_id)
            .map(|i| i.object_id)
            .ok_or("dwarven recipe scroll missing")?;
        c.use_item(dw_obj)?;
        c.pump(Duration::from_millis(200));
        if latest_item_amount(&c, plan.dwarven_recipe_item_id) != 2 {
            return Err(format!(
                "dwarven recipe {} was wrongly consumed by Human character",
                plan.dwarven_recipe_item_id
            ));
        }
        let cm_obj = latest_item_entry(&c, plan.common_recipe_item_id)
            .map(|i| i.object_id)
            .ok_or("common recipe scroll missing")?;
        let seq_rec = c.next_seq();
        c.use_item(cm_obj)?;
        c.wait_packet(seq_rec, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("common recipe {} learn missing 0x1b: {e}", plan.common_recipe_item_id))?;
        c.pump(Duration::from_millis(80));
        if latest_item_amount(&c, plan.common_recipe_item_id) != 1 {
            return Err(format!(
                "common recipe {} expected 1 remaining after learn, got {}",
                plan.common_recipe_item_id,
                latest_item_amount(&c, plan.common_recipe_item_id)
            ));
        }
        let seq_rb = c.next_seq();
        c.recipe_book_open(1)?;
        let rb_pkt = c
            .wait_packet(seq_rb, timeout, |p| p.opcode == Some(0xd6) && p.body.len() >= 13)
            .map_err(|e| format!("common RecipeBookItemList (0xd6) missing: {e}"))?;
        let rec_count = i32::from_le_bytes([
            rb_pkt.body[9],
            rb_pkt.body[10],
            rb_pkt.body[11],
            rb_pkt.body[12],
        ]);
        if rec_count < 1 {
            return Err(format!("common RecipeBookItemList (0xd6) had count={rec_count} < 1"));
        }

        // 9. Dyes (Other.Tattoo from c4-henna.json) + Symbol Maker dialog.
        admin_give_item(&mut c, "SwIqEq", plan.dye_item_id, 10, timeout)?;
        if latest_item_amount(&c, plan.dye_item_id) != 10 {
            return Err(format!("dye item {} missing after grant", plan.dye_item_id));
        }
        let (sm_id, sm_spot) = plan.symbol_maker_npc;
        let (_, html) = talk_to_npc_at(&mut c, sm_id, sm_spot, timeout)?;
        if html.trim().is_empty() {
            return Err(format!("Symbol Maker {sm_id} returned empty HTML"));
        }
        admin_teleport_and_appear(&mut c, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;

        // 10. Quest item (Other.Quest): inventory grant + non-droppable negative control.
        admin_give_item(&mut c, "SwIqEq", plan.quest_item_id, 3, timeout)?;
        let qi_obj = latest_item_entry(&c, plan.quest_item_id)
            .map(|i| i.object_id)
            .ok_or_else(|| format!("quest item {} missing", plan.quest_item_id))?;
        c.drop_item(qi_obj, 1, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2)?;
        c.pump(Duration::from_millis(200));
        let seq_inv = c.next_seq();
        c.send_raw(&[0x0f])?;
        c.wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("quest item {} inventory refresh 0x1b missing: {e}", plan.quest_item_id))?;
        if latest_item_amount(&c, plan.quest_item_id) != 3 {
            return Err(format!(
                "quest item {} was wrongly dropped (remaining={})",
                plan.quest_item_id,
                latest_item_amount(&c, plan.quest_item_id)
            ));
        }

        // 11. Enchanting: negative controls (unarmed + grade mismatch on NG weapon) + safe +0->+3 weapon & armor.
        let seq_un = c.next_seq();
        c.enchant_item(wpn_obj)?;
        let un_pkt = c
            .wait_packet(seq_un, timeout, |p| p.opcode == Some(0x81) && p.body.len() >= 5)
            .map_err(|e| format!("unarmed enchant missing 0x81: {e}"))?;
        let un_code = i32::from_le_bytes([
            un_pkt.body[1],
            un_pkt.body[2],
            un_pkt.body[3],
            un_pkt.body[4],
        ]);
        if un_code != 2 {
            return Err(format!("unarmed enchant expected code 2, got {un_code}"));
        }

        admin_give_item(&mut c, "SwIqEq", plan.ng_weapon, 1, timeout)?;
        let ng_obj = latest_item_entry(&c, plan.ng_weapon)
            .map(|i| i.object_id)
            .ok_or("NG weapon missing")?;
        let _ = admin_shop_buy(&mut c, "enchant-weapon-normal", ITEM_ENCHANT_WPN_D, 4, timeout)?;
        let _ = admin_shop_buy(&mut c, "enchant-armor-normal", ITEM_ENCHANT_ARM_D, 3, timeout)?;

        let bad_code = enchant_once(&mut c, ITEM_ENCHANT_WPN_D, ng_obj, timeout)?;
        if bad_code != 2 || latest_item_amount(&c, ITEM_ENCHANT_WPN_D) != 4 {
            return Err(format!(
                "NG weapon D-enchant expected code=2 & 4 scrolls left, got code={bad_code}, scrolls={}",
                latest_item_amount(&c, ITEM_ENCHANT_WPN_D)
            ));
        }

        for step in 1..=3i16 {
            let code = enchant_once(&mut c, ITEM_ENCHANT_WPN_D, wpn_obj, timeout)?;
            if code != 0 {
                return Err(format!("safe weapon enchant +{step} failed with code {code}"));
            }
            let ench = latest_item_entry(&c, plan.d_weapon).map(|i| i.enchant).unwrap_or(-1);
            if ench != step {
                return Err(format!("weapon {} enchant mismatch after +{step}: got {ench}", plan.d_weapon));
            }
        }
        for step in 1..=3i16 {
            let code = enchant_once(&mut c, ITEM_ENCHANT_ARM_D, arm_obj, timeout)?;
            if code != 0 {
                return Err(format!("safe armor enchant +{step} failed with code {code}"));
            }
            let ench = latest_item_entry(&c, plan.d_armor).map(|i| i.enchant).unwrap_or(-1);
            if ench != step {
                return Err(format!("armor {} enchant mismatch after +{step}: got {ench}", plan.d_armor));
            }
        }

        let (ui_w3, _) = toggle_equip_and_read(&mut c, wpn_obj, timeout)?;
        let (ui_a3, _) = toggle_equip_and_read(&mut c, arm_obj, timeout)?;
        if ui_w3.p_atk <= ui_w_on.p_atk {
            return Err(format!("+3 weapon p_atk did not exceed +0 ({} vs {})", ui_w3.p_atk, ui_w_on.p_atk));
        }
        if ui_a3.p_def <= ui_a_on.p_def {
            return Err(format!("+3 armor p_def did not exceed +0 ({} vs {})", ui_a3.p_def, ui_a_on.p_def));
        }

        // 12. Scrolls: Blessed Scroll of Escape (1538, 2s cast) -> 0x48 + 0x28 + consumed.
        admin_give_item(&mut c, "SwIqEq", ITEM_BLESSED_SOE, 2, timeout)?;
        let bsoe_obj = latest_item_entry(&c, ITEM_BLESSED_SOE)
            .map(|i| i.object_id)
            .ok_or("Blessed Scroll of Escape (1538) missing")?;
        let seq_soe = c.next_seq();
        c.use_item(bsoe_obj)?;
        c.wait_packet(seq_soe, timeout, |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 2036)
        })
        .map_err(|e| format!("Blessed Scroll of Escape missing MagicSkillUse (2036): {e}"))?;
        c.wait_packet(seq_soe, Duration::from_secs(6), |p| p.opcode == Some(0x28))
            .map_err(|e| format!("Blessed Scroll of Escape missing TeleportToLocation (0x28): {e}"))?;
        c.pump(Duration::from_millis(200));
        if latest_item_amount(&c, ITEM_BLESSED_SOE) != 1 {
            return Err(format!(
                "Blessed Scroll of Escape expected 1 remaining, got {}",
                latest_item_amount(&c, ITEM_BLESSED_SOE)
            ));
        }

        Ok(format!(
            "items(catalog={},cats=10[w:{},a:{},j:{},pot:{},scr:{},sh:{},arr:{},dye:{},rec:{},q:{}],potions_live={potions_exercised},bow+arr,dye+sm,rec_cm_ok/dw_rej,qitem_nodrop,sa={crit_base}->{crit_sa},ench=+3)",
            plan.total_items,
            plan.category_counts.weapons,
            plan.category_counts.armors,
            plan.category_counts.jewels,
            plan.category_counts.potions,
            plan.category_counts.scrolls,
            plan.category_counts.shots,
            plan.category_counts.arrows,
            plan.category_counts.dyes,
            plan.category_counts.recipes,
            plan.category_counts.quest_items,
        ))
    })();
    c.logout_graceful(Duration::from_secs(2));
    res
}

fn fetch_quest_list(
    c: &mut C4WireClient,
    timeout: Duration,
) -> Result<Vec<crate::wire_client::QuestListEntry>, String> {
    let seq = c.next_seq();
    c.quest_list()?;
    let pkt = c
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x80))
        .map_err(|e| format!("wait QuestList (0x80): {e}"))?;
    decode_quest_list(&pkt.body).map_err(|e| format!("decode QuestList (0x80): {e}"))
}

fn run_quests_lifecycle_and_16_cap(
    game_port: u16,
    plan: &DynamicItemSweepPlan,
    timeout: Duration,
) -> Result<String, String> {
    let (mut c, _) = login_or_create_char(game_port, "sw_iq_qst", "SwIqQst", 0, timeout)?;
    let res = (|| -> Result<String, String> {
        admin_set_level(&mut c, 30, timeout)?;

        // 1. Single quest start -> progress dialog -> bogus abort (neg) -> real abort lifecycle.
        let (q0, npc0, spot0) = plan.quest_fixtures[0];
        let (_, greet_html) = talk_to_npc_at(&mut c, npc0, spot0, timeout)?;
        if greet_html.trim().is_empty() {
            return Err(format!("NPC {npc0} returned empty NpcHtmlMessage for Q{q0}"));
        }
        let seq_st = c.next_seq();
        c.bypass(&format!("quest {q0} start"))?;
        c.wait_packet(seq_st, timeout, |p| {
            p.opcode == Some(0x80)
                && decode_quest_list(&p.body)
                    .is_ok_and(|ql| ql.iter().any(|e| e.quest_id == q0 && e.state > 0))
        })
        .map_err(|e| format!("Q{q0} did not appear with state>0 in QuestList 0x80: {e}"))?;

        let (_, prog_html) = talk_to_npc_at(&mut c, npc0, spot0, timeout)?;
        if prog_html.trim().is_empty() {
            return Err(format!("NPC {npc0} returned empty in-progress HTML for Q{q0}"));
        }

        // Negative control: aborting bogus quest 9999 leaves Q{q0} intact.
        c.quest_abort(9999)?;
        c.pump(Duration::from_millis(160));
        let ql_after_bogus = fetch_quest_list(&mut c, timeout)?;
        if !ql_after_bogus.iter().any(|e| e.quest_id == q0) {
            return Err(format!("bogus quest_abort(9999) corrupted active Q{q0}"));
        }

        c.quest_abort(q0)?;
        c.pump(Duration::from_millis(180));
        let ql_after_cancel = fetch_quest_list(&mut c, timeout)?;
        if ql_after_cancel.iter().any(|e| e.quest_id == q0) {
            return Err(format!("quest_abort({q0}) failed to remove Q{q0} from QuestList"));
        }

        // 2. Dynamic 16-quest active cap using catalog-discovered quests & spawned NPCs.
        let mut accepted = Vec::new();
        for &(qid, npc_id, spot) in &plan.quest_fixtures[..16] {
            let (_, html) = talk_to_npc_at(&mut c, npc_id, spot, timeout)?;
            if html.trim().is_empty() {
                return Err(format!("empty NpcHtml from NPC {npc_id} for Q{qid}"));
            }
            let seq = c.next_seq();
            c.bypass(&format!("quest {qid} start"))?;
            c.wait_packet(seq, timeout, |p| {
                p.opcode == Some(0x80)
                    && decode_quest_list(&p.body)
                        .is_ok_and(|list| list.iter().any(|e| e.quest_id == qid))
            })
            .map_err(|e| format!("quest Q{qid} missing from QuestList after start at NPC {npc_id}: {e}"))?;
            accepted.push(qid);
        }

        // Negative control: 17th dynamically discovered quest MUST be rejected when 16 are active.
        let (q17, npc17, spot17) = plan.quest_fixtures[16];
        talk_to_npc_at(&mut c, npc17, spot17, timeout)?;
        c.bypass(&format!("quest {q17} start"))?;
        c.pump(Duration::from_millis(240));
        let ql17 = fetch_quest_list(&mut c, timeout)?;
        if ql17.len() > 16 || ql17.iter().any(|e| e.quest_id == q17) {
            return Err(format!(
                "17th quest Q{q17} was wrongly accepted (count={}, has_q17={})",
                ql17.len(),
                ql17.iter().any(|e| e.quest_id == q17)
            ));
        }

        // Slot-release positive control: abort 1st quest -> accept 17th quest.
        let abort_q = accepted[0];
        c.quest_abort(abort_q)?;
        c.pump(Duration::from_millis(180));
        let ql_15 = fetch_quest_list(&mut c, timeout)?;
        if ql_15.len() != 15 {
            return Err(format!("expected 15 quests after abort Q{abort_q}, got {}", ql_15.len()));
        }
        talk_to_npc_at(&mut c, npc17, spot17, timeout)?;
        c.bypass(&format!("quest {q17} start"))?;
        c.pump(Duration::from_millis(240));
        let ql_retry = fetch_quest_list(&mut c, timeout)?;
        if ql_retry.len() != 16 || !ql_retry.iter().any(|e| e.quest_id == q17) {
            return Err(format!(
                "17th quest Q{q17} failed to accept after freeing slot (count={})",
                ql_retry.len()
            ));
        }

        // 3. Additional live greeting probes across extra catalog-discovered registered quest NPCs.
        let mut extra_probed = 0usize;
        for &(qid, npc_id, spot) in &plan.extra_quest_npcs {
            let (_, html) = talk_to_npc_at(&mut c, npc_id, spot, timeout)?;
            if html.trim().is_empty() {
                return Err(format!("extra quest NPC {npc_id} (Q{qid}) returned empty HTML"));
            }
            extra_probed += 1;
        }

        Ok(format!(
            "quests(registered={},lifecycle=Q{q0},cap16_ok,q{q17}_rej_at_16,abort_q{abort_q}_freed,extra_npcs={extra_probed})",
            plan.registered_quests_count
        ))
    })();
    c.logout_graceful(Duration::from_secs(2));
    res
}

/// Executes the catalog-driven live-TCP items & quests sweep and records its verdict on `ctx`.
pub fn run_into(config: &OracleConfig, ctx: &mut OracleCtx) {
    if !config.matches_check(CHECK_ID) {
        return;
    }
    let started = Instant::now();
    let plan = match build_dynamic_catalog_plan(&config.data_dir) {
        Ok(p) => p,
        Err(err) => {
            record_check(
                ctx,
                CHECK_ID,
                GROUP,
                Err(fail_ev("catalog item/quest discovery failed", err)),
            );
            return;
        }
    };

    let _slot = config.acquire_server_slot();
    let timeout = config.timeout.max(Duration::from_secs(8));
    // Configure 0% enchant rate so safe +0..+3 enchanting genuinely proves C4 is_safe_enchant protection.
    let extra_ini = "[Enchant]\nweaponChance = 0\nmageWeaponChance = 0\narmorChance = 0\n";
    let (mut harness, game_port) =
        match spawn_parity_harness_with_extra_ini(config, "l2-sweep-items-quests-", false, extra_ini)
        {
            Ok(h) => h,
            Err(err) => {
                record_check(
                    ctx,
                    CHECK_ID,
                    GROUP,
                    Err(fail_msg(format!("spawn server failed: {err}"))),
                );
                return;
            }
        };

    let mut summaries = Vec::new();
    let mut failures = Vec::new();

    for (name, outcome) in [
        (
            "equipment_consumables_sa_enchant",
            run_equipment_consumables_sa_enchant(game_port, &plan, timeout),
        ),
        (
            "quests_lifecycle_and_16_cap",
            run_quests_lifecycle_and_16_cap(game_port, &plan, timeout),
        ),
    ] {
        match outcome {
            Ok(msg) => summaries.push(msg),
            Err(err) => failures.push(format!("{name}: {err}")),
        }
    }

    let exit = harness.stop_strict(CHECK_ID);
    match exit {
        Ok(st) if !st.clean => {
            failures.push("server did not exit cleanly".to_string());
            ctx.server_log_tail = Some(st.log_full);
        }
        Err(err) => failures.push(format!("server stop_strict failed: {err}")),
        Ok(_) => {}
    }

    let verdict = if failures.is_empty() {
        Ok(format!(
            "live TCP items & quests sweep passed ({} ms): {}",
            started.elapsed().as_millis(),
            summaries.join(", ")
        ))
    } else {
        Err(fail_ev(
            format!("live TCP items & quests sweep had {} failure(s)", failures.len()),
            failures.join("; "),
        ))
    };
    record_check(ctx, CHECK_ID, GROUP, verdict);
}
