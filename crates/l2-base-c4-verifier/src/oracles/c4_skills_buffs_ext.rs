//! Extended Layer 2b live TCP + read-only SQLite parity checks called from `c4_combat_skills`.
//!
//! Keeps new Layer 2b checks (`dance_song_mp_stacking`, `henna_tattoos`) and shared
//! live-cast helpers isolated in a separate file to avoid merge conflicts with
//! parallel Stream A edits in `c4_combat_skills.rs`.
//!
//! Zero SQL outcome seeding. Opens SQLite strictly read-only.

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use crate::oracles::parity_helpers::{
    admin_change_class, admin_give_adena, admin_set_level, admin_shop_buy,
    admin_teleport_and_appear, fail_ev, fail_msg, latest_user_info_for,
    login_or_create_char, record_check, talk_to_npc_at,
};
use crate::oracles::{open_db_readonly, OracleCtx};
use crate::wire_client::{
    decode_abnormal_status_entries, decode_henna_equip_list, decode_henna_info,
    decode_henna_item_info, decode_henna_item_remove_info, decode_henna_unequip_list,
    decode_items_list, decode_magic_skill_use, decode_skills_list, decode_status_update,
    decode_user_info, C4WireClient,
};

pub(crate) const GROUP: &str = "c4_combat_skills";

const OPEN_SPOT: (i32, i32, i32) = (10_000, 150_000, -3_500);
const GIRAN_SYMBOL_MAKER_ID: i32 = 8049;
const GIRAN_SYMBOL_MAKER_SPOT: (i32, i32, i32) = (83_264, 150_176, -3_512);

const ELVEN_FIGHTER_CLASS_ID: i32 = 18;
const ELVEN_KNIGHT_CLASS_ID: i32 = 19;
const SWORDSINGER_CLASS_ID: i32 = 21;
const DARK_FIGHTER_CLASS_ID: i32 = 31;
const PALUS_KNIGHT_CLASS_ID: i32 = 32;
const BLADEDANCER_CLASS_ID: i32 = 34;

const WARRIOR_CLASS_ID: i32 = 1;
const GLADIATOR_CLASS_ID: i32 = 2;

const SONG_OF_EARTH: i32 = 264;
const SONG_OF_WARDING: i32 = 267;
const SONG_OF_WIND: i32 = 268;
const SONG_OF_HUNTER: i32 = 269;
const DANCE_OF_FIRE: i32 = 274;
const DANCE_OF_WARRIOR: i32 = 271;
const DUAL_SABER_ID: i32 = 2516;

const SYMBOL_STR4_CON4: i32 = 169;
const DYE_STR4_CON4: i32 = 4613;
const PRICE_STR4_CON4: i64 = 628_000;

const SYMBOL_STR4_DEX4: i32 = 170;
const DYE_STR4_DEX4: i32 = 4614;
const PRICE_STR4_DEX4: i64 = 628_000;

const SYMBOL_INT3_WIT3: i32 = 164;
const DYE_INT3_WIT3: i32 = 4608;
const PRICE_INT3_WIT3: i64 = 387_000;

const SYMBOL_DEX3_CON3: i32 = 162;
const DYE_DEX3_CON3: i32 = 4606;

const SYMBOL_SORC_INCOMPAT: i32 = 43;
const DYE_SORC_INCOMPAT: i32 = 4487;

const ADENA_ITEM_ID: i32 = 57;

/// Reads the authoritative latest MP for `actor_id` across `UserInfo (0x04)` and
/// `StatusUpdate (0x0e)` in chronological packet order.
pub(crate) fn latest_actor_mp(client: &C4WireClient, actor_id: i32, since_seq: u64) -> Option<u32> {
    let mut mp = None;
    for pkt in client.packets_from(since_seq) {
        if pkt.opcode == Some(0x04)
            && let Ok(ui) = decode_user_info(&pkt.body)
            && ui.actor_id == actor_id
            && let Ok(v) = u32::try_from(ui.mp)
        {
            mp = Some(v);
        } else if pkt.opcode == Some(0x0e)
            && let Ok(su) = decode_status_update(&pkt.body)
            && su.object_id == actor_id
            && let Some(&(_, v)) = su.attrs.iter().find(|(a, _)| *a == 11)
        {
            mp = Some(v);
        }
    }
    mp
}

/// Returns the largest negative MP step (or total negative MP drop) for `actor_id`
/// starting from `initial_mp` across `UserInfo (0x04)` and `StatusUpdate (0x0e, attr 11)`.
/// Immune to positive natural MP regen ticks during a cast.
pub(crate) fn mp_drop_during_cast(
    client: &C4WireClient,
    actor_id: i32,
    since_seq: u64,
    initial_mp: u32,
) -> Option<i64> {
    let mut prev = i64::from(initial_mp);
    let mut max_drop: Option<i64> = None;
    for pkt in client.packets_from(since_seq) {
        let cur = if pkt.opcode == Some(0x04)
            && let Ok(ui) = decode_user_info(&pkt.body)
            && ui.actor_id == actor_id
            && let Ok(v) = u32::try_from(ui.mp)
        {
            Some(i64::from(v))
        } else if pkt.opcode == Some(0x0e)
            && let Ok(su) = decode_status_update(&pkt.body)
            && su.object_id == actor_id
            && let Some(&(_, v)) = su.attrs.iter().find(|(a, _)| *a == 11)
        {
            Some(i64::from(v))
        } else {
            None
        };
        if let Some(c) = cur {
            if c < prev {
                let d = prev - c;
                max_drop = Some(max_drop.map_or(d, |m| m.max(d)));
            }
            prev = c;
        }
    }
    max_drop
}

/// Requests `SkillsList (0x58)` via `RequestSkillList (0x3f)` and returns the skill IDs known.
pub(crate) fn fetch_known_skill_ids(
    client: &mut C4WireClient,
    timeout: Duration,
) -> Result<HashSet<i32>, String> {
    let seq = client.next_seq();
    client.send_raw(&[0x3f])?;
    let pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x58))
        .map_err(|e| format!("RequestSkillList wait 0x58: {e}"))?;
    let sl = decode_skills_list(&pkt.body).map_err(|e| format!("decode SkillsList: {e}"))?;
    Ok(sl.skills.into_iter().map(|s| s.id).collect())
}

/// Waits for `AbnormalStatusUpdate (0x7f)` containing `skill_id` and returns all entries.
pub(crate) fn wait_for_effect(
    client: &mut C4WireClient,
    since_seq: u64,
    skill_id: i32,
    timeout: Duration,
) -> Result<Vec<(i32, i16, i32)>, String> {
    let pkt = client
        .wait_packet(since_seq, timeout, |p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|entries| entries.iter().any(|(sid, _, _)| *sid == skill_id))
        })
        .map_err(|e| format!("wait for effect {skill_id} in 0x7f: {e}"))?;
    decode_abnormal_status_entries(&pkt.body)
        .map_err(|e| format!("decode AbnormalStatusUpdate: {e}"))
}

/// Equips `Sword of Miracles` (151, A-grade, mAtk=152) and buys Blessed Spiritshot: A (3951).
pub(crate) fn equip_mage_weapon_and_bssp(
    client: &mut C4WireClient,
    char_name: &str,
    bssp_qty: i32,
    timeout: Duration,
) -> Result<Option<i32>, String> {
    admin_give_adena(client, char_name, 50_000_000, timeout)?;
    let wpns = admin_shop_buy(client, "weapon-a", 151, 1, timeout)?;
    if let Some(w) = wpns.iter().find(|i| i.item_id == 151) {
        client.use_item(w.object_id)?;
        client.pump(Duration::from_millis(120));
    }
    let shots = admin_shop_buy(client, "supply-blessed-spiritshots", 3951, bssp_qty, timeout)?;
    Ok(shots.iter().find(|i| i.item_id == 3951).map(|i| i.object_id))
}

/// Returns the latest decoded `AbnormalStatusUpdate (0x7f)` entries at or after `since_seq`.
pub(crate) fn latest_abnormal_entries(
    client: &C4WireClient,
    since_seq: u64,
) -> Vec<(i32, i16, i32)> {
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

/// Read-only query of `character_hennas` symbol IDs ordered by slot.
pub(crate) fn read_char_hennas_ro(db_path: &Path, char_name: &str) -> Result<Vec<i32>, String> {
    let conn = open_db_readonly(db_path)?;
    let mut stmt = conn
        .prepare(
            "SELECT h.symbolId FROM character_hennas h \
             JOIN characters c ON c.id = h.characterId \
             WHERE c.name = ?1 ORDER BY h.slot ASC",
        )
        .map_err(|e| format!("prepare character_hennas query: {e}"))?;
    let rows = stmt
        .query_map(rusqlite::params![char_name], |r| r.get::<_, i32>(0))
        .map_err(|e| format!("query character_hennas for '{char_name}': {e}"))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| format!("row character_hennas: {e}"))?);
    }
    Ok(out)
}

/// Read-only query of total item count across stacks for `item_id`.
pub(crate) fn read_char_item_count_ro(
    db_path: &Path,
    char_name: &str,
    item_id: i32,
) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(SUM(i.amount), 0) FROM items i \
         JOIN characters c ON c.id = i.characterId \
         WHERE c.name = ?1 AND i.selfId = ?2",
        rusqlite::params![char_name, item_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("query item {item_id} count for '{char_name}': {e}"))
}

/// Read-only query of `(characters.exp, pendingRestoration, lostExp, resolutionReason)` for resurrection checks.
pub(crate) fn read_char_exp_and_pending_res_ro(
    db_path: &Path,
    char_name: &str,
) -> Result<(i64, i64, i64, String), String> {
    let conn = open_db_readonly(db_path)?;
    let (char_id, exp): (i64, i64) = conn
        .query_row(
            "SELECT id, COALESCE(exp, 0) FROM characters WHERE name = ?1",
            rusqlite::params![char_name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| format!("query char exp for '{char_name}': {e}"))?;
    let (pending, lost, reason): (i64, i64, String) = conn
        .query_row(
            "SELECT COALESCE(pendingRestoration, 0), COALESCE(expLost, 0), COALESCE(resolutionReason, '') \
             FROM character_death_experience WHERE characterId = ?1",
            rusqlite::params![char_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|e| format!("query death_experience for '{char_name}': {e}"))?;
    Ok((exp, pending, lost, reason))
}

fn check_dance_song_mp_stacking(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    let (mut sws, _) = login_or_create_char(
        game_port,
        "headless_sws",
        "HeadlessSws",
        ELVEN_FIGHTER_CLASS_ID,
        timeout,
    )
    .map_err(fail_msg)?;
    let res: Result<String, String> = (|| {
        let sws_id = sws.actor_id().ok_or("missing sws actor_id")?;
        admin_set_level(&mut sws, 20, timeout)?;
        admin_change_class(&mut sws, ELVEN_KNIGHT_CLASS_ID, timeout)?;
        admin_set_level(&mut sws, 60, timeout)?;
        admin_change_class(&mut sws, SWORDSINGER_CLASS_ID, timeout)?;
        // Level to 74 WITHOUT admin_full_buff (which pre-applies Song of Earth/Hunter and inflates MP cost).
        admin_set_level(&mut sws, 74, timeout)?;
        admin_teleport_and_appear(&mut sws, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let known = fetch_known_skill_ids(&mut sws, timeout)?;
        for (sid, name) in [
            (SONG_OF_EARTH, "Song of Earth"),
            (SONG_OF_WARDING, "Song of Warding"),
            (SONG_OF_WIND, "Song of Wind"),
            (SONG_OF_HUNTER, "Song of Hunter"),
        ] {
            if !known.contains(&sid) {
                return Err(format!("Swordsinger missing {name} ({sid})"));
            }
        }
        sws.pump(Duration::from_millis(200));
        let ui_start = latest_user_info_for(&sws, sws_id, 0).ok_or("missing initial UserInfo")?;
        let base_pdef = ui_start.p_def;
        let base_mdef = ui_start.m_def;
        let base_run = (f64::from(ui_start.run_spd) * ui_start.move_speed_mul).round() as i32;

        let expected_costs = [
            (SONG_OF_EARTH, 60i64, "1st song (base 60)"),
            (SONG_OF_WARDING, 120i64, "2nd song (+100% = 120)"),
            (SONG_OF_WIND, 180i64, "3rd song (+200% = 180)"),
            (SONG_OF_HUNTER, 240i64, "4th song (+300% = 240)"),
        ];
        // Measure Song 1 from full MP, then recast Song 1 (same skill ID -> base 60, no +100% stack)
        // to measure the exact silent regen absorbed during one song cast window.
        let mut observed_costs = Vec::new();
        let mut measured_regen = 0i64;
        for (i, (sid, exp_cost, label)) in expected_costs.into_iter().enumerate() {
            sws.pump(Duration::from_millis(200));
            let mp_before = latest_actor_mp(&sws, sws_id, 0)
                .ok_or_else(|| format!("missing MP before {label}"))?;
            let seq = sws.next_seq();
            sws.skill_use(sid, false, false)?;
            sws.wait_packet(seq, Duration::from_secs(6), |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == sid)
            })
            .map_err(|e| format!("{label} did not emit 0x48: {e}"))?;
            let _ = sws.wait_packet(seq, Duration::from_secs(8), |p| p.opcode == Some(0x76));
            let _ = wait_for_effect(&mut sws, seq, sid, Duration::from_secs(8))?;
            sws.pump(Duration::from_millis(200));
            let spent = mp_drop_during_cast(&sws, sws_id, seq, mp_before)
                .ok_or_else(|| format!("missing MP drop after {label}"))?;
            if i == 0 {
                if (spent - exp_cost).abs() > 5 {
                    gaps.push(format!(
                        "{label}: spent={spent} MP (before={mp_before}, expected={exp_cost})"
                    ));
                }
                observed_costs.push((sid, spent));
                // Baseline silent regen probe: recast Song 1 immediately (same cast cadence as Songs 2-4) while MP < maxMP.
                sws.pump(Duration::from_millis(200));
                let mp_ref_b = latest_actor_mp(&sws, sws_id, 0)
                    .ok_or("missing MP before Song 1 regen baseline recast")?;
                let seq_ref = sws.next_seq();
                sws.skill_use(SONG_OF_EARTH, false, false)?;
                sws.wait_packet(seq_ref, Duration::from_secs(6), |p| {
                    p.opcode == Some(0x48)
                        && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == SONG_OF_EARTH)
                })
                .map_err(|e| format!("Song 1 regen baseline did not emit 0x48: {e}"))?;
                let _ = sws.wait_packet(seq_ref, Duration::from_secs(8), |p| p.opcode == Some(0x76));
                let _ = wait_for_effect(&mut sws, seq_ref, SONG_OF_EARTH, Duration::from_secs(8))?;
                sws.pump(Duration::from_millis(200));
                let spent_ref = mp_drop_during_cast(&sws, sws_id, seq_ref, mp_ref_b)
                    .ok_or("missing MP drop after Song 1 regen baseline recast")?;
                measured_regen = (60 - spent_ref).clamp(0, 40);
                // Store adjusted Song 1 baseline for step 1->2 comparison.
                observed_costs[0] = (sid, spent_ref);
            } else {
                observed_costs.push((sid, spent));
                let eff_spent = spent + measured_regen;
                if (eff_spent - exp_cost).abs() > 10 {
                    gaps.push(format!(
                        "{label}: spent={spent} + regen={measured_regen} => {eff_spent} MP (expected={exp_cost}±10)"
                    ));
                }
            }
        }
        if observed_costs.len() == 4 {
            for idx in 1..4 {
                let step = observed_costs[idx].1 - observed_costs[idx - 1].1;
                if (step - 60).abs() > 10 {
                    gaps.push(format!(
                        "song_mp_stacking_step_mismatch(idx={idx}, prev={}, cur={}, step={step}, expected=+60±10)",
                        observed_costs[idx - 1].1, observed_costs[idx].1
                    ));
                }
            }
        }

        let ui_after = latest_user_info_for(&sws, sws_id, 0).ok_or("missing UserInfo after 4 songs")?;
        let eff_run_after = (f64::from(ui_after.run_spd) * ui_after.move_speed_mul).round() as i32;
        if ui_after.p_def <= base_pdef {
            gaps.push(format!("Song of Earth (264) did not increase pDef ({base_pdef}->{})", ui_after.p_def));
        }
        if ui_after.m_def <= base_mdef {
            gaps.push(format!("Song of Warding (267) did not increase mDef ({base_mdef}->{})", ui_after.m_def));
        }
        if eff_run_after <= base_run {
            gaps.push(format!(
                "Song of Wind (268) did not increase effective runSpd ({base_run}->{eff_run_after}, wire={}*{:.3})",
                ui_after.run_spd, ui_after.move_speed_mul
            ));
        }

        // Verify all 4 songs are simultaneously active in 0x7f.
        let abn = latest_abnormal_entries(&sws, 0);
        for sid in [SONG_OF_EARTH, SONG_OF_WARDING, SONG_OF_WIND, SONG_OF_HUNTER] {
            if !abn.iter().any(|(id, _, _)| *id == sid) {
                gaps.push(format!("song {sid} missing from combined 0x7f list"));
            }
        }

        // Reset songs deterministically by letting a Lv74 Sorcerer kill sws (death clears all songs),
        // then restart_point(0), restore level/MP via admin_set_level(74), and recast Song of Earth.
        let (mut killer, _) = login_or_create_char(game_port, "headless_sc", "HeadlessSorc", 10, timeout)?;
        let k_res: Result<(), String> = (|| {
            admin_set_level(&mut killer, 20, timeout)?;
            admin_change_class(&mut killer, 11, timeout)?;
            admin_set_level(&mut killer, 74, timeout)?;
            admin_change_class(&mut killer, 12, timeout)?;
            let bssp = equip_mage_weapon_and_bssp(&mut killer, "HeadlessSorc", 30, timeout)?;
            admin_teleport_and_appear(&mut killer, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            crate::smokes::select_target(&mut killer, sws_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            let k_known = fetch_known_skill_ids(&mut killer, timeout)?;
            let nukes: Vec<i32> = [1230, 1231, 1177]
                .into_iter()
                .filter(|id| k_known.contains(id))
                .collect();
            let mut died = false;
            for round in 0..20 {
                if let Some(obj) = bssp {
                    let _ = killer.use_item(obj);
                }
                let seq_d = sws.next_seq();
                if let Some(&sid) = nukes.get(round % nukes.len().max(1)) {
                    let _ = killer.skill_use(sid, true, false);
                } else {
                    let _ = killer.attack(sws_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, true);
                }
                if sws
                    .wait_packet(seq_d, Duration::from_secs(5), |p| {
                        p.opcode == Some(0x06)
                            && p.body.len() >= 5
                            && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == sws_id
                    })
                    .is_ok()
                {
                    died = true;
                    break;
                }
                killer.pump(Duration::from_millis(300));
            }
            if !died {
                return Err("sorcerer_did_not_kill_sws_to_reset_songs".to_string());
            }
            Ok(())
        })();
        killer.logout_graceful(Duration::from_secs(2));
        k_res?;

        let seq_rev = sws.next_seq();
        sws.restart_point(0)?;
        let tp_pkt = sws.wait_packet(seq_rev, timeout, |p| p.opcode == Some(0x28))?;
        let seq_app = sws.next_seq().max(tp_pkt.seq.saturating_add(1));
        sws.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30))?;
        let _ = sws.wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04))?;
        sws.pump(Duration::from_millis(300));
        admin_set_level(&mut sws, 74, timeout)?;
        admin_teleport_and_appear(&mut sws, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        sws.pump(Duration::from_millis(250));

        let remaining_songs = latest_abnormal_entries(&sws, seq_rev)
            .into_iter()
            .filter(|(id, _, _)| matches!(*id, SONG_OF_EARTH | SONG_OF_WARDING | SONG_OF_WIND | SONG_OF_HUNTER))
            .count();
        if remaining_songs == 0 {
            let mp_before_reset = latest_actor_mp(&sws, sws_id, 0)
                .ok_or("missing MP before post-clear recast")?;
            let seq_r = sws.next_seq();
            sws.skill_use(SONG_OF_EARTH, false, false)?;
            let _ = sws.wait_packet(seq_r, Duration::from_secs(8), |p| p.opcode == Some(0x76));
            let _ = wait_for_effect(&mut sws, seq_r, SONG_OF_EARTH, Duration::from_secs(8))?;
            sws.pump(Duration::from_millis(200));
            let spent_reset = mp_drop_during_cast(&sws, sws_id, seq_r, mp_before_reset)
                .ok_or("missing MP drop after post-clear recast")?;
            if (spent_reset - 60).abs() > 5 {
                gaps.push(format!(
                    "post-clear Song of Earth MP did not return to base 60 (spent={spent_reset})"
                ));
            }
        } else {
            gaps.push(format!(
                "death_reset_left_{remaining_songs}_songs_active_for_reset_check"
            ));
        }

        // Live Bladedancer (34, Lv60) Dance MP stacking check (Dance of Fire 274 -> Dance of Warrior 271).
        let (mut bd, _) = login_or_create_char(
            game_port,
            "headless_bd",
            "HeadlessBd",
            DARK_FIGHTER_CLASS_ID,
            timeout,
        )?;
        let bd_res: Result<(), String> = (|| {
            let bd_id = bd.actor_id().ok_or("missing bd actor_id")?;
            admin_set_level(&mut bd, 20, timeout)?;
            admin_change_class(&mut bd, PALUS_KNIGHT_CLASS_ID, timeout)?;
            admin_set_level(&mut bd, 60, timeout)?;
            admin_change_class(&mut bd, BLADEDANCER_CLASS_ID, timeout)?;
            admin_give_adena(&mut bd, "HeadlessBd", 5_000_000, timeout)?;
            let dual = admin_shop_buy(&mut bd, "weapon-d", DUAL_SABER_ID, 1, timeout)?
                .into_iter()
                .find(|i| i.item_id == DUAL_SABER_ID)
                .ok_or("Saber*Saber (2516) missing from weapon-d shop")?;
            bd.use_item(dual.object_id)?;
            admin_teleport_and_appear(&mut bd, OPEN_SPOT.0 + 80, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            bd.pump(Duration::from_millis(200));
            let bd_mp0 = latest_actor_mp(&bd, bd_id, 0).ok_or("missing BD MP before Dance 1")?;
            let seq_d1 = bd.next_seq();
            bd.skill_use(DANCE_OF_FIRE, false, false)?;
            bd.wait_packet(seq_d1, Duration::from_secs(6), |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == DANCE_OF_FIRE)
            })
            .map_err(|e| format!("Dance of Fire (274) did not emit 0x48: {e}"))?;
            let _ = bd.wait_packet(seq_d1, Duration::from_secs(8), |p| p.opcode == Some(0x76));
            let _ = wait_for_effect(&mut bd, seq_d1, DANCE_OF_FIRE, Duration::from_secs(8))?;
            bd.pump(Duration::from_millis(200));
            let d1_spent = mp_drop_during_cast(&bd, bd_id, seq_d1, bd_mp0)
                .ok_or("missing MP drop after Dance 1")?;
            // Immediately cast Dance 2 (271, different skill ID -> no reuse wait) and assert +100% stacking.
            bd.pump(Duration::from_millis(200));
            let bd_mp2 = latest_actor_mp(&bd, bd_id, 0).ok_or("missing BD MP before Dance 2")?;
            let seq_d2 = bd.next_seq();
            bd.skill_use(DANCE_OF_WARRIOR, false, false)?;
            bd.wait_packet(seq_d2, Duration::from_secs(6), |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == DANCE_OF_WARRIOR)
            })
            .map_err(|e| format!("Dance of Warrior (271) did not emit 0x48: {e}"))?;
            let _ = bd.wait_packet(seq_d2, Duration::from_secs(8), |p| p.opcode == Some(0x76));
            let _ = wait_for_effect(&mut bd, seq_d2, DANCE_OF_WARRIOR, Duration::from_secs(8))?;
            bd.pump(Duration::from_millis(200));
            let d2_spent = mp_drop_during_cast(&bd, bd_id, seq_d2, bd_mp2)
                .ok_or("missing MP drop after Dance 2")?;
            if (d1_spent - 60).abs() > 5 {
                gaps.push(format!("BD Dance 1 MP mismatch: spent={d1_spent} (want 60±5)"));
            }
            if !(80..=125).contains(&d2_spent) || d2_spent <= d1_spent + 20 {
                gaps.push(format!(
                    "BD Dance 2 MP stacking mismatch: d1={d1_spent}, d2={d2_spent} (expected ~120 - regen, > d1+20)"
                ));
            }
            Ok(())
        })();
        bd.logout_graceful(Duration::from_secs(2));
        if let Err(e) = bd_res {
            gaps.push(format!("live_bladedancer_dance_err: {e}"));
        }

        if !gaps.is_empty() {
            return Err(gaps.join("; "));
        }
        Ok(format!(
            "Swordsinger 4-song & Bladedancer dance MP stacking verified: {observed_costs:?} (regen={measured_regen}), pDef {base_pdef}->{}, mDef {base_mdef}->{}, effRunSpd {base_run}->{eff_run_after}",
            ui_after.p_def, ui_after.m_def
        ))
    })();
    sws.logout_graceful(Duration::from_secs(2));
    res.map_err(|e| fail_ev("Dance/Song cumulative +100% MP stacking gap", e))
}

fn check_henna_tattoos(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    // Pure-core double-lock: +5 positive cap, 3 slots, price/5 fee, 5 dye refund.
    {
        use l2_c4_rules_core::henna::{
            compute_henna_remove, compute_henna_stat_bonuses, henna_max_slots_for_class_tier,
            HennaSymbol,
        };
        let s1 = HennaSymbol {
            symbol_id: SYMBOL_STR4_CON4,
            dye_item_id: DYE_STR4_CON4,
            price: PRICE_STR4_CON4,
            stat_int: 0,
            stat_str: 4,
            stat_con: -4,
            stat_men: 0,
            stat_dex: 0,
            stat_wit: 0,
        };
        let s2 = HennaSymbol {
            symbol_id: SYMBOL_STR4_DEX4,
            dye_item_id: DYE_STR4_DEX4,
            price: PRICE_STR4_DEX4,
            stat_int: 0,
            stat_str: 4,
            stat_con: 0,
            stat_men: 0,
            stat_dex: -4,
            stat_wit: 0,
        };
        let totals = compute_henna_stat_bonuses(&[&s1, &s2]);
        let rem = compute_henna_remove(&s1, PRICE_STR4_CON4);
        if totals.str_ != 5
            || totals.con != -4
            || henna_max_slots_for_class_tier(2) != 3
            || !rem.is_ok_and(|r| r.cancel_fee == PRICE_STR4_CON4 / 5 && r.refund_count == 5)
        {
            gaps.push(format!("henna_core_lock_invalid: totals={totals:?}"));
        }
    }
    let (mut c, _) = login_or_create_char(game_port, "headless_hen", "HeadlessHenna", 0, timeout)
        .map_err(fail_msg)?;
    let res: Result<String, String> = (|| {
        let cid = c.actor_id().ok_or("missing actor_id for HeadlessHenna")?;
        admin_set_level(&mut c, 20, timeout)?;
        admin_change_class(&mut c, WARRIOR_CLASS_ID, timeout)?;
        admin_set_level(&mut c, 40, timeout)?;
        admin_change_class(&mut c, GLADIATOR_CLASS_ID, timeout)?;
        admin_give_adena(&mut c, "HeadlessHenna", 10_000_000, timeout)?;

        // Buy 10 of each test dye (4613, 4614, 4608, 4606, 4487) via admin-shop tattoo-dyes.
        for (dye_id, qty) in [
            (DYE_STR4_CON4, 10),
            (DYE_STR4_DEX4, 10),
            (DYE_INT3_WIT3, 10),
            (DYE_DEX3_CON3, 10),
            (DYE_SORC_INCOMPAT, 10),
        ] {
            let items = admin_shop_buy(&mut c, "tattoo-dyes", dye_id, qty, timeout)
                .map_err(|e| format!("buy dye {dye_id} x{qty}: {e}"))?;
            let owned = items
                .iter()
                .filter(|i| i.item_id == dye_id)
                .map(|i| i64::from(i.amount))
                .sum::<i64>();
            if owned < i64::from(qty) {
                return Err(format!("expected >= {qty} of dye {dye_id}, got {owned}"));
            }
        }

        let seq_base = admin_teleport_and_appear(
            &mut c,
            GIRAN_SYMBOL_MAKER_SPOT.0,
            GIRAN_SYMBOL_MAKER_SPOT.1,
            GIRAN_SYMBOL_MAKER_SPOT.2,
            timeout,
        )?;
        let ui_base = latest_user_info_for(&c, cid, seq_base)
            .or_else(|| latest_user_info_for(&c, cid, 0))
            .ok_or("missing base UserInfo before henna")?;
        let base_str = ui_base.str_stat;
        let base_con = ui_base.con;
        let base_dex = ui_base.dex;
        let base_int = ui_base.int_stat;
        let base_wit = ui_base.wit;
        let base_patk = ui_base.p_atk;
        let base_max_hp = ui_base.max_hp;

        // Talk to Giran Symbol Maker Pepper (8049) and click bypass -h henna.
        let (_npc_id, _html) =
            talk_to_npc_at(&mut c, GIRAN_SYMBOL_MAKER_ID, GIRAN_SYMBOL_MAKER_SPOT, timeout)?;
        let seq_draw = c.next_seq();
        c.bypass("henna")?;
        let list_pkt = c
            .wait_packet(seq_draw, timeout, |p| p.opcode == Some(0xe2))
            .map_err(|e| format!("bypass henna did not emit HennaEquipList (0xe2): {e}"))?;
        let equip_list =
            decode_henna_equip_list(&list_pkt.body).map_err(|e| format!("decode 0xe2: {e}"))?;
        if equip_list.slots != 3 {
            gaps.push(format!("0xe2 slots={} != 3", equip_list.slots));
        }

        // Send HennaList (0xba) -> 0xe2.
        let seq_ba = c.next_seq();
        c.henna_list()?;
        let _ba_pkt = c
            .wait_packet(seq_ba, timeout, |p| p.opcode == Some(0xe2))
            .map_err(|e| format!("HennaList (0xba) did not emit 0xe2: {e}"))?;

        // Send HennaItemInfo (0xbb) for symbol 169 (+4 STR / -4 CON) -> 0xe3.
        let seq_bb = c.next_seq();
        c.henna_item_info(SYMBOL_STR4_CON4)?;
        let info_pkt = c
            .wait_packet(seq_bb, timeout, |p| p.opcode == Some(0xe3))
            .map_err(|e| format!("HennaItemInfo (0xbb) did not emit 0xe3: {e}"))?;
        let hi = decode_henna_item_info(&info_pkt.body).map_err(|e| format!("decode 0xe3: {e}"))?;
        if hi.symbol_id != SYMBOL_STR4_CON4 || hi.dye_id != DYE_STR4_CON4 || hi.amount != 10 {
            gaps.push(format!("0xe3 mismatch: {hi:?}"));
        }

        // Negative control 1: incompatible class symbol (43) must be rejected without consuming dyes/adena.
        let adena_before_bad = read_char_item_count_ro(db_path, "HeadlessHenna", ADENA_ITEM_ID)?;
        let seq_bad_cls = c.next_seq();
        c.henna_equip(SYMBOL_SORC_INCOMPAT)?;
        c.wait_packet(seq_bad_cls, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("incompatible henna 43 was not rejected with 0x25: {e}"))?;
        let bad_dye_left = read_char_item_count_ro(db_path, "HeadlessHenna", DYE_SORC_INCOMPAT)?;
        let adena_after_bad = read_char_item_count_ro(db_path, "HeadlessHenna", ADENA_ITEM_ID)?;
        if bad_dye_left != 10 || adena_after_bad != adena_before_bad {
            gaps.push(format!(
                "incompatible henna consumed resources: dye={bad_dye_left}/10 adena={adena_before_bad}->{adena_after_bad}"
            ));
        }

        // Equip Slot 1: symbol 169 (+4 STR / -4 CON, 10 dyes, 628,000 Adena).
        let adena_0 = read_char_item_count_ro(db_path, "HeadlessHenna", ADENA_ITEM_ID)?;
        let seq_eq1 = c.next_seq();
        c.henna_equip(SYMBOL_STR4_CON4)?;
        let h1_pkt = c
            .wait_packet(seq_eq1, timeout, |p| p.opcode == Some(0xe4))
            .map_err(|e| format!("HennaEquip 169 did not emit 0xe4: {e}"))?;
        let h1 = decode_henna_info(&h1_pkt.body).map_err(|e| format!("decode 0xe4 #1: {e}"))?;
        c.pump(Duration::from_millis(150));
        let ui1 = latest_user_info_for(&c, cid, seq_eq1).ok_or("missing UserInfo after equip 169")?;
        if h1.drawn_symbol_ids != vec![SYMBOL_STR4_CON4] {
            gaps.push(format!("slot1 drawn mismatch: {:?}", h1.drawn_symbol_ids));
        }
        if h1.stat_deltas != [0, 4, -4, 0, 0, 0] {
            gaps.push(format!("slot1 stat_deltas={:?} != [0,4,-4,0,0,0]", h1.stat_deltas));
        }
        if ui1.str_stat != base_str + 4 || ui1.con != base_con - 4 {
            gaps.push(format!(
                "slot1 UserInfo stats mismatch: STR {}->{} CON {}->{}",
                base_str, ui1.str_stat, base_con, ui1.con
            ));
        }
        if ui1.p_atk <= base_patk || ui1.max_hp >= base_max_hp {
            gaps.push(format!(
                "slot1 derived stats did not respond: pAtk {base_patk}->{} maxHp {base_max_hp}->{}",
                ui1.p_atk, ui1.max_hp
            ));
        }
        let dye1_left = read_char_item_count_ro(db_path, "HeadlessHenna", DYE_STR4_CON4)?;
        let adena_1 = read_char_item_count_ro(db_path, "HeadlessHenna", ADENA_ITEM_ID)?;
        if dye1_left != 0 || adena_0 - adena_1 != PRICE_STR4_CON4 {
            gaps.push(format!(
                "slot1 cost mismatch: dye1_left={dye1_left} adena_spent={}",
                adena_0 - adena_1
            ));
        }

        // Equip Slot 2: symbol 170 (+4 STR / -4 DEX) -> STR capped at +5 (NOT +8!).
        let seq_eq2 = c.next_seq();
        c.henna_equip(SYMBOL_STR4_DEX4)?;
        let h2_pkt = c
            .wait_packet(seq_eq2, timeout, |p| p.opcode == Some(0xe4))
            .map_err(|e| format!("HennaEquip 170 did not emit 0xe4: {e}"))?;
        let h2 = decode_henna_info(&h2_pkt.body).map_err(|e| format!("decode 0xe4 #2: {e}"))?;
        c.pump(Duration::from_millis(150));
        let ui2 = latest_user_info_for(&c, cid, seq_eq2).ok_or("missing UserInfo after equip 170")?;
        if h2.stat_deltas != [0, 5, -4, 0, -4, 0] {
            gaps.push(format!("slot2 +5 cap failed: stat_deltas={:?} != [0,5,-4,0,-4,0]", h2.stat_deltas));
        }
        if ui2.str_stat != base_str + 5 || ui2.con != base_con - 4 || ui2.dex != base_dex - 4 {
            gaps.push(format!(
                "slot2 UserInfo +5 cap mismatch: STR={} (want {}) CON={} (want {}) DEX={} (want {})",
                ui2.str_stat,
                base_str + 5,
                ui2.con,
                base_con - 4,
                ui2.dex,
                base_dex - 4
            ));
        }

        // Equip Slot 3: symbol 164 (+3 INT / -3 WIT).
        let seq_eq3 = c.next_seq();
        c.henna_equip(SYMBOL_INT3_WIT3)?;
        let h3_pkt = c
            .wait_packet(seq_eq3, timeout, |p| p.opcode == Some(0xe4))
            .map_err(|e| format!("HennaEquip 164 did not emit 0xe4: {e}"))?;
        let h3 = decode_henna_info(&h3_pkt.body).map_err(|e| format!("decode 0xe4 #3: {e}"))?;
        if h3.drawn_symbol_ids.len() != 3 || h3.stat_deltas != [3, 5, -4, 0, -4, -3] {
            gaps.push(format!("slot3 mismatch: {h3:?}"));
        }

        // Negative control 2: 4th symbol must be rejected (3-slot cap).
        let adena_before_4th = read_char_item_count_ro(db_path, "HeadlessHenna", ADENA_ITEM_ID)?;
        let seq_eq4 = c.next_seq();
        c.henna_equip(SYMBOL_DEX3_CON3)?;
        c.wait_packet(seq_eq4, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("4th henna was not rejected with 0x25: {e}"))?;
        let dye4_left = read_char_item_count_ro(db_path, "HeadlessHenna", DYE_DEX3_CON3)?;
        let adena_after_4th = read_char_item_count_ro(db_path, "HeadlessHenna", ADENA_ITEM_ID)?;
        if dye4_left != 10 || adena_after_4th != adena_before_4th {
            gaps.push(format!(
                "4th henna consumed resources: dye4={dye4_left}/10 adena={adena_before_4th}->{adena_after_4th}"
            ));
        }

        // Persistence across logout / relogin.
        if let Err(e) = c.logout_and_close_ack(timeout) {
            return Err(format!("henna logout before relog failed: {e}"));
        }
        let db_hennas = read_char_hennas_ro(db_path, "HeadlessHenna")?;
        if db_hennas != vec![SYMBOL_STR4_CON4, SYMBOL_STR4_DEX4, SYMBOL_INT3_WIT3] {
            gaps.push(format!("DB character_hennas mismatch: {db_hennas:?}"));
        }

        let (mut c2, _ui_relog_pre) =
            login_or_create_char(game_port, "headless_hen", "HeadlessHenna", 0, timeout)?;
        let relog_res: Result<(), String> = (|| {
            let cid2 = c2.actor_id().ok_or("missing actor_id after henna relog")?;
            c2.pump(Duration::from_millis(250));
            // EnterWorld emits pre-effect UserInfo first, then computed post-effect UserInfo after HennaInfo.
            let ui_relog = latest_user_info_for(&c2, cid2, 0)
                .ok_or("missing computed UserInfo (0x04) after henna relog")?;
            let hi_relog = c2
                .packet_log()
                .iter()
                .rev()
                .find_map(|p| (p.opcode == Some(0xe4)).then(|| decode_henna_info(&p.body).ok()).flatten())
                .ok_or("missing HennaInfo (0xe4) on relog")?;
            if hi_relog.drawn_symbol_ids != vec![SYMBOL_STR4_CON4, SYMBOL_STR4_DEX4, SYMBOL_INT3_WIT3]
                || hi_relog.stat_deltas != [3, 5, -4, 0, -4, -3]
            {
                gaps.push(format!("relog HennaInfo mismatch: {hi_relog:?}"));
            }
            if ui_relog.str_stat != base_str + 5
                || ui_relog.con != base_con - 4
                || ui_relog.dex != base_dex - 4
                || ui_relog.int_stat != base_int + 3
                || ui_relog.wit != base_wit - 3
            {
                gaps.push(format!(
                    "relog UserInfo stats mismatch: STR={} CON={} DEX={} INT={} WIT={}",
                    ui_relog.str_stat, ui_relog.con, ui_relog.dex, ui_relog.int_stat, ui_relog.wit
                ));
            }

            // Remove symbol 170 (+4 STR/-4 DEX) -> STR must drop from +5 to +4 (NOT +1!),
            // 5 dyes refunded, cancel fee price/5 charged.
            let _ = talk_to_npc_at(&mut c2, GIRAN_SYMBOL_MAKER_ID, GIRAN_SYMBOL_MAKER_SPOT, timeout)?;
            let seq_rm_open = c2.next_seq();
            c2.bypass("henna-remove")?;
            let ulist_pkt = c2
                .wait_packet(seq_rm_open, timeout, |p| p.opcode == Some(0xe5))
                .map_err(|e| format!("bypass henna-remove did not emit 0xe5: {e}"))?;
            let ulist =
                decode_henna_unequip_list(&ulist_pkt.body).map_err(|e| format!("decode 0xe5: {e}"))?;
            if ulist.rows.len() != 3 {
                gaps.push(format!("0xe5 expected 3 rows, got {}", ulist.rows.len()));
            }
            let seq_be = c2.next_seq();
            c2.henna_item_remove_info(SYMBOL_STR4_DEX4)?;
            let rinfo_pkt = c2
                .wait_packet(seq_be, timeout, |p| p.opcode == Some(0xe6))
                .map_err(|e| format!("HennaItemRemoveInfo (0xbe) did not emit 0xe6: {e}"))?;
            let rinfo = decode_henna_item_remove_info(&rinfo_pkt.body)
                .map_err(|e| format!("decode 0xe6: {e}"))?;
            if rinfo.symbol_id != SYMBOL_STR4_DEX4 || rinfo.amount != 5 {
                gaps.push(format!("0xe6 mismatch: {rinfo:?}"));
            }

            let adena_before_rm = read_char_item_count_ro(db_path, "HeadlessHenna", ADENA_ITEM_ID)?;
            let seq_rm = c2.next_seq();
            c2.henna_remove(SYMBOL_STR4_DEX4)?;
            let hr_pkt = c2
                .wait_packet(seq_rm, timeout, |p| p.opcode == Some(0xe4))
                .map_err(|e| format!("HennaRemove (0xbf) did not emit 0xe4: {e}"))?;
            let hr = decode_henna_info(&hr_pkt.body).map_err(|e| format!("decode 0xe4 after rm: {e}"))?;
            c2.pump(Duration::from_millis(150));
            let ui_rm = latest_user_info_for(&c2, cid2, seq_rm).ok_or("missing UserInfo after remove")?;
            let dye_refund = read_char_item_count_ro(db_path, "HeadlessHenna", DYE_STR4_DEX4)?;
            let adena_after_rm = read_char_item_count_ro(db_path, "HeadlessHenna", ADENA_ITEM_ID)?;
            let fee_expected = PRICE_STR4_DEX4 / 5;
            if dye_refund != 5 {
                gaps.push(format!("expected 5 refunded dyes 4614, got {dye_refund}"));
            }
            if adena_before_rm - adena_after_rm != fee_expected {
                gaps.push(format!(
                    "remove fee mismatch: spent={} expected={fee_expected}",
                    adena_before_rm - adena_after_rm
                ));
            }
            if hr.stat_deltas != [3, 4, -4, 0, 0, -3] || ui_rm.str_stat != base_str + 4 || ui_rm.dex != base_dex {
                gaps.push(format!(
                    "after removing 170 expected STR+4/CON-4/DEX+0/INT+3/WIT-3, got deltas={:?} STR={} DEX={}",
                    hr.stat_deltas, ui_rm.str_stat, ui_rm.dex
                ));
            }
            // Remove remaining 2 symbols and verify fees + full stat restoration.
            for (sym, fee) in [
                (SYMBOL_STR4_CON4, PRICE_STR4_CON4 / 5),
                (SYMBOL_INT3_WIT3, PRICE_INT3_WIT3 / 5),
            ] {
                let adena_before = read_char_item_count_ro(db_path, "HeadlessHenna", ADENA_ITEM_ID)?;
                let seq_x = c2.next_seq();
                c2.henna_remove(sym)?;
                let _ = c2.wait_packet(seq_x, timeout, |p| p.opcode == Some(0xe4))?;
                let adena_after = read_char_item_count_ro(db_path, "HeadlessHenna", ADENA_ITEM_ID)?;
                if adena_before - adena_after != fee {
                    gaps.push(format!(
                        "remove fee mismatch for symbol {sym}: spent={} expected={fee}",
                        adena_before - adena_after
                    ));
                }
            }
            c2.pump(Duration::from_millis(150));
            let ui_final = latest_user_info_for(&c2, cid2, 0).ok_or("missing final UserInfo")?;
            if ui_final.str_stat != base_str
                || ui_final.con != base_con
                || ui_final.dex != base_dex
                || ui_final.int_stat != base_int
                || ui_final.wit != base_wit
            {
                gaps.push(format!(
                    "stats did not restore to base after removing all hennas: got ({},{},{},{},{}) want ({base_str},{base_con},{base_dex},{base_int},{base_wit})",
                    ui_final.str_stat, ui_final.con, ui_final.dex, ui_final.int_stat, ui_final.wit
                ));
            }
            // Verify ItemsList (0x1b) packets were emitted during remove/refund.
            let items_list_count = c2
                .packets_from(seq_rm)
                .filter(|p| p.opcode == Some(0x1b))
                .filter_map(|p| decode_items_list(&p.body).ok())
                .count();
            if items_list_count == 0 {
                gaps.push("missing ItemsList (0x1b) packet during henna removal/refund".to_string());
            }
            Ok(())
        })();
        c2.logout_graceful(Duration::from_secs(2));
        relog_res?;

        if !gaps.is_empty() {
            return Err(gaps.join("; "));
        }
        Ok(format!(
            "Henna lifecycle verified live: +5 STR cap, 3-slot cap, incompatible refusal, DB relog persistence, 5-dye refund, fee=price/5, full stat restore (base STR={base_str})"
        ))
    })();
    res.map_err(|e| fail_ev("Henna tattoo live contract gap", e))
}

/// Runs the two new Layer 2b checks under the `c4_combat_skills` module group.
pub(crate) fn run_extra_checks(
    ctx: &mut OracleCtx,
    config: &crate::oracles::OracleConfig,
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) {
    if config.matches_check("c4_combat_skills::dance_song_mp_stacking") {
        record_check(
            ctx,
            "c4_combat_skills::dance_song_mp_stacking",
            GROUP,
            check_dance_song_mp_stacking(game_port, timeout),
        );
    }
    if config.matches_check("c4_combat_skills::henna_tattoos") {
        record_check(
            ctx,
            "c4_combat_skills::henna_tattoos",
            GROUP,
            check_henna_tattoos(game_port, db_path, timeout),
        );
    }
}
