//! Live TCP death penalty, resurrection, overhit, and quest-reward smoke suite
//! (ported from `scripts/live-death-quest-smoke.js`).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{params, OptionalExtension};
use serde_json::Value;

use crate::checker::current_env_map;
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{
    console_messages, err_msg, get_char_progress_by_id, latest_user_info, login_and_read,
    msg_int_args, open_db, query_item_amount, select_target, wait_for_mob, with_tail, SmokeConfig,
    SmokeResult, SuiteCtx,
};
use crate::wire_client::{
    decode_npc_html_message, decode_skills_list, decode_social_action, decode_system_message,
    C4WireClient, NpcInfoHeader,
};

const GREMLIN: i32 = 5198;
const MINIA: i32 = 7029;
const TALLOTH: i32 = 7141;
const HUNT: (i32, i32, i32) = (-71338, 258271, -3104);
const TOWN: (i32, i32, i32) = (-83175, 243065, -3718);
const DE_TOWN: (i32, i32, i32) = (11012, 14128, -4242);
const ARROWHEAD: i64 = 963;
const ADENA: i64 = 57;
const ENCHANT_ARMOR_D: i64 = 956;
const LOST_L10: i64 = 2038;
const VICTIM_START_EXP: i64 = 55000;
const VICTIM_AFTER_DEATH_EXP: i64 = 52962;
const VICTIM_AFTER_RESURRECT_EXP: i64 = 54380;

fn death_quest_ini() -> String {
    "[AuthServer]\n\
     hostname = 127.0.0.1\n\
     port = 0\n\
     [GameServer]\n\
     hostname = 127.0.0.1\n\
     port = 0\n\
     allowDirectZeroAuth = true\n\
     [WorldObserver]\n\
     enabled = false\n\
     [BotPopulation]\n\
     enabled = false\n\
     [ClanSimulation]\n\
     enabled = false\n\
     [Sieges]\n\
     enabled = false\n\
     [ClanWars]\n\
     enabled = false\n\
     [SevenSigns]\n\
     enabled = false\n\
     [General]\n\
     maxLevel = 78\n\
     progressionPreset = x1\n\
     expRate = 1.0\n\
     spRate = 1.0\n\
     questRewardRate = 1.0\n\
     questExpRate = 30\n\
     questSpRate = 1.0\n"
        .to_string()
}

struct SeededIds {
    victim: i64,
    victim2: i64,
    oracle: i64,
    overhit: i64,
    quest: i64,
    scripted: i64,
}

fn seed_world(db_path: &Path) -> Result<SeededIds, String> {
    let conn = open_db(db_path)?;
    let mk = |account: &str, name: &str, class_id: i64, race: i64, level: i64, exp: i64, hp: i64, mp: i64, loc: (i32, i32, i32)| -> Result<i64, String> {
        conn.execute(
            "INSERT OR IGNORE INTO accounts(username, password) VALUES (?1, 'test')",
            params![account],
        )
        .map_err(|e| format!("Seed account {account}: {e}"))?;
        conn.execute(
            "INSERT INTO characters(username,name,title,classId,race,level,hp,maxHp,mp,maxMp,cp,exp,sp,pk,pvp,sex,face,hair,hairColor,karma,locX,locY,locZ,head) \
             VALUES (?1,?2,'',?3,?4,?5,?6,?7,?8,900,64,?9,0,0,0,0,0,0,0,0,?10,?11,?12,0)",
            params![account, name, class_id, race, level, hp, hp.max(400), mp, exp, loc.0, loc.1, loc.2],
        )
        .map_err(|e| format!("Seed char {name}: {e}"))?;
        Ok(conn.last_insert_rowid())
    };
    let add_skill = |self_id: i64, name: &str, level: i64, cid: i64| -> Result<(), String> {
        conn.execute(
            "INSERT INTO skills(selfId,name,passive,level,characterId) VALUES (?1,?2,0,?3,?4)",
            params![self_id, name, level, cid],
        )
        .map_err(|e| format!("Seed skill {self_id}: {e}"))?;
        Ok(())
    };
    let add_item = |self_id: i64, name: &str, amount: i64, equipped: i64, slot: i64, cid: i64| -> Result<(), String> {
        conn.execute(
            "INSERT INTO items(selfId,name,amount,enchant,equipped,slot,characterId) VALUES (?1,?2,?3,0,?4,?5,?6)",
            params![self_id, name, amount, equipped, slot, cid],
        )
        .map_err(|e| format!("Seed item {self_id}: {e}"))?;
        Ok(())
    };

    let victim = mk("dq_victim_1", "DqVictim1", 10, 0, 10, VICTIM_START_EXP, 1, 400, HUNT)?;
    let victim2 = mk("dq_victim_2", "DqVictim2", 10, 0, 10, VICTIM_START_EXP, 1, 400, HUNT)?;
    let oracle = mk("dq_oracle_1", "DqOracle", 29, 0, 70, 0, 900, 900, HUNT)?;
    add_skill(1016, "Resurrection", 7, oracle)?;

    let overhit = mk("dq_overhit_1", "DqOverhit", 0, 0, 1, 0, 500, 400, HUNT)?;
    add_skill(3, "Power Strike", 9, overhit)?;
    add_item(1, "Short Sword", 1, 1, 7, overhit)?;

    let quest = mk("dq_quest_1", "DqQuestHero", 0, 0, 14, 253_500, 500, 400, TOWN)?;
    add_item(ARROWHEAD, "Arrowhead", 10, 0, 0, quest)?;

    let scripted = mk("dq_scripted_1", "DqScripted", 31, 2, 16, 0, 500, 400, (DE_TOWN.0 - 40, DE_TOWN.1, DE_TOWN.2))?;
    add_item(1081, "Onyx Beast Eye", 1, 0, 0, scripted)?;
    add_item(1082, "Taint Stone", 1, 0, 0, scripted)?;
    add_item(1083, "Succubus Blood", 1, 0, 0, scripted)?;

    Ok(SeededIds {
        victim,
        victim2,
        oracle,
        overhit,
        quest,
        scripted,
    })
}

struct DeathRow {
    exp_before: i64,
    exp_lost: i64,
    exp_after: i64,
    pending: bool,
    resolution_reason: Option<String>,
}

fn death_row(db_path: &Path, char_id: i64) -> Result<Option<DeathRow>, String> {
    let conn = open_db(db_path)?;
    conn.query_row(
        "SELECT expBeforeDeath, expLost, expAfterDeath, pendingRestoration, resolutionReason FROM character_death_experience WHERE characterId = ?1",
        params![char_id],
        |r| {
            Ok(DeathRow {
                exp_before: r.get(0)?,
                exp_lost: r.get(1)?,
                exp_after: r.get(2)?,
                pending: r.get::<_, i64>(3)? == 1,
                resolution_reason: r.get(4)?,
            })
        },
    )
    .optional()
    .map_err(|e| format!("Query death row: {e}"))
}

fn skill_levels(db_path: &Path, char_id: i64) -> Result<HashMap<i64, i64>, String> {
    let conn = open_db(db_path)?;
    let mut stmt = conn
        .prepare("SELECT selfId, level FROM skills WHERE characterId = ?1")
        .map_err(|e| format!("Prepare skills query: {e}"))?;
    let rows = stmt
        .query_map(params![char_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
        .map_err(|e| format!("Query skills: {e}"))?;
    let mut map = HashMap::new();
    for pair in rows {
        let (id, lv) = pair.map_err(|e| format!("Read skill row: {e}"))?;
        map.insert(id, lv);
    }
    Ok(map)
}

fn die_to_gremlin(client: &mut C4WireClient, char_id: i32, label: &str) -> Result<NpcInfoHeader, String> {
    let gremlin = wait_for_mob(client, GREMLIN, true, &HashSet::new(), 900.0, Duration::from_secs(9))?;
    select_target(client, gremlin.object_id, gremlin.x, gremlin.y, gremlin.z, Duration::from_secs(3))?;
    let deadline = Instant::now() + Duration::from_secs(18);
    let seq = client.next_seq();
    while Instant::now() < deadline {
        client.attack(gremlin.object_id, gremlin.x, gremlin.y, gremlin.z, false)?;
        if client
            .wait_packet(seq, Duration::from_millis(1300), |p| {
                p.opcode == Some(0x06)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == char_id
            })
            .is_ok()
        {
            client.pump(Duration::from_millis(700));
            return Ok(gremlin);
        }
        client.pump(Duration::from_millis(250));
    }
    Err(format!("{label}: player did not die to Gremlin"))
}

pub fn run(config: &SmokeConfig, ctx: &mut SuiteCtx) -> SmokeResult {
    let env = current_env_map();
    let opts = HarnessOptions {
        data_dir: Some(config.effective_data_dir()),
        ini_content: Some(death_quest_ini()),
        config_path: None,
        require_observer: false,
        temp_prefix: "l2-smoke-death-quest-",
    };
    let mut harness = ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(30),
        &env,
    )
    .map_err(err_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let ids = if harness.is_external() {
        return Err(err_msg(
            "death-quest requires an isolated managed server (cannot seed world against an external endpoint)",
        ));
    } else {
        harness.stop_strict("schema bootstrap").map_err(err_msg)?;
        let ids = seed_world(&db_path).map_err(err_msg)?;
        harness.restart(Duration::from_secs(30)).map_err(err_msg)?;
        ids
    };
    let _ = ids.oracle;
    let port = harness.game_port();
    let timeout = config.timeout;

    // 1/2. Death penalty + Oracle 1016 WIT-scaled resurrection.
    let (mut victim, v_ui) = login_and_read(port, "dq_victim_1", true, 900, timeout).map_err(|e| with_tail(e, &harness))?;
    let (mut oracle, o_ui) = login_and_read(port, "dq_oracle_1", true, 900, timeout).map_err(|e| with_tail(e, &harness))?;
    if o_ui.class_id != Some(29) || (v_ui.level, v_ui.exp, v_ui.class_id) != (Some(10), Some(VICTIM_START_EXP as i32), Some(10)) {
        return Err(with_tail("Initial victim/oracle state mismatch", &harness));
    }
    let _ = oracle
        .wait_packet(0, Duration::from_secs(5), |p| {
            p.opcode == Some(0x03)
                && p.body.len() >= 21
                && i32::from_le_bytes([p.body[17], p.body[18], p.body[19], p.body[20]]) == ids.victim as i32
        })
        .map_err(|e| with_tail(e, &harness))?;
    let _ = die_to_gremlin(&mut victim, ids.victim as i32, "resurrection victim").map_err(|e| with_tail(e, &harness))?;
    let db_row = get_char_progress_by_id(&db_path, ids.victim)
        .map_err(|e| with_tail(e, &harness))?
        .ok_or_else(|| with_tail("Missing victim DB row after death", &harness))?;
    let dr = death_row(&db_path, ids.victim).map_err(|e| with_tail(e, &harness))?.ok_or_else(|| with_tail("Missing pending death row", &harness))?;
    if (db_row.level, db_row.exp) != (10, VICTIM_AFTER_DEATH_EXP)
        || !dr.pending
        || (dr.exp_before, dr.exp_lost, dr.exp_after) != (VICTIM_START_EXP, LOST_L10, VICTIM_AFTER_DEATH_EXP)
    {
        return Err(with_tail("Level 10 death penalty mismatch", &harness));
    }
    ctx.pass("death penalty: 55000 -> 52962, pending row expLost=2038", None);

    select_target(&mut oracle, ids.victim as i32, HUNT.0, HUNT.1, HUNT.2, Duration::from_secs(4))
        .map_err(|e| with_tail(e, &harness))?;
    let rev_seq = victim.next_seq();
    let cast_seq = oracle.next_seq();
    oracle.skill_use(1016, false, false).map_err(|e| with_tail(e, &harness))?;
    let _ = victim
        .wait_packet(rev_seq, Duration::from_secs(9), |p| {
            p.opcode == Some(0x07)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == ids.victim as i32
        })
        .map_err(|e| with_tail(e, &harness))?;
    victim.pump(Duration::from_millis(700));
    oracle.pump(Duration::from_millis(700));
    let db_row = get_char_progress_by_id(&db_path, ids.victim)
        .map_err(|e| with_tail(e, &harness))?
        .ok_or_else(|| with_tail("Missing victim DB row after resurrection", &harness))?;
    let dr = death_row(&db_path, ids.victim)
        .map_err(|e| with_tail(e, &harness))?
        .ok_or_else(|| with_tail("Missing death row after resurrection", &harness))?;
    let expected_hp = (db_row.max_hp as f64 * 0.7 + 0.5).floor() as i64;
    let has_social9 = oracle.packets_from(cast_seq).any(|p| {
        p.opcode == Some(0x2d)
            && decode_social_action(&p.body).is_ok_and(|s| s.object_id == ids.victim as i32 && s.action_id == 9)
    });
    if db_row.level != 10
        || db_row.exp != VICTIM_AFTER_RESURRECT_EXP
        || db_row.hp != expected_hp
        || dr.pending
        || dr.resolution_reason.as_deref() != Some("resurrection")
        || latest_user_info(victim.packet_log()).and_then(|(_, u)| u.exp) != Some(VICTIM_AFTER_RESURRECT_EXP as i32)
        || !has_social9
    {
        return Err(with_tail("Oracle 1016 WIT-scaled resurrection mismatch", &harness));
    }
    ctx.pass("Oracle 1016 WIT-scaled resurrection: 52962 -> 54380, row resurrection", None);
    victim.logout_graceful(Duration::from_millis(1500));
    oracle.logout_graceful(Duration::from_millis(1500));

    // 3. Second death -> RestartPoint(0).
    let (mut victim2, _) = login_and_read(port, "dq_victim_2", true, 900, timeout).map_err(|e| with_tail(e, &harness))?;
    let _ = die_to_gremlin(&mut victim2, ids.victim2 as i32, "restart victim").map_err(|e| with_tail(e, &harness))?;
    let rst_seq = victim2.next_seq();
    victim2.restart_point(0).map_err(|e| with_tail(e, &harness))?;
    let tp_pkt = victim2
        .wait_packet(rst_seq, Duration::from_secs(7), |p| p.opcode == Some(0x28))
        .map_err(|e| with_tail(e, &harness))?;
    let seq_app = victim2.next_seq().max(tp_pkt.seq.saturating_add(1));
    victim2
        .send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30))
        .map_err(|e| with_tail(e, &harness))?;
    let _ = victim2
        .wait_packet(seq_app, Duration::from_secs(7), |p| p.opcode == Some(0x04))
        .map_err(|e| with_tail(e, &harness))?;
    victim2.pump(Duration::from_millis(700));
    let db_row = get_char_progress_by_id(&db_path, ids.victim2)
        .map_err(|e| with_tail(e, &harness))?
        .ok_or_else(|| with_tail("Missing victim2 DB row after RestartPoint", &harness))?;
    let dr = death_row(&db_path, ids.victim2)
        .map_err(|e| with_tail(e, &harness))?
        .ok_or_else(|| with_tail("Missing victim2 death row after RestartPoint", &harness))?;
    if (db_row.level, db_row.exp) != (10, VICTIM_AFTER_DEATH_EXP)
        || dr.pending
        || dr.resolution_reason.as_deref() != Some("restart_to_town")
    {
        return Err(with_tail("RestartPoint(0) mismatch", &harness));
    }
    ctx.pass("RestartPoint(0): exp stays 52962, row cleared restart_to_town", None);
    victim2.logout_graceful(Duration::from_millis(1500));

    // 4. Overhit Power Strike kill -> SystemMessage 361 + 36/2.
    let (mut fighter, f_ui) = login_and_read(port, "dq_overhit_1", true, 900, timeout).map_err(|e| with_tail(e, &harness))?;
    if (f_ui.level, f_ui.exp, f_ui.sp) != (Some(1), Some(0), Some(0)) {
        return Err(with_tail("Overhit fighter must start at 1/0/0", &harness));
    }
    let gremlin = wait_for_mob(&mut fighter, GREMLIN, true, &HashSet::new(), 900.0, Duration::from_secs(9))
        .map_err(|e| with_tail(e, &harness))?;
    let (fx, fy, fz) = fighter.actor_loc();
    fighter.walk(gremlin.x - 20, gremlin.y, gremlin.z, fx, fy, fz).map_err(|e| with_tail(e, &harness))?;
    fighter.pump(Duration::from_millis(5500));
    select_target(&mut fighter, gremlin.object_id, gremlin.x, gremlin.y, gremlin.z, Duration::from_secs(3))
        .map_err(|e| with_tail(e, &harness))?;
    let cast_seq = fighter.next_seq();
    fighter.skill_use(3, false, false).map_err(|e| with_tail(e, &harness))?;
    let msg95_pkt = fighter
        .wait_packet(cast_seq, Duration::from_secs(10), |p| {
            p.opcode == Some(0x64) && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 95)
        })
        .map_err(|e| with_tail(e, &harness))?;
    fighter.pump(Duration::from_millis(600));
    let has_361 = !console_messages(fighter.packet_log(), cast_seq, Some(361)).is_empty();
    let msg95 = decode_system_message(&msg95_pkt.body).map_err(|e| with_tail(e.to_string(), &harness))?;
    let db_row = get_char_progress_by_id(&db_path, ids.overhit)
        .map_err(|e| with_tail(e, &harness))?
        .ok_or_else(|| with_tail("Missing overhit fighter DB row", &harness))?;
    if !has_361 || msg_int_args(&msg95) != vec![36, 2] || (db_row.level, db_row.exp, db_row.sp) != (1, 36, 2) {
        return Err(with_tail(format!("Overhit kill mismatch: has_361={has_361} msg95={msg95:?} db={db_row:?}"), &harness));
    }
    ctx.pass("overhit skill kill: SystemMessage 361 + 95 [36,2], exp 36", None);
    fighter.logout_graceful(Duration::from_millis(1500));

    // 5. Q303 reward scaling (questExpRate=30 -> 60000 EXP, level 14 -> 15).
    let (mut hero, h_ui) = login_and_read(port, "dq_quest_1", true, 900, timeout).map_err(|e| with_tail(e, &harness))?;
    if (h_ui.level, h_ui.exp) != (Some(14), Some(253_500)) {
        return Err(with_tail("Quest hero must start at 14/253500", &harness));
    }
    let minia = wait_for_mob(&mut hero, MINIA, false, &HashSet::new(), 900.0, Duration::from_secs(9))
        .map_err(|e| with_tail(e, &harness))?;
    select_target(&mut hero, minia.object_id, minia.x, minia.y, minia.z, Duration::from_secs(3))
        .map_err(|e| with_tail(e, &harness))?;
    let hseq = hero.next_seq();
    hero.action(minia.object_id, minia.x, minia.y, minia.z, false).map_err(|e| with_tail(e, &harness))?;
    let _ = hero.wait_packet(hseq, Duration::from_secs(5), |p| p.opcode == Some(0x0f)).map_err(|e| with_tail(e, &harness))?;
    hero.bypass("quest 303 start").map_err(|e| with_tail(e, &harness))?;
    hero.pump(Duration::from_millis(500));
    let tseq = hero.next_seq();
    hero.bypass("quest 303 show_quest").map_err(|e| with_tail(e, &harness))?;
    let q95_pkt = hero
        .wait_packet(tseq, Duration::from_secs(9), |p| {
            p.opcode == Some(0x64) && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 95)
        })
        .map_err(|e| with_tail(e, &harness))?;
    hero.pump(Duration::from_millis(900));
    let q95 = decode_system_message(&q95_pkt.body).map_err(|e| with_tail(e.to_string(), &harness))?;
    if msg_int_args(&q95) != vec![60_000, 0] {
        return Err(with_tail(format!("Q303 scaled reward mismatch: {q95:?}"), &harness));
    }
    if console_messages(hero.packet_log(), tseq, Some(96)).is_empty() {
        return Err(with_tail("Q303 level-up missing SystemMessage 96", &harness));
    }
    let has_s15 = hero.packets_from(tseq).any(|p| {
        p.opcode == Some(0x2d)
            && decode_social_action(&p.body).is_ok_and(|s| s.object_id == ids.quest as i32 && s.action_id == 15)
    });
    if !has_s15 {
        return Err(with_tail("Q303 level-up missing SocialAction(15)", &harness));
    }
    let skills_pkt = hero
        .packets_from(tseq)
        .find(|p| p.opcode == Some(0x58))
        .ok_or_else(|| with_tail("Q303 level-up missing SkillsList", &harness))?;
    let sl = decode_skills_list(&skills_pkt.body).map_err(|e| with_tail(e.to_string(), &harness))?;
    let smap: HashMap<i32, i32> = sl.skills.into_iter().map(|s| (s.id, s.level)).collect();
    let db_skills = skill_levels(&db_path, ids.quest).map_err(|e| with_tail(e, &harness))?;
    for (id, lv) in [(3, 9), (16, 9), (56, 9), (141, 3), (142, 5)] {
        if smap.get(&id) != Some(&lv) || db_skills.get(&i64::from(id)) != Some(&i64::from(lv)) {
            return Err(with_tail(format!("Level 15 skill {id} expected {lv}"), &harness));
        }
    }
    let hero_db = get_char_progress_by_id(&db_path, ids.quest)
        .map_err(|e| with_tail(e, &harness))?
        .ok_or_else(|| with_tail("Missing Q303 hero DB row", &harness))?;
    let hero_ui_post = latest_user_info(hero.packet_log())
        .ok_or_else(|| with_tail("Missing Q303 hero UserInfo after turn-in", &harness))?.1;
    if (hero_ui_post.level, hero_ui_post.exp) != (Some(15), Some(313_500)) {
        return Err(with_tail(
            format!("Q303 hero UserInfo mismatch: expected 15/313500, got {:?}/{:?}", hero_ui_post.level, hero_ui_post.exp),
            &harness,
        ));
    }
    if (hero_db.level, hero_db.exp) != (15, 313_500)
        || hero_db.hp != hero_db.max_hp
        || hero_db.mp != hero_db.max_mp
        || query_item_amount(&db_path, ids.quest, ARROWHEAD).map_err(|e| with_tail(e, &harness))? != 0
        || query_item_amount(&db_path, ids.quest, ADENA).map_err(|e| with_tail(e, &harness))? < 1000
    {
        return Err(with_tail("Q303 post-turn-in state mismatch", &harness));
    }
    ctx.pass("quest reward scaling + level-up: 60000 EXP, 14 -> 15 at 313500, Level 15 skills", None);
    hero.logout_graceful(Duration::from_millis(1500));

    // 6. Scripted quest Q003 over real TCP.
    let (mut de, _) = login_and_read(port, "dq_scripted_1", true, 900, timeout).map_err(|e| with_tail(e, &harness))?;
    let de_before = get_char_progress_by_id(&db_path, ids.scripted)
        .map_err(|e| with_tail(e, &harness))?
        .ok_or_else(|| with_tail("Missing scripted Q003 DB row before accept", &harness))?;
    let adena_before = query_item_amount(&db_path, ids.scripted, ADENA).map_err(|e| with_tail(e, &harness))?;
    let talloth = wait_for_mob(&mut de, TALLOTH, false, &HashSet::new(), 900.0, Duration::from_secs(9))
        .map_err(|e| with_tail(e, &harness))?;
    select_target(&mut de, talloth.object_id, talloth.x, talloth.y, talloth.z, Duration::from_secs(3))
        .map_err(|e| with_tail(e, &harness))?;
    let hseq = de.next_seq();
    de.action(talloth.object_id, talloth.x, talloth.y, talloth.z, false).map_err(|e| with_tail(e, &harness))?;
    let _ = de.wait_packet(hseq, Duration::from_secs(5), |p| p.opcode == Some(0x0f)).map_err(|e| with_tail(e, &harness))?;
    let aseq = de.next_seq();
    de.bypass("quest 3 start").map_err(|e| with_tail(e, &harness))?;
    let ql_pkt = de.wait_packet(aseq, Duration::from_secs(5), |p| p.opcode == Some(0x80)).map_err(|e| with_tail(e, &harness))?;
    let ql = crate::wire_client::decode_quest_list(&ql_pkt.body).map_err(|e| with_tail(e.to_string(), &harness))?;
    if !ql.iter().any(|q| q.quest_id == 3) {
        return Err(with_tail("QuestList must contain started Q003", &harness));
    }
    de.logout_graceful(Duration::from_millis(1500));

    // Advance Q003 cond -> 2 offline (input fixture for completion stage).
    {
        let conn = open_db(&db_path).map_err(|e| with_tail(e, &harness))?;
        let raw: String = conn
            .query_row(
                "SELECT variables FROM character_quests WHERE characterId = ?1 AND questId = 3",
                params![ids.scripted],
                |r| r.get(0),
            )
            .map_err(|e| with_tail(e.to_string(), &harness))?;
        let mut v: Value = serde_json::from_str(&raw)
            .map_err(|e| with_tail(format!("Malformed Q003 variables JSON '{raw}': {e}"), &harness))?;
        let obj = v.as_object_mut()
            .ok_or_else(|| with_tail(format!("Q003 variables JSON is not an object: '{raw}'"), &harness))?;
        obj.insert("cond".to_string(), Value::String("2".to_string()));
        conn.execute(
            "UPDATE character_quests SET variables = ?1 WHERE characterId = ?2 AND questId = 3",
            params![v.to_string(), ids.scripted],
        )
        .map_err(|e| with_tail(e.to_string(), &harness))?;
    }

    let (mut de2, _) = login_and_read(port, "dq_scripted_1", true, 900, timeout).map_err(|e| with_tail(e, &harness))?;
    let talloth2 = wait_for_mob(&mut de2, TALLOTH, false, &HashSet::new(), 900.0, Duration::from_secs(9))
        .map_err(|e| with_tail(e, &harness))?;
    select_target(&mut de2, talloth2.object_id, talloth2.x, talloth2.y, talloth2.z, Duration::from_secs(3))
        .map_err(|e| with_tail(e, &harness))?;
    let dseq = de2.next_seq();
    de2.action(talloth2.object_id, talloth2.x, talloth2.y, talloth2.z, false).map_err(|e| with_tail(e, &harness))?;
    let dhtml_pkt = de2.wait_packet(dseq, Duration::from_secs(5), |p| p.opcode == Some(0x0f)).map_err(|e| with_tail(e, &harness))?;
    let dhtml = decode_npc_html_message(&dhtml_pkt.body).map_err(|e| with_tail(e.to_string(), &harness))?.html;
    if !dhtml.contains("The seal has been broken") {
        return Err(with_tail(format!("Q003 completion HTML mismatch: {dhtml}"), &harness));
    }
    de2.pump(Duration::from_millis(500));
    let de_after = get_char_progress_by_id(&db_path, ids.scripted)
        .map_err(|e| with_tail(e, &harness))?
        .ok_or_else(|| with_tail("Missing scripted Q003 DB row after completion", &harness))?;
    let adena_after = query_item_amount(&db_path, ids.scripted, ADENA).map_err(|e| with_tail(e, &harness))?;
    let scroll_amt = query_item_amount(&db_path, ids.scripted, ENCHANT_ARMOR_D).map_err(|e| with_tail(e, &harness))?;
    let q3_state: Option<String> = open_db(&db_path)
        .map_err(|e| with_tail(e, &harness))?
        .query_row(
            "SELECT state FROM character_quests WHERE characterId = ?1 AND questId = 3",
            params![ids.scripted],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| with_tail(e.to_string(), &harness))?;
    if q3_state.as_deref() != Some("completed")
        || scroll_amt != 1
        || adena_after - adena_before != 0
        || de_after.exp - de_before.exp != 0
    {
        return Err(with_tail("Q003 completion state mismatch", &harness));
    }
    de2.logout_graceful(Duration::from_millis(1500));
    ctx.pass("scripted Q003 live TCP: accept -> QuestList -> relogin -> complete -> item 956, 0 Adena / 0 EXP", None);

    let _ = harness.stop_strict("final shutdown").map_err(err_msg)?;
    harness.shutdown();
    Ok(())
}
