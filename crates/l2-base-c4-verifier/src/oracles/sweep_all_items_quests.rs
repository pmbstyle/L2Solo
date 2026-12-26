//! Clean-room live-TCP exhaustive items & quests sweep oracle
//! (`exhaustive_sweeps::sweep_all_items_quests`).
//!
//! Boots a fresh isolated 0-bot `l2-server`, connects `C4WireClient` over live TCP
//! (zero SQL seeding), and verifies:
//! - Equipment categories (`ItemsList 0x1b`, `UserInfo 0x04`):
//!   - Weapons (equip/unequip `p_atk` delta & revert)
//!   - Armors (equip/unequip `p_def` delta & revert)
//!   - Jewels (equip/unequip `m_def` delta & revert)
//!   - Shots (grade mismatch negative control + matching grade charge positive control)
//!   - Scrolls (Scroll of Escape `736` cast `MagicSkillUse 0x48` skill `2013`)
//!   - Potions (Haste Potion `734` `AbnormalStatusUpdate 0x7f`, Greater Healing `1539`, Mana Potion `728`)
//!   - Special Abilities (Stormbringer `72` vs Stormbringer - Focus `4682` crit delta & revert)
//!   - Enchanting (`EnchantResult 0x81`: unarmed & grade-mismatch negative controls + safe `+0 -> +3` weapon & armor)
//! - Quest lifecycle (`NpcHtmlMessage 0x0f`, `QuestList 0x80`, `ItemsList 0x1b`):
//!   - Start -> in-progress dialog -> cancel/abort lifecycle + bogus abort negative control
//!   - 16-quest active cap: accept 16 distinct real quests via NPC dialogs, reject 17th (`Q340`),
//!     abort 1st quest to free slot, then verify 17th (`Q340`) is accepted.

use std::time::{Duration, Instant};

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

const ITEM_NG_SWORD: i32 = 1;
const ITEM_D_WEAPON: i32 = 129; // Sword of Revolution (D)
const ITEM_D_ARMOR: i32 = 396; // Salamander Skin Mail (D, full-body)
const ITEM_D_JEWEL: i32 = 847; // Red Crescent Earring (D)
const ITEM_C_BASE_SWORD: i32 = 72; // Stormbringer (C)
const ITEM_C_SA_FOCUS: i32 = 4682; // Stormbringer - Focus (C SA)
const ITEM_SOULSHOT_D: i32 = 1463;
const ITEM_SOULSHOT_C: i32 = 1464;
const ITEM_SPIRITSHOT_D: i32 = 2510;
const ITEM_BLESSED_SOE: i32 = 1538;
const ITEM_HASTE_POTION: i32 = 734;
const ITEM_GREATER_HEAL_POTION: i32 = 1539;
const ITEM_MANA_POTION: i32 = 728;
const ITEM_ENCHANT_WPN_D: i32 = 955;
const ITEM_ENCHANT_ARM_D: i32 = 956;

// 17 distinct Human-eligible quests with real NPC spawns.
const QUEST_FIXTURES: &[(i32, i32, (i32, i32, i32))] = &[
    (257, 7039, (-82_236, 241_573, -3_728)),
    (347, 7526, (115_315, -182_155, -1_444)),
    (325, 7336, (-14_005, 126_542, -3_148)),
    (259, 7497, (-114_685, 222_291, -2_925)),
    (362, 7957, (18_378, 145_052, -3_074)),
    (306, 7004, (-84_204, 240_403, -3_717)),
    (317, 7361, (45_610, 49_008, -3_059)),
    (379, 7074, (16_937, 144_041, -3_014)),
    (326, 7435, (-79_705, 155_131, -3_176)),
    (328, 7436, (-16_832, 210_256, -3_661)),
    (380, 7069, (16_236, 142_153, -2_688)),
    (298, 7333, (-16_623, 124_028, -3_118)),
    (369, 7376, (-79_557, 150_982, -3_043)),
    (370, 7612, (-16_895, 194_229, -4_207)),
    (330, 7469, (21_040, 144_608, -3_069)),
    (363, 7956, (17_025, 146_070, -3_074)),
    (340, 7385, (-77_291, 155_983, -3_191)),
];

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
    client.pump(Duration::from_millis(100));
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
    c.pump(Duration::from_millis(80));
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
    c.pump(Duration::from_millis(80));
    Ok(code)
}

fn run_equipment_consumables_sa_enchant(game_port: u16, timeout: Duration) -> Result<String, String> {
    let (mut c, _) = login_or_create_char(game_port, "sw_iq_eq", "SwIqEq", 0, timeout)?;
    let res = (|| -> Result<String, String> {
        admin_set_level(&mut c, 52, timeout)?; // No grade penalty for D/C items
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

        // 1. Weapons: D-grade Sword of Revolution (129) increases p_atk and reverts on unequip.
        admin_give_item(&mut c, "SwIqEq", ITEM_D_WEAPON, 1, timeout)?;
        let wpn_obj = latest_item_entry(&c, ITEM_D_WEAPON)
            .map(|i| i.object_id)
            .ok_or("D weapon 129 missing")?;
        let (ui_w_on, _) = toggle_equip_and_read(&mut c, wpn_obj, timeout)?;
        if ui_w_on.p_atk <= ui_base.p_atk {
            return Err(format!("weapon 129 did not raise p_atk ({} -> {})", ui_base.p_atk, ui_w_on.p_atk));
        }
        if !latest_item_entry(&c, ITEM_D_WEAPON).is_some_and(|i| i.equipped) {
            return Err("weapon 129 not marked equipped in ItemsList (0x1b)".to_string());
        }
        let (ui_w_off, _) = toggle_equip_and_read(&mut c, wpn_obj, timeout)?;
        if ui_w_off.p_atk != ui_base.p_atk {
            return Err(format!("weapon 129 unequip p_atk mismatch ({} vs {})", ui_w_off.p_atk, ui_base.p_atk));
        }

        // 2. Armors: D-grade full-body Salamander Skin Mail (396) raises p_def and reverts.
        admin_give_item(&mut c, "SwIqEq", ITEM_D_ARMOR, 1, timeout)?;
        let arm_obj = latest_item_entry(&c, ITEM_D_ARMOR)
            .map(|i| i.object_id)
            .ok_or("D armor 396 missing")?;
        let (ui_a_on, _) = toggle_equip_and_read(&mut c, arm_obj, timeout)?;
        if ui_a_on.p_def <= ui_base.p_def {
            return Err(format!("armor 396 did not raise p_def ({} -> {})", ui_base.p_def, ui_a_on.p_def));
        }
        let (ui_a_off, _) = toggle_equip_and_read(&mut c, arm_obj, timeout)?;
        if ui_a_off.p_def != ui_base.p_def {
            return Err(format!("armor 396 unequip p_def mismatch ({} vs {})", ui_a_off.p_def, ui_base.p_def));
        }

        // 3. Jewels: D-grade Red Crescent Earring (847) raises m_def and reverts.
        admin_give_item(&mut c, "SwIqEq", ITEM_D_JEWEL, 1, timeout)?;
        let jwl_obj = latest_item_entry(&c, ITEM_D_JEWEL)
            .map(|i| i.object_id)
            .ok_or("D jewel 847 missing")?;
        let (ui_j_on, _) = toggle_equip_and_read(&mut c, jwl_obj, timeout)?;
        if ui_j_on.m_def <= ui_base.m_def {
            return Err(format!("jewel 847 did not raise m_def ({} -> {})", ui_base.m_def, ui_j_on.m_def));
        }
        let (ui_j_off, _) = toggle_equip_and_read(&mut c, jwl_obj, timeout)?;
        if ui_j_off.m_def != ui_base.m_def {
            return Err(format!("jewel 847 unequip m_def mismatch ({} vs {})", ui_j_off.m_def, ui_base.m_def));
        }

        // 4. Shots: equip D-grade weapon (129); negative control C-shot (1464) rejected;
        // positive control D-soulshot (1463) & D-spiritshot (2510) charge and consume.
        let _ = toggle_equip_and_read(&mut c, wpn_obj, timeout)?;
        admin_give_item(&mut c, "SwIqEq", ITEM_SOULSHOT_C, 10, timeout)?;
        admin_give_item(&mut c, "SwIqEq", ITEM_SOULSHOT_D, 10, timeout)?;
        admin_give_item(&mut c, "SwIqEq", ITEM_SPIRITSHOT_D, 10, timeout)?;
        let ssc_obj = latest_item_entry(&c, ITEM_SOULSHOT_C)
            .map(|i| i.object_id)
            .ok_or("Soulshot C (1464) missing")?;
        let seq_ssc = c.next_seq();
        c.use_item(ssc_obj)?;
        c.auto_soulshot(ITEM_SOULSHOT_C, true)?;
        c.pump(Duration::from_millis(300));
        let bad_auto = c.packets_from(seq_ssc).any(|p| {
            p.opcode == Some(0xfe)
                && decode_ex_auto_soul_shot(&p.body)
                    .is_ok_and(|(id, enabled)| id == ITEM_SOULSHOT_C && enabled)
        });
        if bad_auto || latest_item_amount(&c, ITEM_SOULSHOT_C) != 10 {
            return Err(format!(
                "mismatched Soulshot C (1464) was wrongly accepted on D weapon (auto={bad_auto}, amt={})",
                latest_item_amount(&c, ITEM_SOULSHOT_C)
            ));
        }

        let ssd_obj = latest_item_entry(&c, ITEM_SOULSHOT_D)
            .map(|i| i.object_id)
            .ok_or("Soulshot D (1463) missing")?;
        let seq_ssd = c.next_seq();
        c.use_item(ssd_obj)?;
        c.wait_packet(seq_ssd, timeout, |p| {
            p.opcode == Some(0x1b)
                && decode_items_list(&p.body).is_ok_and(|inv| {
                    inv.items
                        .iter()
                        .filter(|i| i.item_id == ITEM_SOULSHOT_D)
                        .map(|i| i.amount)
                        .sum::<u32>()
                        < 10
                })
        })
        .map_err(|e| format!("Soulshot D (1463) did not consume on charge: {e}"))?;
        c.pump(Duration::from_millis(120));
        let sps_obj = latest_item_entry(&c, ITEM_SPIRITSHOT_D)
            .map(|i| i.object_id)
            .ok_or("Spiritshot D (2510) missing")?;
        let seq_sps = c.next_seq();
        c.use_item(sps_obj)?;
        c.wait_packet(seq_sps, timeout, |p| {
            p.opcode == Some(0x1b)
                && decode_items_list(&p.body).is_ok_and(|inv| {
                    inv.items
                        .iter()
                        .filter(|i| i.item_id == ITEM_SPIRITSHOT_D)
                        .map(|i| i.amount)
                        .sum::<u32>()
                        < 10
                })
        })
        .map_err(|e| format!("Spiritshot D (2510) did not consume on charge: {e}"))?;
        let _ = toggle_equip_and_read(&mut c, wpn_obj, timeout)?; // unequip D weapon

        // 5. Potions: Haste Potion (734) -> 0x7f buff + consumed; Greater Healing (1539) & Mana Potion (728) consumed.
        admin_give_item(&mut c, "SwIqEq", ITEM_HASTE_POTION, 3, timeout)?;
        admin_give_item(&mut c, "SwIqEq", ITEM_GREATER_HEAL_POTION, 3, timeout)?;
        admin_give_item(&mut c, "SwIqEq", ITEM_MANA_POTION, 3, timeout)?;
        let haste_obj = latest_item_entry(&c, ITEM_HASTE_POTION)
            .map(|i| i.object_id)
            .ok_or("Haste Potion (734) missing")?;
        let seq_hp = c.next_seq();
        c.use_item(haste_obj)?;
        c.wait_packet(seq_hp, timeout, |p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body).is_ok_and(|es| !es.is_empty())
        })
        .map_err(|e| format!("Haste Potion (734) missing AbnormalStatusUpdate 0x7f: {e}"))?;
        c.pump(Duration::from_millis(120));
        if latest_item_amount(&c, ITEM_HASTE_POTION) != 2 {
            return Err(format!(
                "Haste Potion (734) count expected 2, got {}",
                latest_item_amount(&c, ITEM_HASTE_POTION)
            ));
        }
        for pot_id in [ITEM_GREATER_HEAL_POTION, ITEM_MANA_POTION] {
            let pot_obj = latest_item_entry(&c, pot_id)
                .map(|i| i.object_id)
                .ok_or_else(|| format!("potion {pot_id} missing"))?;
            let seq_p = c.next_seq();
            c.use_item(pot_obj)?;
            c.wait_packet(seq_p, timeout, |p| p.opcode == Some(0x1b))
                .map_err(|e| format!("potion {pot_id} missing ItemsList 0x1b: {e}"))?;
            if latest_item_amount(&c, pot_id) != 2 {
                return Err(format!(
                    "potion {pot_id} count expected 2, got {}",
                    latest_item_amount(&c, pot_id)
                ));
            }
        }

        // 6. Special Abilities (SA): Stormbringer (72) vs Stormbringer - Focus (4682) crit jump & revert.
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
        let _ = toggle_equip_and_read(&mut c, sb_obj, timeout)?; // unequip

        // 7. Enchanting: negative controls (unarmed + grade mismatch on NG sword) + safe +0->+3 weapon & armor.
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

        admin_give_item(&mut c, "SwIqEq", ITEM_NG_SWORD, 1, timeout)?;
        let ng_obj = latest_item_entry(&c, ITEM_NG_SWORD)
            .map(|i| i.object_id)
            .ok_or("NG sword 1 missing")?;
        let _ = admin_shop_buy(&mut c, "enchant-weapon-normal", ITEM_ENCHANT_WPN_D, 4, timeout)?;
        let _ = admin_shop_buy(&mut c, "enchant-armor-normal", ITEM_ENCHANT_ARM_D, 3, timeout)?;

        // Negative control: D scroll on NG weapon -> EnchantResult(2), 0 scroll loss.
        let bad_code = enchant_once(&mut c, ITEM_ENCHANT_WPN_D, ng_obj, timeout)?;
        if bad_code != 2 || latest_item_amount(&c, ITEM_ENCHANT_WPN_D) != 4 {
            return Err(format!(
                "NG weapon D-enchant expected code=2 & 4 scrolls left, got code={bad_code}, scrolls={}",
                latest_item_amount(&c, ITEM_ENCHANT_WPN_D)
            ));
        }

        // Positive control: safe +0 -> +3 on D weapon (129) and D armor (396).
        for step in 1..=3i16 {
            let code = enchant_once(&mut c, ITEM_ENCHANT_WPN_D, wpn_obj, timeout)?;
            if code != 0 {
                return Err(format!("safe weapon enchant +{step} failed with code {code}"));
            }
            let ench = latest_item_entry(&c, ITEM_D_WEAPON).map(|i| i.enchant).unwrap_or(-1);
            if ench != step {
                return Err(format!("weapon 129 enchant mismatch after +{step}: got {ench}"));
            }
        }
        for step in 1..=3i16 {
            let code = enchant_once(&mut c, ITEM_ENCHANT_ARM_D, arm_obj, timeout)?;
            if code != 0 {
                return Err(format!("safe armor enchant +{step} failed with code {code}"));
            }
            let ench = latest_item_entry(&c, ITEM_D_ARMOR).map(|i| i.enchant).unwrap_or(-1);
            if ench != step {
                return Err(format!("armor 396 enchant mismatch after +{step}: got {ench}"));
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

        // 8. Scrolls: Blessed Scroll of Escape (1538, 2s cast) -> MagicSkillUse (0x48) + TeleportToLocation (0x28) + consumed (2 -> 1).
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
        .map_err(|e| format!("Blessed Scroll of Escape (1538) missing MagicSkillUse (skill 2036): {e}"))?;
        c.wait_packet(seq_soe, Duration::from_secs(6), |p| p.opcode == Some(0x28))
            .map_err(|e| format!("Blessed Scroll of Escape (1538) missing TeleportToLocation (0x28): {e}"))?;
        c.pump(Duration::from_millis(250));
        if latest_item_amount(&c, ITEM_BLESSED_SOE) != 1 {
            return Err(format!(
                "Blessed Scroll of Escape (1538) expected 1 remaining, got {}",
                latest_item_amount(&c, ITEM_BLESSED_SOE)
            ));
        }

        Ok(format!(
            "equip(wpn:{}->{},arm:{}->{},jwl:{}->{})+shots(D_ok,C_rej)+potions(3)+bsoe(2036)+sa_crit({crit_base}->{crit_sa})+enchant(+3:pAtk={}/pDef={})",
            ui_base.p_atk, ui_w_on.p_atk, ui_base.p_def, ui_a_on.p_def, ui_base.m_def, ui_j_on.m_def, ui_w3.p_atk, ui_a3.p_def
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

fn run_quests_lifecycle_and_16_cap(game_port: u16, timeout: Duration) -> Result<String, String> {
    let (mut c, _) = login_or_create_char(game_port, "sw_iq_qst", "SwIqQst", 0, timeout)?;
    let res = (|| -> Result<String, String> {
        admin_set_level(&mut c, 30, timeout)?;

        // 1. Single quest start -> progress dialog -> cancel/abort lifecycle + bogus abort negative control.
        let (q0, npc0, spot0) = QUEST_FIXTURES[0];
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

        // Talking again while active returns non-empty in-progress NpcHtmlMessage.
        let (_, prog_html) = talk_to_npc_at(&mut c, npc0, spot0, timeout)?;
        if prog_html.trim().is_empty() {
            return Err(format!("NPC {npc0} returned empty in-progress HTML for Q{q0}"));
        }

        // Negative control: aborting an unstarted/bogus quest ID (9999) leaves Q{q0} intact.
        c.quest_abort(9999)?;
        c.pump(Duration::from_millis(200));
        let ql_after_bogus = fetch_quest_list(&mut c, timeout)?;
        if !ql_after_bogus.iter().any(|e| e.quest_id == q0) {
            return Err(format!("bogus quest_abort(9999) corrupted active Q{q0}"));
        }

        // Cancel/abort Q{q0} -> removed from QuestList (0x80).
        c.quest_abort(q0)?;
        c.pump(Duration::from_millis(220));
        let ql_after_cancel = fetch_quest_list(&mut c, timeout)?;
        if ql_after_cancel.iter().any(|e| e.quest_id == q0) {
            return Err(format!("quest_abort({q0}) failed to remove Q{q0} from QuestList"));
        }

        // 2. 16-quest active cap: accept 16 distinct quests via real NPC dialogs.
        let mut accepted = Vec::new();
        for &(qid, npc_id, spot) in &QUEST_FIXTURES[..16] {
            let (_, html) = talk_to_npc_at(&mut c, npc_id, spot, timeout)?;
            if html.trim().is_empty() {
                return Err(format!("empty NpcHtml from NPC {npc_id} for Q{qid}"));
            }
            let seq = c.next_seq();
            c.bypass(&format!("quest {qid} start"))?;
            c.pump(Duration::from_millis(200));
            let in_list = c
                .packet_log()
                .iter()
                .rev()
                .take_while(|p| p.seq >= seq)
                .find_map(|p| {
                    (p.opcode == Some(0x80))
                        .then(|| decode_quest_list(&p.body).ok())
                        .flatten()
                })
                .is_some_and(|list| list.iter().any(|e| e.quest_id == qid));
            if !in_list {
                return Err(format!("quest Q{qid} missing from QuestList after start at NPC {npc_id}"));
            }
            accepted.push(qid);
        }

        // Negative control: 17th quest MUST be rejected when 16 are active.
        let (q17, npc17, spot17) = QUEST_FIXTURES[16];
        talk_to_npc_at(&mut c, npc17, spot17, timeout)?;
        c.bypass(&format!("quest {q17} start"))?;
        c.pump(Duration::from_millis(280));
        let ql17 = fetch_quest_list(&mut c, timeout)?;
        if ql17.len() > 16 || ql17.iter().any(|e| e.quest_id == q17) {
            return Err(format!(
                "17th quest Q{q17} was wrongly accepted (count={}, has_q17={})",
                ql17.len(),
                ql17.iter().any(|e| e.quest_id == q17)
            ));
        }

        // Slot-release positive control: abort 1st quest -> count 15 -> retry 17th quest -> accepted (count 16).
        let abort_q = accepted[0];
        c.quest_abort(abort_q)?;
        c.pump(Duration::from_millis(220));
        let ql_15 = fetch_quest_list(&mut c, timeout)?;
        if ql_15.len() != 15 {
            return Err(format!("expected 15 quests after abort Q{abort_q}, got {}", ql_15.len()));
        }
        talk_to_npc_at(&mut c, npc17, spot17, timeout)?;
        c.bypass(&format!("quest {q17} start"))?;
        c.pump(Duration::from_millis(280));
        let ql_retry = fetch_quest_list(&mut c, timeout)?;
        if ql_retry.len() != 16 || !ql_retry.iter().any(|e| e.quest_id == q17) {
            return Err(format!(
                "17th quest Q{q17} failed to accept after freeing slot (count={})",
                ql_retry.len()
            ));
        }

        Ok(format!(
            "quests(lifecycle=Q{q0},cap16_ok,q{q17}_rej_at_16,abort_q{abort_q}_freed_slot)"
        ))
    })();
    c.logout_graceful(Duration::from_secs(2));
    res
}

/// Executes the exhaustive live-TCP items & quests sweep and records its verdict on `ctx`.
pub fn run_into(config: &OracleConfig, ctx: &mut OracleCtx) {
    if !config.matches_check(CHECK_ID) {
        return;
    }
    let _slot = config.acquire_server_slot();
    let timeout = config.timeout.max(Duration::from_secs(8));
    let started = Instant::now();
    let extra_ini = "[Enchant]\nweaponChance = 100\nmageWeaponChance = 100\narmorChance = 100\n";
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
            run_equipment_consumables_sa_enchant(game_port, timeout),
        ),
        (
            "quests_lifecycle_and_16_cap",
            run_quests_lifecycle_and_16_cap(game_port, timeout),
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
