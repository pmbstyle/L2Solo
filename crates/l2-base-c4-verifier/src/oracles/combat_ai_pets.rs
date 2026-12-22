//! Groups 3, 4, 5 live TCP & catalog oracle:
//! - Group 3: `combat_skills_sa_effects`
//! - Group 4: `mob_ai_geodata_doors`
//! - Group 5: `pets_summons_cubics`
//!
//! Zero SQL outcome seeding. Opens SQLite strictly read-only.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use l2_c4_protocol::wire::PacketWriter;
use serde_json::Value;

use crate::oracles::{
    open_db_readonly, oracle_base_ini_content, oracle_env, OracleConfig, OracleCtx,
    OracleModuleResult,
};
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{ensure_char, kill_mob, latest_user_info, login_and_read, select_target, wait_for_mob};

const GROUP_COMBAT: &str = "combat_skills_sa_effects";
const GROUP_AI_GEO: &str = "mob_ai_geodata_doors";
const GROUP_PETS: &str = "pets_summons_cubics";
const ACCOUNT_KILLER: &str = "headless_1";
const CHAR_KILLER: &str = "HeadlessChar1";
const ACCOUNT_IDLE: &str = "headless_2";
const CHAR_IDLE: &str = "HeadlessChar2";
const GREMLIN_TEMPLATE_ID: i32 = 5198;
const GREMLIN_FRESH_EXP: i64 = 29;
const GREMLIN_FRESH_SP: i64 = 2;
const POWER_STRIKE_SKILL_ID: i32 = 3;

fn count_infinity_reflect_skill_entries(source: &str) -> usize {
    source
        .lines()
        .filter(|line| {
            line.contains("SkillData {")
                && (line.contains("reflectSkillPhysic") || line.contains("reflectSkillMagic"))
        })
        .count()
}

fn read_expected_reflect_count(repo_root: &Path) -> Result<usize, String> {
    let path = repo_root
        .join("verification")
        .join("c4")
        .join("oracle-vectors")
        .join("effects.json");
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
    let val: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("Failed parsing {}: {e}", path.display()))?;
    let vectors = val
        .get("vectors")
        .and_then(Value::as_array)
        .ok_or_else(|| "effects.json missing vectors array".to_string())?;
    for v in vectors {
        if v.get("ruleId").and_then(Value::as_str) == Some("effect.damage_reflection")
            && v.get("inputs")
                .and_then(|i| i.get("audit"))
                .and_then(Value::as_str)
                == Some("reflect stat entries")
        {
            if let Some(n) = v
                .get("expected")
                .and_then(|e| e.get("equipmentReflectSkillEntryCount"))
                .and_then(Value::as_u64)
            {
                return usize::try_from(n)
                    .map_err(|_| format!("equipmentReflectSkillEntryCount overflow: {n}"));
            }
        }
    }
    Err("effect.damage_reflection reflect-source-audit vector not found".to_string())
}

fn read_char_exp_sp_ro(db_path: &Path, char_name: &str) -> Result<(i64, i64), String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT exp, sp FROM characters WHERE name = ?1",
        rusqlite::params![char_name],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .map_err(|e| format!("read-only exp/sp '{char_name}': {e}"))
}

fn send_change_wait_type(
    client: &mut crate::wire_client::C4WireClient,
    wait_type: i32,
) -> Result<(), String> {
    let mut w = PacketWriter::new(0x1d);
    w.write_d(wait_type);
    client.send_packet(w)
}

pub fn run(config: &OracleConfig) -> OracleModuleResult {
    let start = Instant::now();
    let mut ctx = OracleCtx::new("combat_ai_pets");

    // 1. Data audit: effect.damage_reflection (5 actual vs 6 expected in oracle vectors)
    let equip_path = config
        .repo_root
        .join("crates")
        .join("l2-items-core")
        .join("src")
        .join("equipment_skills_data.rs");
    match (
        fs::read_to_string(&equip_path),
        read_expected_reflect_count(&config.repo_root),
    ) {
        (Ok(src), Ok(expected)) => {
            let actual = count_infinity_reflect_skill_entries(&src);
            if actual == expected {
                ctx.pass_with_rule(
                    "combat_ai_pets::equipment_reflect_catalog_audit",
                    GROUP_COMBAT,
                    "effect.damage_reflection",
                    format!("equipment_skills_data.rs matches expected {expected} reflectSkill entries"),
                );
            } else {
                ctx.fail(
                    "combat_ai_pets::equipment_reflect_catalog_audit",
                    GROUP_COMBAT,
                    Some("TON14/L2Solo#293"),
                    Some("effect.damage_reflection"),
                    format!(
                        "Catalog mismatch: equipment_skills_data.rs exposes {actual} reflectSkillPhysic/reflectSkillMagic entries vs oracle expectation {expected}"
                    ),
                    Some(format!(
                        "crates/l2-items-core/src/equipment_skills_data.rs: actual={actual}, effects.json expected={expected}"
                    )),
                );
            }
        }
        (Err(e), _) => {
            ctx.fail(
                "combat_ai_pets::equipment_reflect_catalog_audit",
                GROUP_COMBAT,
                Some("TON14/L2Solo#293"),
                Some("effect.damage_reflection"),
                "Failed reading equipment_skills_data.rs",
                Some(e.to_string()),
            );
        }
        (_, Err(e)) => {
            ctx.fail(
                "combat_ai_pets::equipment_reflect_catalog_audit",
                GROUP_COMBAT,
                Some("TON14/L2Solo#293"),
                Some("effect.damage_reflection"),
                "Failed reading effects.json expectation for effect.damage_reflection",
                Some(e),
            );
        }
    }

    // 2. Doors catalog integrity check
    let doors_path = config.data_dir.join("ClanHalls").join("doors.json");
    match fs::read_to_string(&doors_path)
        .map_err(|e| e.to_string())
        .and_then(|raw| serde_json::from_str::<Value>(&raw).map_err(|e| e.to_string()))
    {
        Ok(Value::Array(arr)) if !arr.is_empty() => {
            ctx.pass(
                "combat_ai_pets::doors_catalog_audit",
                GROUP_AI_GEO,
                format!("Parsed {} clan hall doors from data/ClanHalls/doors.json", arr.len()),
            );
        }
        Ok(_) => {
            ctx.fail(
                "combat_ai_pets::doors_catalog_audit",
                GROUP_AI_GEO,
                None,
                None,
                "data/ClanHalls/doors.json is empty or not an array",
                None,
            );
        }
        Err(err) => {
            ctx.fail(
                "combat_ai_pets::doors_catalog_audit",
                GROUP_AI_GEO,
                None,
                None,
                "Failed parsing data/ClanHalls/doors.json",
                Some(err),
            );
        }
    }

    // 3. Live TCP combat, posture, Gremlin exact EXP/SP + bystander control, paired skill positive/negative control
    let env = oracle_env();
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(oracle_base_ini_content().to_string()),
        require_observer: false,
        temp_prefix: "l2-oracle-combat-",
        ..HarnessOptions::default()
    };

    let mut harness = match ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(30),
        &env,
    ) {
        Ok(h) => h,
        Err(err) => {
            ctx.fail(
                "combat_ai_pets::server_boot",
                GROUP_COMBAT,
                None,
                None,
                "Failed to spawn isolated base-game l2-server",
                Some(err),
            );
            return ctx.into_result(
                &[GROUP_COMBAT, GROUP_AI_GEO, GROUP_PETS],
                u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
    };

    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();
    let timeout = config.timeout;

    if let Err(err) = ensure_char(game_port, ACCOUNT_KILLER, CHAR_KILLER, timeout)
        .and_then(|()| ensure_char(game_port, ACCOUNT_IDLE, CHAR_IDLE, timeout))
    {
        ctx.fail(
            "combat_ai_pets::char_setup",
            GROUP_COMBAT,
            None,
            None,
            "Failed creating killer/bystander characters",
            Some(err),
        );
        ctx.server_log_tail = Some(harness.log_tail());
        harness.shutdown();
        return ctx.into_result(
            &[GROUP_COMBAT, GROUP_AI_GEO, GROUP_PETS],
            u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        );
    }

    match (
        login_and_read(game_port, ACCOUNT_KILLER, true, 400, timeout),
        login_and_read(game_port, ACCOUNT_IDLE, false, 300, timeout),
    ) {
        (Ok((mut killer, k_ui)), Ok((mut idle, i_ui))) => {
            let k_exp0 = i64::from(k_ui.exp.unwrap_or(0));
            let k_sp0 = i64::from(k_ui.sp.unwrap_or(0));
            let i_exp0 = i64::from(i_ui.exp.unwrap_or(0));
            let i_sp0 = i64::from(i_ui.sp.unwrap_or(0));

            // Positive control: sit/stand ChangeWaitType broadcast (0x2f) matching actor_id & wait_type
            let killer_id = killer.actor_id();
            let seq_sit = killer.next_seq();
            let sit_res = send_change_wait_type(&mut killer, 0).and_then(|()| {
                killer.wait_packet(seq_sit, Duration::from_secs(3), |p| {
                    p.opcode == Some(0x2f)
                        && p.body.len() >= 9
                        && killer_id.is_some_and(|id| {
                            i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == id
                        })
                        && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == 0
                })
            });
            let seq_stand = killer.next_seq();
            let stand_res = send_change_wait_type(&mut killer, 1).and_then(|()| {
                killer.wait_packet(seq_stand, Duration::from_secs(3), |p| {
                    p.opcode == Some(0x2f)
                        && p.body.len() >= 9
                        && killer_id.is_some_and(|id| {
                            i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == id
                        })
                        && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == 1
                })
            });
            if sit_res.is_ok() && stand_res.is_ok() {
                ctx.pass(
                    "combat_ai_pets::posture_toggle",
                    GROUP_COMBAT,
                    "ChangeWaitType sit/stand (0x2f) confirmed over TCP",
                );
            } else {
                ctx.fail(
                    "combat_ai_pets::posture_toggle",
                    GROUP_COMBAT,
                    Some("TON14/L2Solo#297"),
                    Some("regen.posture_residence"),
                    "Sit/stand ChangeWaitType (0x2f) failed",
                    Some(format!("sit={sit_res:?} stand={stand_res:?}")),
                );
            }

            // Real melee combat at level 1: kill Gremlin (5198), assert exact 29 EXP / 2 SP delta & DB match, bystander 0/0
            let mut killed_ids = HashSet::new();
            match wait_for_mob(&mut killer, GREMLIN_TEMPLATE_ID, true, &killed_ids, 1500.0, timeout) {
                Ok(mob) => {
                    killed_ids.insert(mob.object_id);
                    match kill_mob(&mut killer, &mob, Duration::from_secs(20), 600) {
                        Ok((_seq, _die)) => {
                            idle.pump(Duration::from_millis(300));
                            let k_hdr = latest_user_info(killer.packet_log()).map(|(_, h)| h);
                            let i_hdr = latest_user_info(idle.packet_log()).map(|(_, h)| h);
                            let k_exp1 = i64::from(k_hdr.as_ref().and_then(|h| h.exp).unwrap_or(-1));
                            let k_sp1 = i64::from(k_hdr.as_ref().and_then(|h| h.sp).unwrap_or(-1));
                            let i_exp1 = i64::from(i_hdr.as_ref().and_then(|h| h.exp).unwrap_or(-1));
                            let i_sp1 = i64::from(i_hdr.as_ref().and_then(|h| h.sp).unwrap_or(-1));
                            let db_k = read_char_exp_sp_ro(&db_path, CHAR_KILLER);
                            let db_i = read_char_exp_sp_ro(&db_path, CHAR_IDLE);
                            match (db_k, db_i) {
                                (Ok((dk_exp, dk_sp)), Ok((di_exp, di_sp)))
                                    if k_exp1 - k_exp0 == GREMLIN_FRESH_EXP
                                        && k_sp1 - k_sp0 == GREMLIN_FRESH_SP
                                        && dk_exp == k_exp1
                                        && dk_sp == k_sp1
                                        && i_exp1 == i_exp0
                                        && i_sp1 == i_sp0
                                        && di_exp == i_exp0
                                        && di_sp == i_sp0 =>
                                {
                                    ctx.pass(
                                        "combat_ai_pets::melee_kill_and_bystander_control",
                                        GROUP_COMBAT,
                                        format!(
                                            "Gremlin (5198) kill granted exact +{GREMLIN_FRESH_EXP} EXP / +{GREMLIN_FRESH_SP} SP (wire & DB {dk_exp}/{dk_sp}); idle bystander stayed {di_exp}/{di_sp}"
                                        ),
                                    );
                                }
                                (dk, di) => {
                                    ctx.fail(
                                        "combat_ai_pets::melee_kill_and_bystander_control",
                                        GROUP_COMBAT,
                                        None,
                                        None,
                                        "Unexpected EXP/SP delta on Gremlin (5198) kill or bystander",
                                        Some(format!(
                                            "killer wire={k_exp0}/{k_sp0}->{k_exp1}/{k_sp1} db={dk:?}; idle wire={i_exp0}/{i_sp0}->{i_exp1}/{i_sp1} db={di:?}"
                                        )),
                                    );
                                }
                            }
                        }
                        Err(err) => {
                            ctx.fail(
                                "combat_ai_pets::melee_kill_and_bystander_control",
                                GROUP_COMBAT,
                                None,
                                None,
                                "Failed killing Gremlin (5198) over TCP",
                                Some(err),
                            );
                        }
                    }
                }
                Err(err) => {
                    ctx.fail(
                        "combat_ai_pets::melee_kill_and_bystander_control",
                        GROUP_COMBAT,
                        None,
                        None,
                        "No live Gremlin (5198) found near Talking Island spawn",
                        Some(err),
                    );
                }
            }

            // Paired skill negative + positive control on the SAME level-5 + live-target fixture:
            // - Setup: `.admin` -> `admin-set-level 5` learns Power Strike (3), select live Gremlin mob2
            // - Negative: unknown skill ID 99999 right before positive Power Strike (3) (FIFO barrier, no blind sleep!)
            // - Positive: Power Strike (3) emits MagicSkillUse (0x48) with caster_id == killer_id and skill_id == 3
            let setup_res = killer
                .say(".admin", 0, None)
                .and_then(|()| {
                    killer.pump(Duration::from_millis(200));
                    killer.bypass("admin-set-level 5")
                });
            killer.pump(Duration::from_millis(300));
            let mob2_res = wait_for_mob(
                &mut killer,
                GREMLIN_TEMPLATE_ID,
                true,
                &killed_ids,
                1500.0,
                timeout,
            );
            let skill_res = setup_res.and_then(|()| {
                let mob2 = mob2_res?;
                // Move right next to mob2 so Power Strike (melee range) never times out on a 1500-unit run.
                killer.bypass(&format!("admin-teleport {} {} {}", mob2.x, mob2.y, mob2.z))?;
                killer.pump(Duration::from_millis(200));
                killer.send_packet(PacketWriter::new(0x30))?;
                killer.pump(Duration::from_millis(200));
                select_target(&mut killer, mob2.object_id, mob2.x, mob2.y, mob2.z, timeout)?;
                let seq_neg = killer.next_seq();
                killer.skill_use(99_999, false, false)?;
                killer.skill_use(POWER_STRIKE_SKILL_ID, false, false)?;
                let skill_wait = timeout.max(Duration::from_secs(18));
                let _pos_pkt = killer.wait_packet(seq_neg, skill_wait, |p| {
                    p.opcode == Some(0x48)
                        && p.body.len() >= 13
                        && killer_id.is_some_and(|id| {
                            i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == id
                        })
                        && i32::from_le_bytes([p.body[9], p.body[10], p.body[11], p.body[12]])
                            == POWER_STRIKE_SKILL_ID
                })?;
                let bogus_casts: Vec<i32> = killer
                    .packets_from(seq_neg)
                    .filter(|p| {
                        p.opcode == Some(0x48)
                            && p.body.len() >= 13
                            && killer_id.is_some_and(|id| {
                                i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]])
                                    == id
                            })
                    })
                    .map(|p| i32::from_le_bytes([p.body[9], p.body[10], p.body[11], p.body[12]]))
                    .filter(|&sid| sid == 99_999)
                    .collect();
                if !bogus_casts.is_empty() {
                    return Err(format!("unknown skill 99999 unexpectedly emitted 0x48: {bogus_casts:?}"));
                }
                Ok(())
            });
            if skill_res.is_ok() {
                ctx.pass(
                    "combat_ai_pets::skill_dispatch_controls",
                    GROUP_COMBAT,
                    "Same level-5/target fixture: unknown skill 99999 rejected (no 0x48); learned Power Strike (3) emitted MagicSkillUse (0x48) with matching caster_id & skill_id",
                );
            } else {
                ctx.fail(
                    "combat_ai_pets::skill_dispatch_controls",
                    GROUP_COMBAT,
                    None,
                    None,
                    "Paired skill dispatch control failed",
                    Some(format!("{skill_res:?}")),
                );
            }

            let _ = killer.logout_and_close(timeout);
            let _ = idle.logout_and_close(timeout);
        }
        (Err(e), _) | (_, Err(e)) => {
            ctx.fail(
                "combat_ai_pets::login",
                GROUP_COMBAT,
                None,
                None,
                "Failed logging in combat oracle clients",
                Some(e),
            );
        }
    }

    // 4. Honest tracked gaps across Groups 3, 4, 5
    ctx.gap(
        "combat_ai_pets::damage_target_modifiers",
        GROUP_COMBAT,
        Some("TON14/L2Solo#293"),
        Some("damage.target_modifiers"),
        "Hot-skill heal/fear/confusion/soulshot/DoT-HoT and target damage modifiers remain partial (TON14/L2Solo#293)",
        None,
    );
    ctx.gap(
        "combat_ai_pets::sa_weapon_procs",
        GROUP_COMBAT,
        Some("TON14/L2Solo#293"),
        Some("sa.weapon_procs"),
        "Weapon Special Ability procs lack full live TCP oracle coverage (TON14/L2Solo#293)",
        None,
    );
    ctx.gap(
        "combat_ai_pets::posture_regen_check",
        GROUP_COMBAT,
        Some("TON14/L2Solo#297"),
        Some("regen.posture_residence"),
        "Seated/residence regen rates, mid-cast mute, and mid-leg speed updates remain tracked (TON14/L2Solo#297)",
        None,
    );
    ctx.gap(
        "combat_ai_pets::paired_accessory_slot_swap",
        GROUP_COMBAT,
        Some("TON14/L2Solo#36"),
        None,
        "Paired ring/earring slot swap parity gap remains open (TON14/L2Solo#36)",
        None,
    );
    ctx.gap(
        "combat_ai_pets::npc_kill_item_drop",
        GROUP_COMBAT,
        None,
        Some("death.npc_kill_item_drop"),
        "Multi-mob NPC drop table distribution oracle not yet promoted to blocking conformance",
        None,
    );
    ctx.gap(
        "combat_ai_pets::mob_ai_combat_loop",
        GROUP_AI_GEO,
        None,
        Some("npc.ai.combat_loop"),
        "Full mob aggro, social-assist, and leash-return AI matrix lacks dedicated live TCP oracle",
        None,
    );
    ctx.gap(
        "combat_ai_pets::geodata_los_and_doors",
        GROUP_AI_GEO,
        None,
        Some("geodata.los"),
        "Geodata LoS/barriers cannot be exercised when L2NODE_GEODATA_DIR is absent; door open/close siege sequence unverified",
        None,
    );
    ctx.gap(
        "combat_ai_pets::spawn_corpse_decay",
        GROUP_AI_GEO,
        None,
        Some("spawn.corpse_decay"),
        "Corpse decay timer oracle not yet exercised end-to-end",
        None,
    );
    ctx.gap(
        "combat_ai_pets::strong_type_hp_mul_audit",
        GROUP_AI_GEO,
        None,
        Some("npc.strong_type_max_hp_mul"),
        "Strong-type NPC max HP multiplier remains unsupported in conformance",
        None,
    );
    ctx.gap(
        "combat_ai_pets::pet_cubic_lifecycle",
        GROUP_PETS,
        Some("TON14/L2Solo#344"),
        Some("summon.pet_cubic"),
        "Native pet/cubic lifecycle and summon skill actions missing (TON14/L2Solo#344)",
        None,
    );
    ctx.gap(
        "combat_ai_pets::servitor_lifecycle",
        GROUP_PETS,
        Some("TON14/L2Solo#344"),
        Some("summon.servitor_lifecycle"),
        "Servitor attack mode, soulshot sync, and unsummon lifecycle missing (TON14/L2Solo#344)",
        None,
    );

    let stop = harness.stop_keep_db();
    if !stop.clean || stop.first_error_line.is_some() {
        ctx.fail(
            "combat_ai_pets::clean_shutdown",
            GROUP_COMBAT,
            None,
            None,
            "Server shutdown was not clean after combat oracle",
            Some(format!(
                "exit={:?} err={:?}",
                stop.exit_code, stop.first_error_line
            )),
        );
        ctx.server_log_tail = Some(harness.log_tail());
    }
    harness.shutdown();

    ctx.into_result(
        &[GROUP_COMBAT, GROUP_AI_GEO, GROUP_PETS],
        u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
    )
}
