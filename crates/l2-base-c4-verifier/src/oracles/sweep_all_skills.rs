//! Clean-room live-TCP exhaustive skill sweep oracle (`exhaustive_sweeps::sweep_all_skills`).
//!
//! Boots a fresh isolated 0-bot `l2-server`, connects `C4WireClient` sessions over live TCP
//! (zero SQL seeding), and verifies representative & edge-case active, toggle, and passive
//! skills across:
//! - Combat + `mp_consume1/2` split MP deduction (mid-cast cancel negative control vs full cast)
//! - Passives (`SkillsList 0x58` `passive == 1` + cast rejection negative control)
//! - Toggles (`Vicious Stance 312` on/off in `AbnormalStatusUpdate 0x7f`)
//! - Weapon `operate_cond` (`Mortal Blow 16` unarmed rejection vs Dagger acceptance)
//! - Buffs + `AbnormalStatusUpdate 0x7f` `<= 20`-slot pool cap & oldest-slot eviction
//! - Debuffs (`1164`/`1168`/`1222`) + unlearned skill rejection + Heals (`Battle Heal 1015`)
//! - Summons (`Summon Kai the Cat 1276`) + Crystal C (`1459`) reagent enforcement
//! - Noblesse (`Blessing of Noblesse 1323`) + Spirit Ore (`3031`) reagent enforcement
//! - Fishing (`1312`/`1313`/`1314`) dry-land/idle negative controls vs water cast & cancel

use std::collections::HashSet;
use std::time::{Duration, Instant};

use crate::oracles::parity_helpers::{
    admin_change_class, admin_full_buff, admin_give_adena, admin_set_level,
    admin_teleport_and_appear, fail_ev, fail_msg, latest_actor_hp, latest_user_info_for,
    login_or_create_char, open_admin_panel, record_check, send_purchase_raw, spawn_parity_harness,
    talk_to_npc_at, ATTR_CUR_MP,
};
use crate::oracles::{OracleConfig, OracleCtx};
use crate::smokes::{select_target, wait_for_mob};
use crate::wire_client::{
    decode_abnormal_status_entries, decode_die, decode_ex_fishing_end, decode_ex_fishing_start,
    decode_items_list, decode_magic_skill_canceld, decode_magic_skill_launched,
    decode_magic_skill_use, decode_pet_info_summary, decode_purchase_list, decode_skills_list,
    decode_speak, decode_status_update, decode_user_info, C4WireClient, SkillEntry,
};

pub(crate) const CHECK_ID: &str = "exhaustive_sweeps::sweep_all_skills";
pub(crate) const GROUP: &str = "exhaustive_sweeps";

const YOUNG_KELTIR_ID: i32 = 545;
const YOUNG_KELTIR_SPOT: (i32, i32, i32) = (-87_140, 251_482, -3_608);
const GORA_WEREWOLF_ID: i32 = 12;
const GORA_WEREWOLF_SPOT: (i32, i32, i32) = (-74_814, 94_702, -3_731);
const OPEN_SPOT: (i32, i32, i32) = (10_000, 150_000, -3_500);
const FISHERMAN_KLAUS_ID: i32 = 8579;
const FISHERMAN_KLAUS_SPOT: (i32, i32, i32) = (149_278, -57_653, -2_968);
const WATER_HARBOR_SPOT: (i32, i32, i32) = (-82_000, 248_000, -3_850);

const ITEM_DAGGER_NG: i32 = 10;
const ITEM_CRYSTAL_C: i32 = 1459;
const ITEM_SPIRIT_ORE: i32 = 3031;
const ITEM_ALBATROSS_ROD: i32 = 6530;

const SKILL_MORTAL_BLOW: i32 = 16;
const SKILL_VICIOUS_STANCE: i32 = 312;
const SKILL_BATTLE_HEAL: i32 = 1015;
const SKILL_WIND_STRIKE: i32 = 1177;
const SKILL_SUMMON_KAI: i32 = 1276;
const SKILL_FISHING: i32 = 1312;
const SKILL_PUMPING: i32 = 1313;
const SKILL_REELING: i32 = 1314;
const SKILL_BLESSING_OF_NOBLESSE: i32 = 1323;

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
    client.pump(Duration::from_millis(120));
    Ok(())
}

fn admin_give_sp(
    client: &mut C4WireClient,
    target_name: &str,
    amount: i32,
    timeout: Duration,
) -> Result<(), String> {
    open_admin_panel(client, timeout)?;
    let seq = client.next_seq();
    client.bypass(&format!("admin-give-sp {target_name} {amount}"))?;
    client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x04) || p.opcode == Some(0x4a))
        .map_err(|e| format!("admin-give-sp {target_name} {amount} wait packet: {e}"))?;
    client.pump(Duration::from_millis(120));
    Ok(())
}

fn fetch_skills_list(client: &mut C4WireClient, timeout: Duration) -> Result<Vec<SkillEntry>, String> {
    let seq = client.next_seq();
    client.request_skill_list()?;
    let pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x58))
        .map_err(|e| format!("wait SkillsList (0x58): {e}"))?;
    let sl = decode_skills_list(&pkt.body).map_err(|e| format!("decode SkillsList: {e}"))?;
    Ok(sl.skills)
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

fn latest_item_obj_id(client: &C4WireClient, item_id: i32) -> Option<i32> {
    client
        .packet_log()
        .iter()
        .rev()
        .find(|p| p.opcode == Some(0x1b))
        .and_then(|p| decode_items_list(&p.body).ok())
        .and_then(|inv| {
            inv.items
                .into_iter()
                .find(|it| it.item_id == item_id && it.amount > 0)
                .map(|it| it.object_id)
        })
}

fn latest_abnormal_entries(client: &C4WireClient, since_seq: u64) -> Vec<(i32, i16, i32)> {
    client
        .packet_log()
        .iter()
        .rev()
        .take_while(|p| p.seq >= since_seq)
        .find_map(|p| {
            (p.opcode == Some(0x7f))
                .then(|| decode_abnormal_status_entries(&p.body).ok())
                .flatten()
        })
        .unwrap_or_default()
}

fn latest_actor_mp(client: &C4WireClient, actor_id: i32, since_seq: u64) -> Option<u32> {
    let mut mp = None;
    for pkt in client.packets_from(since_seq) {
        if pkt.opcode == Some(0x04)
            && let Ok(ui) = decode_user_info(&pkt.body)
            && ui.actor_id == actor_id
            && let Ok(val) = u32::try_from(ui.mp)
        {
            mp = Some(val);
        } else if pkt.opcode == Some(0x0e)
            && let Ok(su) = decode_status_update(&pkt.body)
            && su.object_id == actor_id
            && let Some(&(_, val)) = su.attrs.iter().find(|(a, _)| *a == ATTR_CUR_MP)
        {
            mp = Some(val);
        }
    }
    mp
}

fn wait_for_effect(
    client: &mut C4WireClient,
    since_seq: u64,
    skill_id: i32,
    timeout: Duration,
) -> Result<Vec<(i32, i16, i32)>, String> {
    let pkt = client
        .wait_packet(since_seq, timeout, |p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|entries| entries.iter().any(|&(sid, _, _)| sid == skill_id))
        })
        .map_err(|e| format!("wait AbnormalStatusUpdate (0x7f) for skill {skill_id}: {e}"))?;
    decode_abnormal_status_entries(&pkt.body).map_err(|e| format!("decode 0x7f: {e}"))
}

fn run_combat_mp_split(game_port: u16, timeout: Duration) -> Result<String, String> {
    let (mut c, _) = login_or_create_char(game_port, "sw_sk_mp", "SwSkMp", 10, timeout)?;
    let (mut helper, _) = login_or_create_char(game_port, "sw_sk_hlp", "SwSkHlp", 0, timeout)?;
    let res = (|| -> Result<String, String> {
        let cid = c.actor_id().ok_or("missing actor_id for mp split")?;
        admin_set_level(&mut helper, 30, timeout)?;
        admin_teleport_and_appear(&mut c, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout)?;
        let empty = HashSet::new();
        let mob = wait_for_mob(&mut c, YOUNG_KELTIR_ID, true, &empty, 2500.0, timeout)?;
        admin_teleport_and_appear(&mut c, mob.x + 200, mob.y, mob.z, timeout)?;
        admin_teleport_and_appear(&mut helper, mob.x + 25, mob.y, mob.z, timeout)?;
        select_target(&mut c, mob.object_id, mob.x, mob.y, mob.z, timeout)?;
        select_target(&mut helper, mob.object_id, mob.x, mob.y, mob.z, timeout)?;

        // Negative control: helper kills the target mid-cast -> server emits MagicSkillCanceled (0x49),
        // zero MagicSkillLaunched (0x76), mp_consume1 (2) deducted, mp_consume2 (7) NOT deducted.
        let mp_before = latest_actor_mp(&c, cid, 0).ok_or("missing MP before cancel")?;
        let seq_c = c.next_seq();
        c.skill_use(SKILL_WIND_STRIKE, false, false)?;
        c.wait_packet(seq_c, timeout, |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body)
                    .is_ok_and(|m| m.actor_id == cid && m.skill_id == SKILL_WIND_STRIKE)
        })
        .map_err(|e| format!("cancel Wind Strike 0x48 missing: {e}"))?;
        c.pump(Duration::from_millis(250));
        let mp_mid = latest_actor_mp(&c, cid, seq_c).ok_or("missing MP after cast start")?;
        helper.attack(mob.object_id, mob.x, mob.y, mob.z, false)?;
        let cancel_pkt = c
            .wait_packet(seq_c, Duration::from_secs(8), |p| {
                p.opcode == Some(0x49) && decode_magic_skill_canceld(&p.body).ok() == Some(cid)
            })
            .map_err(|e| format!("mid-cast target kill did not emit MagicSkillCanceled (0x49): {e}"))?;
        let saw_die = c
            .packets_from(seq_c)
            .any(|p| p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == mob.object_id))
            || c.wait_packet(seq_c, Duration::from_secs(2), |p| {
                p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == mob.object_id)
            })
            .is_ok();
        if !saw_die {
            return Err(format!("mid-cast target kill missing Die (0x06) for mob {}", mob.object_id));
        }
        c.pump(Duration::from_millis(350));
        let saw_launched = c.packets_from(seq_c).any(|p| {
            p.opcode == Some(0x76)
                && decode_magic_skill_launched(&p.body)
                    .is_ok_and(|l| l.actor_id == cid && l.skill_id == SKILL_WIND_STRIKE)
        });
        if saw_launched {
            return Err("canceled Wind Strike (1177) wrongly emitted MagicSkillLaunched (0x76)".to_string());
        }
        let mp_after_cancel = latest_actor_mp(&c, cid, cancel_pkt.seq)
            .or_else(|| latest_actor_mp(&c, cid, seq_c))
            .unwrap_or(mp_mid);
        let start_spent = i64::from(mp_before) - i64::from(mp_mid);
        let cancel_total = i64::from(mp_before) - i64::from(mp_after_cancel);
        if !(1..=3).contains(&start_spent) {
            return Err(format!(
                "mp_consume1 mismatch on cast start: before={mp_before}, mid={mp_mid}, spent={start_spent}"
            ));
        }
        if cancel_total >= 9 {
            return Err(format!(
                "cancel wrongly deducted mp_consume2: before={mp_before}, after={mp_after_cancel}, total={cancel_total}"
            ));
        }

        // Positive control: full cast on Gora Werewolf -> mp_consume1 on 0x48 + mp_consume2 on 0x76.
        std::thread::sleep(Duration::from_millis(6200));
        admin_teleport_and_appear(&mut c, GORA_WEREWOLF_SPOT.0, GORA_WEREWOLF_SPOT.1, GORA_WEREWOLF_SPOT.2, timeout)?;
        let mob2 = wait_for_mob(&mut c, GORA_WEREWOLF_ID, true, &empty, 2500.0, timeout)?;
        admin_teleport_and_appear(&mut c, mob2.x + 450, mob2.y, mob2.z, timeout)?;
        select_target(&mut c, mob2.object_id, mob2.x, mob2.y, mob2.z, timeout)?;
        c.pump(Duration::from_millis(150));
        let mp_b2 = latest_actor_mp(&c, cid, 0).ok_or("missing MP before full cast")?;
        let seq_f = c.next_seq();
        c.skill_use(SKILL_WIND_STRIKE, false, false)?;
        c.wait_packet(seq_f, Duration::from_secs(8), |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == SKILL_WIND_STRIKE)
        })
        .map_err(|e| format!("full Wind Strike 0x48 missing: {e}"))?;
        c.pump(Duration::from_millis(300));
        let mp_m2 = latest_actor_mp(&c, cid, seq_f).ok_or("missing mid-cast MP")?;
        c.wait_packet(seq_f, Duration::from_secs(8), |p| p.opcode == Some(0x76))
            .map_err(|e| format!("full Wind Strike 0x76 missing: {e}"))?;
        c.pump(Duration::from_millis(450));
        let mp_end = latest_actor_mp(&c, cid, seq_f).ok_or("missing post-cast MP")?;
        let s1 = i64::from(mp_b2) - i64::from(mp_m2);
        let s2 = i64::from(mp_m2) - i64::from(mp_end);
        if !(1..=3).contains(&s1) || !(4..=8).contains(&s2) {
            return Err(format!(
                "full cast mp split mismatch: before={mp_b2}, mid={mp_m2}, end={mp_end}, s1={s1}, s2={s2}"
            ));
        }
        Ok(format!("mp_split(cancel_0x49={start_spent}/{cancel_total},full={s1}+{s2})"))
    })();
    c.logout_graceful(Duration::from_secs(2));
    helper.logout_graceful(Duration::from_secs(2));
    res
}

fn run_passive_toggle_weapon_cond(game_port: u16, timeout: Duration) -> Result<String, String> {
    let (mut c, _) = login_or_create_char(game_port, "sw_sk_rog", "SwSkRog", 0, timeout)?;
    let (mut tgt, _) = login_or_create_char(game_port, "sw_sk_tgt", "SwSkTgt", 0, timeout)?;
    let res = (|| -> Result<String, String> {
        let tgt_id = tgt.actor_id().ok_or("missing target actor_id")?;
        admin_set_level(&mut c, 20, timeout)?;
        admin_change_class(&mut c, 7, timeout)?; // Rogue
        admin_set_level(&mut c, 40, timeout)?;
        admin_change_class(&mut c, 8, timeout)?; // Treasure Hunter

        // 1. Passive skills check + negative control (server ignores passive RequestMagicSkillUse:
        // zero 0x48/0x76 cast packets and zero MP spent).
        let cid = c.actor_id().ok_or("missing rogue actor_id")?;
        let skills = fetch_skills_list(&mut c, timeout)?;
        let passive_skill = skills
            .iter()
            .find(|s| s.passive != 0)
            .ok_or("Treasure Hunter missing passive skills in SkillsList (0x58)")?;
        let passive_id = passive_skill.id;
        let mp_pre_passive = latest_actor_mp(&c, cid, 0);
        let seq_p = c.next_seq();
        c.skill_use(passive_id, false, false)?;
        c.pump(Duration::from_millis(350));
        let saw_passive_cast = c.packets_from(seq_p).any(|p| {
            matches!(p.opcode, Some(0x48 | 0x76))
        });
        if saw_passive_cast {
            return Err(format!("passive skill {passive_id} wrongly emitted MagicSkillUse/Launched"));
        }
        if let (Some(mp0), Some(mp1)) = (mp_pre_passive, latest_actor_mp(&c, cid, seq_p))
            && mp1 < mp0
        {
            return Err(format!("passive skill {passive_id} wrongly deducted MP ({mp0} -> {mp1})"));
        }

        // 2. Toggle skill (Vicious Stance 312) ON -> in 0x7f, OFF -> removed from 0x7f.
        if !skills.iter().any(|s| s.id == SKILL_VICIOUS_STANCE) {
            return Err("Treasure Hunter missing Vicious Stance (312)".to_string());
        }
        let seq_on = c.next_seq();
        c.skill_use(SKILL_VICIOUS_STANCE, false, false)?;
        let icons_on = wait_for_effect(&mut c, seq_on, SKILL_VICIOUS_STANCE, timeout)?;
        if !icons_on.iter().any(|&(sid, _, _)| sid == SKILL_VICIOUS_STANCE) {
            return Err("Vicious Stance (312) missing after toggle ON".to_string());
        }
        let seq_off = c.next_seq();
        c.skill_use(SKILL_VICIOUS_STANCE, false, false)?;
        c.wait_packet(seq_off, timeout, |p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|es| !es.iter().any(|&(sid, _, _)| sid == SKILL_VICIOUS_STANCE))
        })
        .map_err(|e| format!("Vicious Stance (312) did not clear on toggle OFF: {e}"))?;

        // 3. Weapon operate_cond (Mortal Blow 16 requires dagger): unarmed rejected, dagger accepted.
        admin_teleport_and_appear(&mut c, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut tgt, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        c.pump(Duration::from_millis(200));
        select_target(&mut c, tgt_id, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;

        // Ensure unarmed (unequip starter sword if any).
        let seq_inv = c.next_seq();
        c.send_raw(&[0x0f])?;
        if let Ok(inv_pkt) = c.wait_packet(seq_inv, Duration::from_secs(2), |p| p.opcode == Some(0x1b))
            && let Ok(inv) = decode_items_list(&inv_pkt.body)
        {
            for it in inv.items.iter().filter(|i| i.equipped) {
                let _ = c.use_item(it.object_id);
                c.pump(Duration::from_millis(120));
            }
        }
        let seq_neg = c.next_seq();
        c.skill_use(SKILL_MORTAL_BLOW, true, false)?;
        c.wait_packet(seq_neg, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("unarmed Mortal Blow (16) did not emit ActionFailed 0x25: {e}"))?;
        let saw_unarmed_48 = c.packets_from(seq_neg).any(|p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == SKILL_MORTAL_BLOW)
        });
        if saw_unarmed_48 {
            return Err("unarmed Mortal Blow (16) wrongly emitted MagicSkillUse 0x48".to_string());
        }

        // Positive control: grant & equip Dagger (10) -> Mortal Blow (16) emits 0x48.
        admin_give_item(&mut c, "SwSkRog", ITEM_DAGGER_NG, 1, timeout)?;
        let dag_obj = latest_item_obj_id(&c, ITEM_DAGGER_NG).ok_or("Dagger (10) missing from ItemsList")?;
        let seq_eq = c.next_seq();
        c.use_item(dag_obj)?;
        c.wait_packet(seq_eq, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("equip Dagger (10) wait 0x1b: {e}"))?;
        c.pump(Duration::from_millis(120));
        let seq_pos = c.next_seq();
        c.skill_use(SKILL_MORTAL_BLOW, true, false)?;
        c.wait_packet(seq_pos, timeout, |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == SKILL_MORTAL_BLOW)
        })
        .map_err(|e| format!("dagger Mortal Blow (16) missing MagicSkillUse 0x48: {e}"))?;

        Ok(format!("passive({passive_id})+toggle(312)+weapon_cond(16)"))
    })();
    c.logout_graceful(Duration::from_secs(2));
    tgt.logout_graceful(Duration::from_secs(2));
    res
}

fn run_buffs_20_cap(game_port: u16, timeout: Duration) -> Result<String, String> {
    let (mut c, _) = login_or_create_char(game_port, "sw_sk_buf", "SwSkBuf", 18, timeout)?;
    let res = (|| -> Result<String, String> {
        admin_set_level(&mut c, 20, timeout)?;
        admin_change_class(&mut c, 19, timeout)?;
        admin_set_level(&mut c, 60, timeout)?;
        admin_change_class(&mut c, 21, timeout)?; // Swordsinger
        admin_teleport_and_appear(&mut c, OPEN_SPOT.0 + 80, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;

        let seq_fb = c.next_seq();
        admin_full_buff(&mut c, timeout)?;
        c.pump(Duration::from_millis(250));
        let mut icons = latest_abnormal_entries(&c, seq_fb);
        if icons.is_empty() {
            return Err("admin-full-buff emitted 0 abnormal status icons".to_string());
        }
        if icons.len() > 20 {
            return Err(format!("admin-full-buff exceeded 20 buff slots: {}", icons.len()));
        }

        let known: HashSet<i32> = fetch_skills_list(&mut c, timeout)?
            .into_iter()
            .map(|s| s.id)
            .collect();
        let mut evicted = 0usize;
        for sid in [267, 268, 265, 266, 270] {
            if evicted >= 1 && icons.len() == 20 {
                break;
            }
            if !known.contains(&sid) || icons.iter().any(|e| e.0 == sid) {
                continue;
            }
            let prev_len = icons.len();
            let prev_first = icons.first().map(|e| e.0);
            let seq_s = c.next_seq();
            c.skill_use(sid, false, false)?;
            c.wait_packet(seq_s, Duration::from_secs(8), |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == sid)
            })
            .map_err(|e| format!("song {sid} missing MagicSkillUse 0x48: {e}"))?;
            let next_icons = wait_for_effect(&mut c, seq_s, sid, Duration::from_secs(8))?;
            if next_icons.len() > 20 {
                return Err(format!("buff pool exceeded 20 after song {sid}: len={}", next_icons.len()));
            }
            if prev_len == 20 {
                if prev_first.is_some_and(|old| next_icons.iter().any(|e| e.0 == old)) {
                    return Err(format!(
                        "20-slot pool failed to evict oldest buff {prev_first:?} on song {sid}"
                    ));
                }
                evicted += 1;
            }
            icons = next_icons;
        }
        if icons.len() != 20 || evicted == 0 {
            return Err(format!(
                "buff pool did not verify 20->21 eviction (len={}, evicted={evicted})",
                icons.len()
            ));
        }
        Ok(format!("buffs_cap(slots={},evicted={evicted})", icons.len()))
    })();
    c.logout_graceful(Duration::from_secs(2));
    res
}

fn run_debuff_and_heal(game_port: u16, timeout: Duration) -> Result<String, String> {
    let (mut necro, _) = login_or_create_char(game_port, "sw_sk_nec", "SwSkNec", 10, timeout)?;
    let (mut bish, _) = login_or_create_char(game_port, "sw_sk_bsh", "SwSkBsh", 10, timeout)?;
    let (mut tgt, _) = login_or_create_char(game_port, "sw_sk_dh", "SwSkDh", 0, timeout)?;
    let res = (|| -> Result<String, String> {
        let tgt_id = tgt.actor_id().ok_or("missing debuff/heal target actor_id")?;
        let bish_id = bish.actor_id().ok_or("missing bishop actor_id")?;
        admin_set_level(&mut necro, 20, timeout)?;
        admin_change_class(&mut necro, 11, timeout)?; // Wizard
        admin_set_level(&mut necro, 62, timeout)?;
        admin_change_class(&mut necro, 13, timeout)?; // Necromancer

        admin_set_level(&mut bish, 20, timeout)?;
        admin_change_class(&mut bish, 15, timeout)?; // Cleric
        admin_set_level(&mut bish, 52, timeout)?;
        admin_change_class(&mut bish, 16, timeout)?; // Bishop

        admin_set_level(&mut tgt, 20, timeout)?;
        admin_teleport_and_appear(&mut tgt, OPEN_SPOT.0 + 160, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut necro, OPEN_SPOT.0 + 210, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut bish, OPEN_SPOT.0 + 120, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        necro.pump(Duration::from_millis(200));
        bish.pump(Duration::from_millis(200));

        // Negative control: unknown skill ID 9999 must not cast (no 0x48/0x76).
        let seq_unk = necro.next_seq();
        necro.skill_use(9999, false, false)?;
        necro.pump(Duration::from_millis(350));
        if necro.packets_from(seq_unk).any(|p| matches!(p.opcode, Some(0x48 | 0x76))) {
            return Err("unknown skill 9999 wrongly emitted MagicSkillUse/Launched".to_string());
        }

        // Debuff: Necromancer casts debuffs (1164/1168/1222) on Lv20 target until one lands in target 0x7f.
        select_target(&mut necro, tgt_id, OPEN_SPOT.0 + 160, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let mut landed_debuff: Option<i32> = None;
        for round in 0..4 {
            for &deb_id in &[1164, 1168, 1222] {
                let seq_n = necro.next_seq();
                let seq_t = tgt.next_seq();
                necro.skill_use(deb_id, true, false)?;
                necro
                    .wait_packet(seq_n, Duration::from_secs(8), |p| {
                        p.opcode == Some(0x48)
                            && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == deb_id)
                    })
                    .map_err(|e| format!("debuff {deb_id} round {round} missing 0x48: {e}"))?;
                let _ = necro.wait_packet(seq_n, Duration::from_secs(8), |p| p.opcode == Some(0x76));
                tgt.pump(Duration::from_millis(450));
                if latest_abnormal_entries(&tgt, seq_t)
                    .iter()
                    .any(|&(sid, _, _)| sid == deb_id)
                {
                    landed_debuff = Some(deb_id);
                    break;
                }
            }
            if landed_debuff.is_some() {
                break;
            }
        }
        let deb_id = landed_debuff.ok_or("no Necromancer debuff (1164/1168/1222) landed in target 0x7f")?;

        // Heal: strip target CP and drop HP by >= 25 without killing target using Wind Strike (1177),
        // then verify Bishop Battle Heal (1015) restores >= 25 HP (or to max_hp) and deducts MP.
        let max_hp = latest_user_info_for(&tgt, tgt_id, 0)
            .and_then(|u| u32::try_from(u.max_hp).ok())
            .ok_or("missing target max_hp before heal damage")?;
        let mut hp_before = latest_actor_hp(&tgt, tgt_id, 0).unwrap_or(max_hp);
        for attempt in 0..3 {
            if hp_before > 0 && max_hp.saturating_sub(hp_before) >= 25 {
                break;
            }
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(6200));
            }
            let seq_dmg = necro.next_seq();
            necro.skill_use(SKILL_WIND_STRIKE, true, false)?;
            let _ = necro.wait_packet(seq_dmg, Duration::from_secs(8), |p| p.opcode == Some(0x76));
            tgt.pump(Duration::from_millis(450));
            if let Some(cur) = latest_actor_hp(&tgt, tgt_id, 0) {
                hp_before = cur;
            }
        }
        if hp_before == 0 || max_hp.saturating_sub(hp_before) < 25 {
            return Err(format!(
                "target damage unsuitable before heal probe (hp={hp_before}, max={max_hp}, need alive & >=25 missing HP)"
            ));
        }

        select_target(&mut bish, tgt_id, OPEN_SPOT.0 + 160, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let mp_b0 = latest_actor_mp(&bish, bish_id, 0).ok_or("missing Bishop MP before heal")?;
        let seq_h = bish.next_seq();
        let seq_th = tgt.next_seq();
        bish.skill_use(SKILL_BATTLE_HEAL, false, false)?;
        bish.wait_packet(seq_h, Duration::from_secs(8), |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == SKILL_BATTLE_HEAL)
        })
        .map_err(|e| format!("Battle Heal (1015) missing 0x48: {e}"))?;
        let _ = bish.wait_packet(seq_h, Duration::from_secs(8), |p| p.opcode == Some(0x76));
        bish.pump(Duration::from_millis(450));
        tgt.pump(Duration::from_millis(550));
        let mp_b1 = latest_actor_mp(&bish, bish_id, seq_h).unwrap_or(mp_b0);
        let hp_after = latest_actor_hp(&tgt, tgt_id, seq_th).unwrap_or(hp_before);
        if hp_after < hp_before.saturating_add(25) && hp_after < max_hp {
            return Err(format!(
                "Battle Heal (1015) heal delta below 25 HP threshold ({hp_before} -> {hp_after}, max={max_hp})"
            ));
        }
        if mp_b1 >= mp_b0 {
            return Err(format!("Battle Heal (1015) did not deduct Bishop MP ({mp_b0} -> {mp_b1})"));
        }
        Ok(format!("debuff({deb_id})+heal(1015:{hp_before}->{hp_after},mp:{mp_b0}->{mp_b1})"))
    })();
    necro.logout_graceful(Duration::from_secs(2));
    bish.logout_graceful(Duration::from_secs(2));
    tgt.logout_graceful(Duration::from_secs(2));
    res
}

fn run_summon_and_noblesse(game_port: u16, timeout: Duration) -> Result<String, String> {
    let (mut c, _) = login_or_create_char(game_port, "sw_sk_sum", "SwSkSum", 10, timeout)?;
    let res = (|| -> Result<String, String> {
        admin_set_level(&mut c, 20, timeout)?;
        admin_change_class(&mut c, 11, timeout)?; // Wizard
        admin_set_level(&mut c, 40, timeout)?;
        admin_change_class(&mut c, 14, timeout)?; // Warlock

        // 1. Summon Kai the Cat (1276) reagent enforcement (requires Crystal C 1459):
        // Negative control: 0 Crystal C (1459) -> rejected, no 0x48 and no PetInfo (0xb1).
        let seq_sneg = c.next_seq();
        c.skill_use(SKILL_SUMMON_KAI, false, false)?;
        c.pump(Duration::from_millis(500));
        if c.packets_from(seq_sneg).any(|p| matches!(p.opcode, Some(0x48 | 0xb1))) {
            return Err("Summon Kai (1276) succeeded without Crystal C (1459)".to_string());
        }
        let saw_sneg_fail = c.packets_from(seq_sneg).any(|p| p.opcode == Some(0x25));
        if !saw_sneg_fail {
            return Err("Summon Kai (1276) without Crystal C did not emit ActionFailed 0x25".to_string());
        }

        // Positive control: grant 10 Crystal C -> cast 1276 -> 0x48 + PetInfo (0xb1) + crystal consumed.
        admin_give_item(&mut c, "SwSkSum", ITEM_CRYSTAL_C, 10, timeout)?;
        let cry_before = latest_item_amount(&c, ITEM_CRYSTAL_C);
        let seq_spos = c.next_seq();
        c.skill_use(SKILL_SUMMON_KAI, false, false)?;
        c.wait_packet(seq_spos, Duration::from_secs(8), |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == SKILL_SUMMON_KAI)
        })
        .map_err(|e| format!("Summon Kai (1276) missing 0x48: {e}"))?;
        let pet_pkt = c
            .wait_packet(seq_spos, Duration::from_secs(24), |p| p.opcode == Some(0xb1))
            .map_err(|e| format!("Summon Kai (1276) missing PetInfo (0xb1): {e}"))?;
        let pet = decode_pet_info_summary(&pet_pkt.body)
            .map_err(|e| format!("decode PetInfo (0xb1): {e}"))?;
        c.pump(Duration::from_millis(350));
        let cry_after = latest_item_amount(&c, ITEM_CRYSTAL_C);
        if cry_after >= cry_before {
            return Err(format!(
                "Summon Kai (1276) did not consume Crystal C ({cry_before} -> {cry_after})"
            ));
        }

        // 2. Noblesse (Blessing of Noblesse 1323) + Spirit Ore (3031) reagent enforcement:
        admin_set_level(&mut c, 75, timeout)?;
        // Negative control 1: pre-noblesse does not know 1323 and cannot cast it (no 0x48/0x7f).
        let pre_skills = fetch_skills_list(&mut c, timeout)?;
        if pre_skills.iter().any(|s| s.id == SKILL_BLESSING_OF_NOBLESSE) {
            return Err("Blessing of Noblesse (1323) unexpectedly known before grant".to_string());
        }
        let seq_nneg1 = c.next_seq();
        c.skill_use(SKILL_BLESSING_OF_NOBLESSE, false, false)?;
        c.pump(Duration::from_millis(350));
        if c.packets_from(seq_nneg1).any(|p| matches!(p.opcode, Some(0x48 | 0x76))) {
            return Err("pre-noblesse 1323 wrongly cast before grant".to_string());
        }

        // Grant Noblesse via .admin -> 1323 appears in SkillsList (0x58).
        open_admin_panel(&mut c, timeout)?;
        let seq_gn = c.next_seq();
        c.bypass("admin-grant-noblesse SwSkSum")?;
        c.wait_packet(seq_gn, timeout, |p| p.opcode == Some(0x58))
            .map_err(|e| format!("admin-grant-noblesse missing SkillsList 0x58: {e}"))?;
        let skills = fetch_skills_list(&mut c, timeout)?;
        if !skills.iter().any(|s| s.id == SKILL_BLESSING_OF_NOBLESSE) {
            return Err("Blessing of Noblesse (1323) missing from SkillsList after grant".to_string());
        }

        // Target self before casting single-target friendly buff Blessing of Noblesse (1323).
        let cid = c.actor_id().ok_or("missing actor_id for noblesse 1323")?;
        let (cx, cy, cz) = c.actor_loc();
        let _ = select_target(&mut c, cid, cx, cy, cz, timeout);

        // Negative control 2: 0 Spirit Ore (3031) -> cast 1323 rejected.
        let seq_nneg2 = c.next_seq();
        c.skill_use(SKILL_BLESSING_OF_NOBLESSE, false, false)?;
        c.wait_packet(seq_nneg2, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("noblesse 1323 without Spirit Ore missing 0x25: {e}"))?;
        if c.packets_from(seq_nneg2).any(|p| p.opcode == Some(0x48)) {
            return Err("noblesse 1323 wrongly cast without Spirit Ore (3031)".to_string());
        }

        // Positive control: grant 10 Spirit Ore -> cast 1323 -> 0x48 + 0x7f(1323) + 5 ore consumed.
        admin_give_item(&mut c, "SwSkSum", ITEM_SPIRIT_ORE, 10, timeout)?;
        let _ = select_target(&mut c, cid, cx, cy, cz, timeout);
        let ore_before = latest_item_amount(&c, ITEM_SPIRIT_ORE);
        let seq_npos = c.next_seq();
        c.skill_use(SKILL_BLESSING_OF_NOBLESSE, false, false)?;
        c.wait_packet(seq_npos, Duration::from_secs(8), |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body)
                    .is_ok_and(|m| m.skill_id == SKILL_BLESSING_OF_NOBLESSE)
        })
        .map_err(|e| format!("noblesse 1323 missing MagicSkillUse 0x48: {e}"))?;
        let _ = wait_for_effect(&mut c, seq_npos, SKILL_BLESSING_OF_NOBLESSE, Duration::from_secs(8))?;
        c.pump(Duration::from_millis(350));
        let ore_after = latest_item_amount(&c, ITEM_SPIRIT_ORE);
        if ore_after != ore_before.saturating_sub(5) {
            return Err(format!(
                "Blessing of Noblesse (1323) expected 5 Spirit Ore consumed ({ore_before} -> {ore_after})"
            ));
        }

        Ok(format!(
            "summon(1276,pet_npc={},cry:{cry_before}->{cry_after})+noblesse(1323,ore:{ore_before}->{ore_after})",
            pet.template_id
        ))
    })();
    c.logout_graceful(Duration::from_secs(2));
    res
}

fn run_fishing_skills(game_port: u16, timeout: Duration) -> Result<String, String> {
    let (mut c, _) = login_or_create_char(game_port, "sw_sk_fsh", "SwSkFsh", 0, timeout)?;
    let res = (|| -> Result<String, String> {
        admin_set_level(&mut c, 20, timeout)?;
        admin_give_adena(&mut c, "SwSkFsh", 500_000, timeout)?;
        admin_give_sp(&mut c, "SwSkFsh", 50_000, timeout)?;

        talk_to_npc_at(&mut c, FISHERMAN_KLAUS_ID, FISHERMAN_KLAUS_SPOT, timeout)?;
        let seq_learn = c.next_seq();
        c.bypass("fisherman learn")?;
        let _ = c.wait_packet(seq_learn, timeout, |p| p.opcode == Some(0x0f));
        let skills = fetch_skills_list(&mut c, timeout)?;
        for req_id in [SKILL_FISHING, SKILL_PUMPING, SKILL_REELING] {
            if !skills.iter().any(|s| s.id == req_id) {
                return Err(format!("fishing skill {req_id} missing after fisherman learn"));
            }
        }

        // Negative controls: idle Pump (1313) & Reel (1314) outside fishing emit ActionFailed 0x25.
        for idle_sid in [SKILL_PUMPING, SKILL_REELING] {
            let seq_i = c.next_seq();
            c.skill_use(idle_sid, false, false)?;
            c.wait_packet(seq_i, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| format!("idle fishing skill {idle_sid} missing ActionFailed 0x25: {e}"))?;
        }

        // Buy & equip Albatross Rod (6530) + lure from Fisherman Klaus shop.
        let seq_buy = c.next_seq();
        c.bypass("buy-shop npc")?;
        let pl_pkt = c
            .wait_packet(seq_buy, timeout, |p| p.opcode == Some(0x11))
            .map_err(|e| format!("Klaus buy-shop missing PurchaseList 0x11: {e}"))?;
        let pl = decode_purchase_list(&pl_pkt.body).map_err(|e| format!("decode 0x11: {e}"))?;
        let rod_id = pl
            .entries
            .iter()
            .find(|(id, _)| *id == ITEM_ALBATROSS_ROD)
            .or_else(|| pl.entries.iter().find(|(id, _)| (6529..=6534).contains(id)))
            .map(|(id, _)| *id)
            .ok_or("no fishing rod in Fisherman Klaus shop")?;
        let lure_id = pl
            .entries
            .iter()
            .find(|(id, _)| (6519..=6528).contains(id) || (7807..=7809).contains(id))
            .map(|(id, _)| *id)
            .ok_or("no fishing lure in Fisherman Klaus shop")?;

        let seq_r = c.next_seq();
        send_purchase_raw(&mut c, pl.list_id, rod_id, 1)?;
        c.wait_packet(seq_r, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("buy rod {rod_id} wait 0x1b: {e}"))?;
        let rod_obj = latest_item_obj_id(&c, rod_id).ok_or("rod missing after purchase")?;
        let seq_er = c.next_seq();
        c.use_item(rod_obj)?;
        c.wait_packet(seq_er, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("equip rod {rod_id} wait 0x1b: {e}"))?;

        let seq_l = c.next_seq();
        send_purchase_raw(&mut c, pl.list_id, lure_id, 2)?;
        c.wait_packet(seq_l, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("buy lure {lure_id} wait 0x1b: {e}"))?;
        let lure_obj = latest_item_obj_id(&c, lure_id).ok_or("lure missing after purchase")?;
        let seq_el = c.next_seq();
        c.use_item(lure_obj)?;
        c.wait_packet(seq_el, timeout, |p| {
            p.opcode == Some(0x4a)
                && decode_speak(&p.body).is_ok_and(|s| s.text.contains("equipped for fishing."))
        })
        .map_err(|e| format!("equip lure {lure_id} missing confirmation speak: {e}"))?;

        // Negative control: Fishing (1312) on dry land (at Fisherman Klaus) rejected (no 0xfe:0x13).
        let seq_dry = c.next_seq();
        c.skill_use(SKILL_FISHING, false, false)?;
        c.pump(Duration::from_millis(450));
        let saw_dry_start = c
            .packets_from(seq_dry)
            .any(|p| p.opcode == Some(0xfe) && decode_ex_fishing_start(&p.body).is_ok());
        if saw_dry_start {
            return Err("Fishing (1312) wrongly started on dry land".to_string());
        }

        // Positive control: Water Harbor (15018) -> Fishing (1312) emits ExFishingStart (0xfe:0x13),
        // second 1312 cancels with ExFishingEnd (0xfe:0x14, is_win=false).
        admin_teleport_and_appear(&mut c, WATER_HARBOR_SPOT.0, WATER_HARBOR_SPOT.1, WATER_HARBOR_SPOT.2, timeout)?;
        let seq_cast = c.next_seq();
        c.skill_use(SKILL_FISHING, false, false)?;
        let start_pkt = c
            .wait_packet(seq_cast, timeout, |p| {
                p.opcode == Some(0xfe) && decode_ex_fishing_start(&p.body).is_ok()
            })
            .map_err(|e| format!("Fishing (1312) at water missing ExFishingStart: {e}"))?;
        let start_dec = decode_ex_fishing_start(&start_pkt.body)
            .map_err(|e| format!("decode ExFishingStart: {e}"))?;
        let seq_can = c.next_seq();
        c.skill_use(SKILL_FISHING, false, false)?;
        let end_pkt = c
            .wait_packet(seq_can, timeout, |p| {
                p.opcode == Some(0xfe) && decode_ex_fishing_end(&p.body).is_ok()
            })
            .map_err(|e| format!("Fishing (1312) cancel missing ExFishingEnd: {e}"))?;
        let end_dec = decode_ex_fishing_end(&end_pkt.body)
            .map_err(|e| format!("decode ExFishingEnd: {e}"))?;
        if end_dec.is_win {
            return Err("Fishing cancel ExFishingEnd unexpectedly reported is_win=true".to_string());
        }

        Ok(format!(
            "fishing(1312:start_fish_type={},cancel_win={})",
            start_dec.fish_type, end_dec.is_win
        ))
    })();
    c.logout_graceful(Duration::from_secs(2));
    res
}

/// Executes the exhaustive live-TCP skills sweep and records its verdict on `ctx`.
pub fn run_into(config: &OracleConfig, ctx: &mut OracleCtx) {
    if !config.matches_check(CHECK_ID) {
        return;
    }
    let _slot = config.acquire_server_slot();
    let timeout = config.timeout.max(Duration::from_secs(8));
    let started = Instant::now();
    let (mut harness, game_port) = match spawn_parity_harness(config, "l2-sweep-skills-", false) {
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

    let steps: [(&str, Result<String, String>); 6] = [
        ("combat_mp_split", run_combat_mp_split(game_port, timeout)),
        ("passive_toggle_weapon_cond", run_passive_toggle_weapon_cond(game_port, timeout)),
        ("buffs_20_cap", run_buffs_20_cap(game_port, timeout)),
        ("debuff_and_heal", run_debuff_and_heal(game_port, timeout)),
        ("summon_and_noblesse", run_summon_and_noblesse(game_port, timeout)),
        ("fishing_skills", run_fishing_skills(game_port, timeout)),
    ];
    for (name, outcome) in steps {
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
            "live TCP skill sweep passed ({} ms): {}",
            started.elapsed().as_millis(),
            summaries.join(", ")
        ))
    } else {
        Err(fail_ev(
            format!("live TCP skill sweep had {} failure(s)", failures.len()),
            failures.join("; "),
        ))
    };
    record_check(ctx, CHECK_ID, GROUP, verdict);
}
