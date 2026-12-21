//! Party-aware monster-kill EXP/SP distribution and party quest-credit helpers.
//!
//! Mirrors the pre-cutover `NpcDied` reward chain for parties:
//! `rewardParticipants` (living online party members within
//! `PARTY_REWARD_RADIUS` of the corpse) -> `kill_base_rewards` with
//! `rewardLevel = max(participant levels, killer level)` (`MobExperience.rewards`
//! gap factor + `OverhitReward.consume` overhit bonus, consuming the recorded
//! overhit context once at the killer) -> `PartyRewardMath.sharesForLevels`
//! (squared-level weights, party bonus, level cutoff) -> per-member
//! `c4_scale_kill_reward` (round(share * expRate * expMul), round(share * spRate * expMul))
//! -> progression cap, persistence, karma wash on accepted EXP and packets.
//!
//! The shared progression helpers (`take_overhit_input`, `actor_exp_mul`,
//! `apply_karma_wash_after_exp_gain`, `apply_level_up_sequence` and
//! `send_exp_change_actor_refresh`) keep party rewards step-for-step with the
//! solo pipeline; `SystemMessage 361` is sent once to the killer when the
//! overhit bonus is eligible. A killer without eligible party companions
//! delegates to `progression::grant_kill_experience`.

use l2_c4_protocol::game_responses::{encode_console_text, ConsoleParam};
use l2_cold_world_core::rewards::{
    c4_scale_kill_reward, calc_acquired_exp, kill_base_rewards, progression_preset_multiplier,
};
use l2_hot_combat_core::distance_2d;
use l2_hot_world_core::FLAG_ALIVE;
use l2_party_core::{
    shares_for_levels, PARTY_QUEST_MAX_HEIGHT_DIFFERENCE, PARTY_QUEST_RADIUS, PARTY_REWARD_RADIUS,
};
use l2_progression_verified::resolve_exp_progression;

use super::*;

const CONSOLE_EARNED_EXP_AND_SP: i32 = 95;

/// Resolves the player character that owns a lethal hit (direct player attack
/// or a summon's owner), plus its live session connection.
fn resolve_killer(state: &WorldState, attacker_id: u32) -> Option<(u64, i64)> {
    let attacker_char_id = i64::from(attacker_id);
    let owner_char_id = if state.char_to_conn.contains_key(&attacker_char_id) {
        attacker_char_id
    } else {
        state
            .npc_world
            .summons
            .get(&attacker_id)
            .map(|summon| summon.owner_char_id)?
    };
    let conn_id = *state.char_to_conn.get(&owner_char_id)?;
    let session = state.sessions.get(&conn_id)?;
    if session.phase != ConnPhase::InWorld {
        return None;
    }
    session.actor.as_ref()?;
    Some((conn_id, owner_char_id))
}

fn is_alive_in_world(state: &WorldState, char_id: i64) -> bool {
    state
        .hot_world
        .get_entity(char_id as u32)
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0)
}

/// Living online party members within the C4 kill-reward radius of the corpse.
/// `(conn_id, char_id, level)` in party roster order; a solo killer yields only
/// itself when alive and in range.
fn reward_participants(
    state: &WorldState,
    killer_char: i64,
    npc_id: u32,
) -> Vec<(u64, i64, i32)> {
    let candidate_members: Vec<i64> = match state.sim.parties.group_for_char(killer_char) {
        Some((_, group)) if group.roster.len() > 1 => {
            let (scoped, _cc_included, _unchanged) =
                l2_party_core::command_channel::cc_reward_scope(group.roster.members());
            scoped
        }
        _ => vec![killer_char],
    };
    let Some(npc_snap) = state.hot_world.get_entity(npc_id) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(candidate_members.len());
    for member in candidate_members {
        let Some(&conn_id) = state.char_to_conn.get(&member) else {
            continue;
        };
        let Some(session) = state.sessions.get(&conn_id) else {
            continue;
        };
        if session.phase != ConnPhase::InWorld {
            continue;
        }
        let Some(actor) = session.actor.as_ref() else {
            continue;
        };
        if actor.char_id != member {
            continue;
        }
        let Some(snap) = state.hot_world.get_entity(member as u32) else {
            continue;
        };
        if (snap.flags & FLAG_ALIVE) == 0 {
            continue;
        }
        let distance = distance_2d(
            f64::from(snap.x),
            f64::from(snap.y),
            f64::from(npc_snap.x),
            f64::from(npc_snap.y),
        );
        if distance > PARTY_REWARD_RADIUS {
            continue;
        }
        out.push((conn_id, member, actor.level.max(1)));
    }
    out
}

/// Party members (excluding the killer) that should receive quest kill credit:
/// online, in world, alive, within the reward radius and within the C4 party
/// quest height difference (`|z - npc.z| <= 400`).
pub(super) fn party_quest_recipients(
    state: &WorldState,
    killer_char: i64,
    npc_id: u32,
) -> Vec<(u64, i64)> {
    let Some((_, group)) = state.sim.parties.group_for_char(killer_char) else {
        return Vec::new();
    };
    if group.roster.len() < 2 {
        return Vec::new();
    }
    let Some(npc_snap) = state.hot_world.get_entity(npc_id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for &member in group.roster.members() {
        if member == killer_char {
            continue;
        }
        let Some(&conn_id) = state.char_to_conn.get(&member) else {
            continue;
        };
        let Some(session) = state.sessions.get(&conn_id) else {
            continue;
        };
        if session.phase != ConnPhase::InWorld {
            continue;
        }
        let Some(actor) = session.actor.as_ref() else {
            continue;
        };
        if actor.char_id != member {
            continue;
        }
        let Some(snap) = state.hot_world.get_entity(member as u32) else {
            continue;
        };
        if (snap.flags & FLAG_ALIVE) == 0 {
            continue;
        }
        let distance = distance_2d(
            f64::from(snap.x),
            f64::from(snap.y),
            f64::from(npc_snap.x),
            f64::from(npc_snap.y),
        );
        if distance > PARTY_QUEST_RADIUS {
            continue;
        }
        if (f64::from(snap.z) - f64::from(npc_snap.z)).abs()
            > PARTY_QUEST_MAX_HEIGHT_DIFFERENCE
        {
            continue;
        }
        out.push((conn_id, member));
    }
    out
}

/// Grants kill EXP/SP to the killer and its eligible party, or delegates to the
/// solo pipeline for a solo kill.
#[allow(clippy::too_many_arguments)]
pub(super) fn grant_party_kill_experience(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    attacker_id: u32,
    npc_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((killer_conn, killer_char)) = resolve_killer(state, attacker_id) else {
        let _ = super::progression::take_overhit_input(state, attacker_id, npc_id);
        return;
    };
    // A dead killer earns nothing for the whole party (JS `NpcDied` early return).
    // Clear any stale overhit context left on this NPC corpse.
    if !is_alive_in_world(state, killer_char) {
        let _ = super::progression::take_overhit_input(state, attacker_id, npc_id);
        return;
    }
    let Some((npc_level, npc_exp, npc_sp, strong_type_max_hp_mul, attackable)) =
        state.npc_world.npcs.get(&npc_id).map(|npc| {
            (
                npc.template.level,
                npc.template.exp,
                npc.template.sp,
                npc.template.strong_type_max_hp_mul,
                npc.template.is_attackable(),
            )
        })
    else {
        return;
    };
    if !attackable {
        return;
    }
    let participants = reward_participants(state, killer_char, npc_id);
    if participants.is_empty() {
        let _ = super::progression::take_overhit_input(state, attacker_id, npc_id);
        return;
    }
    // Solo kill (no eligible party companions): delegate so the solo pipeline
    // (including overhit/karma hooks) stays the single source of truth.
    if participants.len() == 1 && participants[0].1 == killer_char {
        super::progression::grant_kill_experience(
            world_data,
            store,
            state,
            killer_char as u32,
            npc_id,
            now_ms,
            outbound,
        );
        return;
    }
    let killer_level = f64::from(
        state
            .sessions
            .get(&killer_conn)
            .and_then(|session| session.actor.as_ref().map(|actor| actor.level.max(1)))
            .unwrap_or(1),
    );
    // Consume the overhit context once for the whole party kill; the bonus is
    // applied to the gap-adjusted base EXP before party shares (C4 order).
    let overhit = super::progression::take_overhit_input(state, attacker_id, npc_id);
    let levels: Vec<f64> = participants
        .iter()
        .map(|(_, _, level)| f64::from(*level))
        .collect();
    let reward_level = levels
        .iter()
        .copied()
        .fold(killer_level, f64::max);
    // Strong Type `maxHpMul` scales both template EXP and SP before the gap
    // factor and party shares (`Npc.js` fetchAcquiredExp/fetchRewardSp).
    let base_exp = calc_acquired_exp(npc_level, npc_exp) * strong_type_max_hp_mul;
    let base_sp = npc_sp as f64 * strong_type_max_hp_mul;
    let (adjusted_exp, gap_sp, overhit_outcome) = kill_base_rewards(
        base_exp,
        base_sp,
        reward_level,
        f64::from(npc_level),
        overhit,
    );
    let general = &state.sim.config.general;
    let preset = progression_preset_multiplier(&general.progression_preset);
    let exp_rate = preset * general.exp_rate;
    let sp_rate = preset * general.sp_rate;
    let npc_max_hp = state
        .hot_world
        .get_entity(npc_id)
        .map(|s| f64::from(s.max_hp))
        .unwrap_or(0.0);
    let (rem_exp, rem_sp) = super::progression::award_pet_damage_shares(
        world_data,
        store,
        state,
        npc_id,
        npc_max_hp,
        npc_level,
        adjusted_exp,
        gap_sp,
        exp_rate,
        sp_rate,
        now_ms,
        outbound,
    );
    let shares = shares_for_levels(&levels, rem_exp, rem_sp);
    if shares.is_empty() {
        return;
    }
    // `SystemMessage 361` (overhit bonus) is sent once to the killer only.
    if overhit_outcome.eligible {
        let overhit_pkt = encode_console_text(super::death::SYSTEM_MESSAGE_OVERHIT, &[]);
        queue_send(&mut state.sessions, killer_conn, &overhit_pkt, outbound);
    }
    let cap = state.sim.config.effective_max_level().max(1);
    let thresholds = &world_data.static_world.experience().levels;

    for share in shares {
        let Some(&(member_conn, member_char, _member_level)) = participants.get(share.index) else {
            continue;
        };
        let Some(ch_before) =
            super::progression::load_actor_record_for_refresh(store, state, member_conn, member_char)
        else {
            continue;
        };
        let exp_mul =
            super::progression::actor_exp_mul(world_data, state, member_conn, &ch_before, now_ms);
        let (share_exp, share_sp) = super::progression::apply_owner_pet_share_for_member(
            world_data,
            store,
            state,
            member_char,
            npc_level,
            share.exp as f64,
            share.sp as f64,
            exp_rate,
            sp_rate,
            exp_mul,
            now_ms,
            outbound,
        );
        let (granted_exp, granted_sp) =
            c4_scale_kill_reward(share_exp, share_sp, exp_rate, sp_rate, exp_mul);
        let progression = resolve_exp_progression(
            ch_before.exp.max(0) as u64,
            granted_exp.max(0) as u64,
            ch_before.level.max(1) as u32,
            cap,
            thresholds,
        );
        let total_exp = ch_before
            .exp
            .max(0)
            .max(i64::try_from(progression.total_exp).unwrap_or(i64::MAX));
        let total_sp = ch_before.sp.saturating_add(granted_sp);
        let new_level = ch_before
            .level
            .max(i32::try_from(progression.level).unwrap_or(ch_before.level));
        let level_up = new_level > ch_before.level;
        {
            let Ok(mut st) = store.lock() else {
                continue;
            };
            if st
                .record_experience(member_char, new_level, total_exp, total_sp, true)
                .is_err()
            {
                continue;
            }
        }
        let accepted_exp = total_exp.saturating_sub(ch_before.exp.max(0));
        let earned_pkt = encode_console_text(
            CONSOLE_EARNED_EXP_AND_SP,
            &[
                ConsoleParam::Int {
                    kind: 1,
                    value: bounded_i64_to_i32(accepted_exp),
                },
                ConsoleParam::Int {
                    kind: 1,
                    value: bounded_i64_to_i32(granted_sp),
                },
            ],
        );
        queue_send(&mut state.sessions, member_conn, &earned_pkt, outbound);
        let _ = super::progression::apply_karma_wash_after_exp_gain(
            world_data,
            store,
            state,
            member_conn,
            &ch_before,
            accepted_exp,
            outbound,
        );

        if level_up {
            let _ = super::progression::apply_level_up_sequence(
                world_data,
                store,
                state,
                member_conn,
                member_char,
                ch_before.class_id,
                new_level,
                outbound,
            );
            continue;
        }

        // Non-level-up kill: 95 -> karma wash -> UserInfo + full StatusUpdate,
        // matching the solo pipeline.
        super::progression::send_exp_change_actor_refresh(
            world_data,
            store,
            state,
            member_conn,
            member_char,
            now_ms,
            outbound,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_loader::{
        NpcSpawnArea, NpcSpawnCoord, NpcSpawnDef, NpcTemplate, NpcTerritoryBound, SpawnPeriod,
    };
    use crate::persistence::{NewCharacterSpec, WorldStore};
    use l2_c4_protocol::unframe_body;
    use l2_cold_world_core::rewards::OverhitInput;
    use l2_hot_combat_core::EffectKind;
    use l2_hot_world_core::{
        EntitySpec, HotWorldEngine, DEFAULT_SPATIAL_CELL_SIZE, FLAG_REAL_PLAYER,
    };
    use l2_spatial_core::SpatialGrid2D;
    use std::collections::{BTreeSet, HashMap, HashSet};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{SystemTime, UNIX_EPOCH};

    static FIXTURE_SEQ: AtomicU64 = AtomicU64::new(1);

    const TEST_MOB_SELF_ID: u32 = 12000;
    const MOB_X: i32 = -71300;
    const MOB_Y: i32 = 258271;
    const MOB_Z: i32 = -3104;
    const MOB_LEVEL: i32 = 1;
    /// `calcAcquiredExp(1, 29)` for a level-1 monster, matching the Gremlin
    /// template used by the live smoke.
    const MOB_BASE_EXP: f64 = 29.0;
    const MOB_BASE_SP: i64 = 2;

    struct PartyFixture {
        world_data: Arc<LoadedWorldData>,
        store: Arc<Mutex<WorldStore>>,
        state: WorldState,
        mob_id: u32,
        chars: Vec<i64>,
        db_dir: PathBuf,
    }

    impl Drop for PartyFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.db_dir);
        }
    }

    fn test_mob(level: i32, exp: f64, sp: i64) -> NpcTemplate {
        NpcTemplate {
            self_id: TEST_MOB_SELF_ID,
            display_id: None,
            kind: "Monster".to_string(),
            name: "PartyTestMob".to_string(),
            title: String::new(),
            level,
            hostile: true,
            raid_boss: false,
            base_str: 40,
            base_dex: 30,
            base_con: 43,
            base_int: 21,
            base_wit: 20,
            base_men: 10,
            p_atk: 9.0,
            p_atk_rnd: 30.0,
            p_def: 39.0,
            m_atk: 3.0,
            m_def: 32.0,
            accur: 4.75,
            evasion: 0.0,
            crit: 40.0,
            atk_spd: 278,
            cast_spd: 253,
            atk_radius: 40,
            walk_spd: 22,
            run_spd: 55,
            max_hp: 100.0,
            max_mp: 44.0,
            rev_hp: 3.16,
            rev_mp: 0.91,
            corpse_time_ms: 1000,
            radius: 10.0,
            size: 15.0,
            weapon: 0,
            shield: 0,
            armor: 0,
            reuse_time: 0,
            exp,
            sp,
            strong_type_max_hp_mul: 1.0,
            strong_type_skill_ids: Vec::new(),
            race: String::new(),
            undead: false,
            passive_damage_modifiers: Default::default(),
        }
    }

    fn spawn_area() -> NpcSpawnArea {
        NpcSpawnArea {
            self_id: "party_rewards_test_mob".to_string(),
            bounds: vec![NpcTerritoryBound {
                loc_x: MOB_X,
                loc_y: MOB_Y,
                min_z: MOB_Z,
                max_z: MOB_Z,
            }],
            spawns: vec![NpcSpawnDef {
                self_id: TEST_MOB_SELF_ID,
                name: "PartyTestMob".to_string(),
                coords: vec![NpcSpawnCoord {
                    loc_x: MOB_X,
                    loc_y: MOB_Y,
                    loc_z: MOB_Z,
                    head: 0,
                }],
                total: 1,
                respawn_sec: 1,
                bias_sec: 0,
                period: SpawnPeriod::Always,
            }],
        }
    }

    /// Builds a world with one level-1 `PartyTestMob` (29 EXP / 2 SP), one
    /// in-world character per entry in `member_levels` (leader first) and a
    /// registered party containing all of them.
    fn fixture(member_levels: &[i32], exp_seeds: &[i64], max_level: u32) -> PartyFixture {
        fixture_with_mob(member_levels, exp_seeds, max_level, MOB_LEVEL, MOB_BASE_EXP, MOB_BASE_SP)
    }

    fn fixture_with_mob(
        member_levels: &[i32],
        exp_seeds: &[i64],
        max_level: u32,
        mob_level: i32,
        mob_exp: f64,
        mob_sp: i64,
    ) -> PartyFixture {
        assert_eq!(member_levels.len(), exp_seeds.len());
        assert!(!member_levels.is_empty() && member_levels.len() <= 4);
        let mut world_data = LoadedWorldData::minimal_builtin();
        world_data.add_test_npc(test_mob(mob_level, mob_exp, mob_sp), spawn_area());
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut npc_world = NpcWorld::new(7);
        let spawned = spawn_initial_npcs(&world_data, &mut npc_world, &mut hot_world, &mut aoi_grid);
        assert_eq!(spawned, 1);
        let mob_id = npc_world
            .npcs
            .values()
            .find(|npc| npc.template.self_id == TEST_MOB_SELF_ID)
            .unwrap()
            .id;
        let world_data = Arc::new(world_data);

        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let seq = FIXTURE_SEQ.fetch_add(1, Ordering::Relaxed);
        let db_dir = std::env::temp_dir().join(format!(
            "l2_party_rewards_{}_{}_{nanos}",
            std::process::id(),
            seq
        ));
        std::fs::create_dir_all(&db_dir).unwrap();
        let (mut store, _) = WorldStore::open(&db_dir.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));

        let names = ["PartyAlpha", "PartyBeta", "PartyGamma", "PartyDelta"];
        let mut chars = Vec::with_capacity(member_levels.len());
        let mut sessions = HashMap::new();
        let mut char_to_conn = HashMap::new();
        for (idx, &level) in member_levels.iter().enumerate() {
            let account = format!("headless_{}", idx + 1);
            store.ensure_account(&account, "test").unwrap();
            let created = store
                .create_character(NewCharacterSpec {
                    username: account,
                    name: names[idx].to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level,
                    hp: 200.0,
                    max_hp: 200.0,
                    mp: 80.0,
                    max_mp: 80.0,
                    cp: 50.0,
                    max_cp: 50.0,
                    loc_x: MOB_X,
                    loc_y: MOB_Y,
                    loc_z: MOB_Z,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap();
            let char_id = created.id;
            if exp_seeds[idx] > 0 {
                store
                    .record_experience(char_id, level, exp_seeds[idx], 0, true)
                    .unwrap();
            }
            let ch = store.character_by_id(char_id).unwrap();
            let (_, view) = build_user_info_and_view(&ch, world_data.as_ref(), 0);
            let conn_id = (idx as u64) + 1;
            hot_world
                .upsert_entity(EntitySpec {
                    entity_id: char_id as u32,
                    flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                    hp: 200.0,
                    max_hp: 200.0,
                    mp: 80.0,
                    max_mp: 80.0,
                    cp: 50.0,
                    max_cp: 50.0,
                    hp_regen: 2.0,
                    mp_regen: 1.0,
                    cp_regen: 1.0,
                    x: MOB_X as f32,
                    y: MOB_Y as f32,
                    z: MOB_Z as f32,
                    move_speed: view.run_speed as f32,
                    aggro_radius: 0.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                })
                .unwrap();
            aoi_grid.upsert(char_id as u32, f64::from(MOB_X), f64::from(MOB_Y));
            let mut session = ConnSession::new([0u8; 8]);
            session.phase = ConnPhase::InWorld;
            session.actor = Some(view);
            sessions.insert(conn_id, session);
            char_to_conn.insert(char_id, conn_id);
            chars.push(char_id);
        }
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid,
            npc_world,
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        state.sim.config.general.max_level = max_level;
        let member_names: Vec<(i64, &str)> = chars
            .iter()
            .enumerate()
            .map(|(i, &char_id)| (char_id, names[i]))
            .collect();
        state
            .sim
            .parties
            .insert_test_party(chars[0], 0, &member_names);
        PartyFixture {
            world_data,
            store,
            state,
            mob_id,
            chars,
            db_dir,
        }
    }

    fn exp_state(store: &Arc<Mutex<WorldStore>>, char_id: i64) -> (i32, i64, i64) {
        let st = store.lock().unwrap();
        let ch = st.character_by_id(char_id).unwrap();
        (ch.level, ch.exp, ch.sp)
    }

    fn set_mob_strong_type_max_hp_mul(f: &mut PartyFixture, mul: f64) {
        let mut template = (*f.state.npc_world.npcs.get(&f.mob_id).unwrap().template).clone();
        template.strong_type_max_hp_mul = mul;
        f.state.npc_world.npcs.get_mut(&f.mob_id).unwrap().template = Arc::new(template);
    }

    fn opcodes_for(out: &[OutboundCmd], conn: u64) -> Vec<u8> {
        out.iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(c, frame) if *c == conn => {
                    unframe_body(frame).ok().and_then(|b| b.first().copied())
                }
                _ => None,
            })
            .collect()
    }

    fn console_texts_for(out: &[OutboundCmd], conn: u64) -> Vec<(i32, Vec<(i32, i32)>)> {
        out.iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(c, frame) if *c == conn => {
                    let body = unframe_body(frame).ok()?;
                    if body.first().copied() != Some(0x64) || body.len() < 9 {
                        return None;
                    }
                    let text_id = i32::from_le_bytes(body[1..5].try_into().ok()?);
                    let count = i32::from_le_bytes(body[5..9].try_into().ok()?);
                    let mut params = Vec::new();
                    let mut off = 9;
                    for _ in 0..count.max(0) {
                        if off + 8 > body.len() {
                            break;
                        }
                        let kind = i32::from_le_bytes(body[off..off + 4].try_into().ok()?);
                        let value = i32::from_le_bytes(body[off + 4..off + 8].try_into().ok()?);
                        params.push((kind, value));
                        off += 8;
                    }
                    Some((text_id, params))
                }
                _ => None,
            })
            .collect()
    }

    type ConsoleParams = Vec<(i32, i32)>;
    type EarnedMessage = (u64, i32, ConsoleParams);

    /// `(conn, text_id, params)` for every `ConsoleText 95` (earned EXP/SP).
    fn earned_messages(out: &[OutboundCmd]) -> Vec<EarnedMessage> {
        let conns: BTreeSet<u64> = out
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(c, _) => Some(*c),
                _ => None,
            })
            .collect();
        let mut result = Vec::new();
        for conn in conns {
            for (text_id, params) in console_texts_for(out, conn) {
                if text_id == 95 {
                    result.push((conn, text_id, params));
                }
            }
        }
        result
    }

    fn add_exp_mul_effect(state: &mut WorldState, conn_id: u64, mul: f64) {
        let session = state.sessions.get_mut(&conn_id).expect("session");
        session.effects.push(ActiveEffect {
            key: "test_exp_mul".to_string(),
            id: 9_999,
            level: 1,
            name: "Test EXP Boost".to_string(),
            kind: EffectKind::Buff,
            category: "buff".to_string(),
            stack_family: None,
            stack_order: 0.0,
            dispellable: true,
            toggle: false,
            stats: vec![("expMul".to_string(), mul)],
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            expires_at_ms: None,
            sequence: 1,
        });
    }

    #[test]
    fn party_kill_applies_three_member_bonus_for_non_leader_killer() {
        let mut f = fixture(&[1, 1, 1], &[0, 0, 0], crate::config::C4_MAX_LEVEL);
        let now = f.state.wall_clock.now_ms();
        let mut out = Vec::new();
        // Member B (conn 2) lands the kill; A is the leader, C is a third member.
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[1] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        // C4 v2.1: 29 EXP / 2 SP with 3 equal level-1 members (bonus 1.39):
        // floor(29*1.39/3)=13 EXP each; floor(2*1.39/3)=0 SP with remainder 2
        // assigned to index 0 (default roll 0).
        let expected = [(1, 13, 2), (1, 13, 0), (1, 13, 0)];
        for (&char_id, &exp) in f.chars.iter().zip(expected.iter()) {
            assert_eq!(exp_state(&f.store, char_id), exp, "char {char_id}");
        }
        let earned = earned_messages(&out);
        assert_eq!(earned.len(), 3, "one ConsoleText 95 per member: {earned:?}");
        assert!(earned.contains(&(1, 95, vec![(1, 13), (1, 2)])));
        assert!(earned.contains(&(2, 95, vec![(1, 13), (1, 0)])));
        assert!(earned.contains(&(3, 95, vec![(1, 13), (1, 0)])));
        for conn in [1u64, 2, 3] {
            let ops = opcodes_for(&out, conn);
            assert!(ops.contains(&0x04), "conn {conn} UserInfo: {ops:?}");
            assert!(ops.contains(&0x0e), "conn {conn} StatusUpdate: {ops:?}");
            assert!(!ops.contains(&0x2d), "no level-up SocialAction: {ops:?}");
        }
    }

    #[test]
    fn party_kill_excludes_dead_and_offline_members() {
        // Dead member C: excluded, bonus drops to 1.3 -> 19 EXP / 1 SP for A and B.
        let mut f = fixture(&[1, 1, 1], &[0, 0, 0], crate::config::C4_MAX_LEVEL);
        let now = f.state.wall_clock.now_ms();
        assert!(f
            .state
            .hot_world
            .set_flags(f.chars[2] as u32, FLAG_REAL_PLAYER));
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[1] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        assert_eq!(exp_state(&f.store, f.chars[0]), (1, 18, 1));
        assert_eq!(exp_state(&f.store, f.chars[1]), (1, 18, 1));
        assert_eq!(exp_state(&f.store, f.chars[2]), (1, 0, 0), "dead member earns nothing");
        let earned = earned_messages(&out);
        assert_eq!(earned.len(), 2, "only the two living members: {earned:?}");
        assert!(earned.iter().all(|(conn, text, params)| {
            *text == 95 && params.as_slice() == [(1, 18), (1, 1)] && (*conn == 1 || *conn == 2)
        }));

        // Offline/stale member C: excluded the same way.
        let mut f2 = fixture(&[1, 1, 1], &[0, 0, 0], crate::config::C4_MAX_LEVEL);
        let now2 = f2.state.wall_clock.now_ms();
        let c_conn = *f2.state.char_to_conn.get(&f2.chars[2]).unwrap();
        f2.state.char_to_conn.remove(&f2.chars[2]);
        f2.state.sessions.remove(&c_conn);
        let mut out2 = Vec::new();
        grant_party_kill_experience(
            &f2.world_data,
            &f2.store,
            &mut f2.state,
            f2.chars[1] as u32,
            f2.mob_id,
            now2,
            &mut out2,
        );
        assert_eq!(exp_state(&f2.store, f2.chars[0]), (1, 18, 1));
        assert_eq!(exp_state(&f2.store, f2.chars[1]), (1, 18, 1));
        assert_eq!(exp_state(&f2.store, f2.chars[2]), (1, 0, 0), "offline member earns nothing");
        assert_eq!(earned_messages(&out2).len(), 2);
    }

    #[test]
    fn party_kill_cutoff_only_eligible_member_receives_share() {
        // rewardLevel = 20 against a level-1 mob: gap (5/6)^14 ->
        // round(29*(5/6)^14)=2 EXP, round(2*(5/6)^14)=0 SP. Only the level-20
        // member passes the squared-level cutoff; the level-1 killer earns nothing.
        let mut f = fixture(&[20, 1], &[0, 0], crate::config::C4_MAX_LEVEL);
        let now = f.state.wall_clock.now_ms();
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[1] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        // C4 v2.1: [20, 1] has gap 19 (< 20), so both share (bonus 1.3).
        // Member 0 (weight 400/401) gets floor(2*1.3*400/401)=2 EXP; member 1 gets 0.
        assert_eq!(exp_state(&f.store, f.chars[0]), (20, 2, 0));
        assert_eq!(exp_state(&f.store, f.chars[1]), (1, 0, 0));
        let earned = earned_messages(&out);
        assert_eq!(earned.len(), 2, "{earned:?}");
        assert!(earned.contains(&(1, 95, vec![(1, 2), (1, 0)])));
        assert!(earned.contains(&(2, 95, vec![(1, 0), (1, 0)])));
    }

    #[test]
    fn party_kill_applies_member_exp_mul_and_level_cap() {
        // expMul 1.5 on member B: share 13 -> round(13*1.5)=20; others keep 13.
        let mut f = fixture(&[1, 1, 1], &[0, 0, 0], crate::config::C4_MAX_LEVEL);
        let now = f.state.wall_clock.now_ms();
        add_exp_mul_effect(&mut f.state, 2, 1.5);
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[1] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        assert_eq!(exp_state(&f.store, f.chars[0]), (1, 13, 2));
        assert_eq!(exp_state(&f.store, f.chars[1]), (1, 20, 0), "expMul 1.5: round(13*1.5)=20");
        assert_eq!(exp_state(&f.store, f.chars[2]), (1, 13, 0));
        let earned = earned_messages(&out);
        assert!(earned.contains(&(2, 95, vec![(1, 20), (1, 0)])), "{earned:?}");
        assert!(earned.contains(&(1, 95, vec![(1, 13), (1, 2)])), "{earned:?}");

        // Cap 1: max allowed EXP for level 1 is thresholds[1]-1 = 67. A starts at
        // 60 EXP and can accept only 7 of its 13 share (still level 1); the
        // other members receive their full 13.
        let mut f2 = fixture(&[1, 1, 1], &[60, 0, 0], 1);
        let now2 = f2.state.wall_clock.now_ms();
        let mut out2 = Vec::new();
        grant_party_kill_experience(
            &f2.world_data,
            &f2.store,
            &mut f2.state,
            f2.chars[1] as u32,
            f2.mob_id,
            now2,
            &mut out2,
        );
        assert_eq!(exp_state(&f2.store, f2.chars[0]), (1, 67, 2), "accepted EXP clamps to 67");
        assert_eq!(exp_state(&f2.store, f2.chars[1]), (1, 13, 0));
        assert_eq!(exp_state(&f2.store, f2.chars[2]), (1, 13, 0));
        let earned2 = earned_messages(&out2);
        assert!(
            earned2.contains(&(1, 95, vec![(1, 7), (1, 2)])),
            "capped member reports accepted EXP 7: {earned2:?}"
        );
        assert!(earned2.contains(&(2, 95, vec![(1, 13), (1, 0)])), "{earned2:?}");
    }

    #[test]
    fn party_kill_level_up_member_receives_full_level_up_sequence() {
        // Two level-1 members: bonus 1.3 -> 19 EXP / 1 SP each. Member A starts
        // at 50 EXP, so 50+19=69 reaches level 2 (threshold 68).
        let mut f = fixture(&[1, 1], &[50, 0], crate::config::C4_MAX_LEVEL);
        let now = f.state.wall_clock.now_ms();
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[1] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        assert_eq!(exp_state(&f.store, f.chars[0]), (2, 68, 1), "A levels up and keeps 1 SP");
        assert_eq!(exp_state(&f.store, f.chars[1]), (1, 18, 1), "killer stays level 1");
        let a_ops = opcodes_for(&out, 1);
        assert!(a_ops.contains(&0x2d), "A gets SocialAction level-up: {a_ops:?}");
        assert!(a_ops.contains(&0x04), "A gets UserInfo: {a_ops:?}");
        assert!(a_ops.contains(&0x0e), "A gets full StatusUpdate: {a_ops:?}");
        let a_texts = console_texts_for(&out, 1);
        assert!(
            a_texts.iter().any(|(id, params)| *id == 95 && params.as_slice() == [(1, 18), (1, 1)]),
            "A ConsoleText 95: {a_texts:?}"
        );
        assert!(
            a_texts.iter().any(|(id, params)| *id == 96 && params.is_empty()),
            "A ConsoleText 96: {a_texts:?}"
        );
        let killer_ops = opcodes_for(&out, 2);
        assert!(!killer_ops.contains(&0x2d), "killer does not level up: {killer_ops:?}");
    }

    #[test]
    fn party_kill_overhit_bonus_applies_before_shares_and_notifies_killer_once() {
        // 29 base EXP and overhit ratio min(0.25, 100/100)=0.25 -> bonus
        // round(29*0.25)=7 -> adjusted 36; 3-member share = round(36*1.39/3)
        // = 17 EXP / 1 SP.
        let mut f = fixture(&[1, 1, 1], &[0, 0, 0], crate::config::C4_MAX_LEVEL);
        let now = f.state.wall_clock.now_ms();
        f.state.npc_world.overhit_context.insert(
            f.mob_id,
            (
                f.chars[1] as u32,
                OverhitInput {
                    eligible: true,
                    overhit_damage: 100.0,
                    target_max_hp: 100.0,
                },
            ),
        );
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[1] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        let expected_oh = [(1, 16, 2), (1, 16, 0), (1, 16, 0)];
        for (&char_id, &exp) in f.chars.iter().zip(expected_oh.iter()) {
            assert_eq!(exp_state(&f.store, char_id), exp, "char {char_id}");
        }
        assert!(f.state.npc_world.overhit_context.is_empty(), "overhit context consumed");
        let killer_texts = console_texts_for(&out, 2);
        assert_eq!(
            killer_texts.iter().filter(|(id, _)| *id == 361).count(),
            1,
            "killer gets SystemMessage 361 once: {killer_texts:?}"
        );
        for conn in [1u64, 3] {
            assert!(
                !console_texts_for(&out, conn).iter().any(|(id, _)| *id == 361),
                "conn {conn} must not get 361"
            );
        }
        let earned = earned_messages(&out);
        assert_eq!(earned.len(), 3, "{earned:?}");
        assert!(earned.contains(&(1, 95, vec![(1, 16), (1, 2)])), "{earned:?}");
        assert!(earned.contains(&(2, 95, vec![(1, 16), (1, 0)])), "{earned:?}");
        assert!(earned.contains(&(3, 95, vec![(1, 16), (1, 0)])), "{earned:?}");

        // Ineligible overhit context: no bonus and no 361 (normal 13/2,0,0 shares).
        let mut f2 = fixture(&[1, 1, 1], &[0, 0, 0], crate::config::C4_MAX_LEVEL);
        let now2 = f2.state.wall_clock.now_ms();
        f2.state.npc_world.overhit_context.insert(
            f2.mob_id,
            (
                f2.chars[1] as u32,
                OverhitInput {
                    eligible: false,
                    overhit_damage: 100.0,
                    target_max_hp: 100.0,
                },
            ),
        );
        let mut out2 = Vec::new();
        grant_party_kill_experience(
            &f2.world_data,
            &f2.store,
            &mut f2.state,
            f2.chars[1] as u32,
            f2.mob_id,
            now2,
            &mut out2,
        );
        let expected_in = [(1, 13, 2), (1, 13, 0), (1, 13, 0)];
        for (&char_id, &exp) in f2.chars.iter().zip(expected_in.iter()) {
            assert_eq!(exp_state(&f2.store, char_id), exp, "char {char_id}");
        }
        assert!(!console_texts_for(&out2, 2).iter().any(|(id, _)| *id == 361));
    }

    #[test]
    fn party_kill_washes_karma_per_member_from_accepted_exp() {
        // Level-20 members vs a level-20 mob with template EXP 1.0: acquired base
        // = 20^2 * 1.0 = 400; 2-member bonus 1.3 -> 260 EXP / 1 SP each. Karma
        // wash = floor(260/260) = 1 per member.
        let mut f = fixture_with_mob(&[20, 20], &[0, 0], crate::config::C4_MAX_LEVEL, 20, 1.0, 1);
        {
            let mut st = f.store.lock().unwrap();
            st.update_character_pvp_pk_karma(f.chars[0], 0, 0, 5).unwrap();
            st.update_character_pvp_pk_karma(f.chars[1], 0, 0, 3).unwrap();
        }
        let now = f.state.wall_clock.now_ms();
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[1] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        {
            let st = f.store.lock().unwrap();
            let a = st.character_by_id(f.chars[0]).unwrap();
            let b = st.character_by_id(f.chars[1]).unwrap();
            assert_eq!(a.level, 20);
            assert_eq!(a.exp, 260, "A accepted its full 260 share");
            assert_eq!(a.sp, 1);
            assert_eq!(a.karma, 4, "A washed 1 karma from 260 accepted EXP");
            assert_eq!(b.level, 20);
            assert_eq!(b.exp, 260, "B accepted its full 260 share");
            assert_eq!(b.sp, 0);
            assert_eq!(b.karma, 2, "B washed 1 karma from 260 accepted EXP");
        }
        let earned = earned_messages(&out);
        assert_eq!(earned.len(), 2, "{earned:?}");
        assert!(earned.contains(&(1, 95, vec![(1, 260), (1, 1)])), "{earned:?}");
        assert!(earned.contains(&(2, 95, vec![(1, 260), (1, 0)])), "{earned:?}");
    }

    #[test]
    fn party_kill_applies_strong_type_max_hp_mul_before_gap_and_shares() {
        // Level-7 members vs level-1 PartyTestMob (29 EXP / 2 SP): gap factor
        // (5/6)^(7-1-5) = 5/6. Strong Type 2.0 doubles the template base first:
        // EXP 58 * 5/6 = 48.333... -> bonus 1.3 / 2 shares -> round(31.416) = 31
        // SP   4 * 5/6 = 3.333... -> bonus 1.3 / 2 shares -> round(2.166) = 2
        let mut f = fixture(&[7, 7], &[0, 0], crate::config::C4_MAX_LEVEL);
        set_mob_strong_type_max_hp_mul(&mut f, 2.0);
        let now = f.state.wall_clock.now_ms();
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[1] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        for &char_id in &f.chars {
            assert_eq!(exp_state(&f.store, char_id), (7, 31, 2), "strong char {char_id}");
        }
        let earned = earned_messages(&out);
        assert_eq!(earned.len(), 2, "{earned:?}");
        assert!(
            earned
                .iter()
                .all(|(_, text, params)| *text == 95 && params.as_slice() == [(1, 31), (1, 2)]),
            "{earned:?}"
        );

        // Negative control: identical party/mob without Strong Type keeps the
        // unscaled base: EXP 29 * 5/6 -> round(15.708) = 16, SP 2 * 5/6 -> 1.
        let mut f2 = fixture(&[7, 7], &[0, 0], crate::config::C4_MAX_LEVEL);
        let now2 = f2.state.wall_clock.now_ms();
        let mut out2 = Vec::new();
        grant_party_kill_experience(
            &f2.world_data,
            &f2.store,
            &mut f2.state,
            f2.chars[1] as u32,
            f2.mob_id,
            now2,
            &mut out2,
        );
        for &char_id in &f2.chars {
            assert_eq!(exp_state(&f2.store, char_id), (7, 15, 1), "normal char {char_id}");
        }
        let earned2 = earned_messages(&out2);
        assert!(
            earned2
                .iter()
                .all(|(_, text, params)| *text == 95 && params.as_slice() == [(1, 15), (1, 1)]),
            "{earned2:?}"
        );
    }

    fn attach_test_summon(state: &mut WorldState, owner_char_id: i64, skill_id: u32, dead: bool) {
        let summon_id = state.npc_world.allocate_id();
        let tmpl = Arc::new(test_mob(1, 0.0, 0));
        let npc_flags = if dead {
            l2_hot_world_core::FLAG_NPC
        } else {
            FLAG_ALIVE | l2_hot_world_core::FLAG_NPC
        };
        state.npc_world.npcs.insert(
            summon_id,
            NpcInstance {
                id: summon_id,
                template: tmpl,
                blueprint: None,
                head: 0,
                dead,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        state.npc_world.summons.insert(
            summon_id,
            super::super::summon::SummonState::new_servitor(
                owner_char_id,
                skill_id,
                super::super::summon::SummonControlMode::Follow,
                true,
                60_000,
                60_000,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
            ),
        );
        state
            .npc_world
            .owner_to_summon
            .insert(owner_char_id, summon_id);
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: summon_id,
                flags: npc_flags,
                hp: if dead { 0.0 } else { 100.0 },
                max_hp: 100.0,
                mp: 0.0,
                max_mp: 0.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
    }

    #[test]
    fn servitor_exp_penalty_reduces_exp_without_affecting_sp() {
        // Solo kill: base 29 EXP / 2 SP.
        // 1) No servitor (control): full 29 EXP / 2 SP.
        let mut f0 = fixture(&[1], &[0], crate::config::C4_MAX_LEVEL);
        let now = f0.state.wall_clock.now_ms();
        let mut out = Vec::new();
        super::super::progression::grant_kill_experience(
            &f0.world_data,
            &f0.store,
            &mut f0.state,
            f0.chars[0] as u32,
            f0.mob_id,
            now,
            &mut out,
        );
        assert_eq!(exp_state(&f0.store, f0.chars[0]), (1, 29, 2));

        // 2) 30% servitor (skill 1111): round(29 * 0.70) = round(20.3) = 20 EXP, SP stays 2.
        let mut f30 = fixture(&[1], &[0], crate::config::C4_MAX_LEVEL);
        attach_test_summon(&mut f30.state, f30.chars[0], 1111, false);
        let mut out = Vec::new();
        super::super::progression::grant_kill_experience(
            &f30.world_data,
            &f30.store,
            &mut f30.state,
            f30.chars[0] as u32,
            f30.mob_id,
            now,
            &mut out,
        );
        assert_eq!(exp_state(&f30.store, f30.chars[0]), (1, 20, 2));

        // 3) 90% servitor (skill 1225): round(29 * 0.10) = round(2.9) = 3 EXP, SP stays 2.
        let mut f90 = fixture(&[1], &[0], crate::config::C4_MAX_LEVEL);
        attach_test_summon(&mut f90.state, f90.chars[0], 1225, false);
        let mut out = Vec::new();
        super::super::progression::grant_kill_experience(
            &f90.world_data,
            &f90.store,
            &mut f90.state,
            f90.chars[0] as u32,
            f90.mob_id,
            now,
            &mut out,
        );
        assert_eq!(exp_state(&f90.store, f90.chars[0]), (1, 3, 2));

        // 4) Dead servitor (negative control): zero penalty, full 29 EXP / 2 SP.
        let mut fd = fixture(&[1], &[0], crate::config::C4_MAX_LEVEL);
        attach_test_summon(&mut fd.state, fd.chars[0], 1225, true);
        let mut out = Vec::new();
        super::super::progression::grant_kill_experience(
            &fd.world_data,
            &fd.store,
            &mut fd.state,
            fd.chars[0] as u32,
            fd.mob_id,
            now,
            &mut out,
        );
        assert_eq!(exp_state(&fd.store, fd.chars[0]), (1, 29, 2));

        // 5) Party kill: 3 equal level-1 members (13 EXP each; SP 2, 0, 0).
        // Member 0: no servitor -> 13 EXP / 2 SP.
        // Member 1: 30% servitor (1111) -> round(13 * 0.70) = 9 EXP / 0 SP.
        // Member 2: 90% servitor (1225) -> round(13 * 0.10) = 1 EXP / 0 SP.
        let mut fp = fixture(&[1, 1, 1], &[0, 0, 0], crate::config::C4_MAX_LEVEL);
        attach_test_summon(&mut fp.state, fp.chars[1], 1111, false);
        attach_test_summon(&mut fp.state, fp.chars[2], 1225, false);
        let mut out = Vec::new();
        grant_party_kill_experience(
            &fp.world_data,
            &fp.store,
            &mut fp.state,
            fp.chars[0] as u32,
            fp.mob_id,
            now,
            &mut out,
        );
        assert_eq!(exp_state(&fp.store, fp.chars[0]), (1, 13, 2));
        assert_eq!(exp_state(&fp.store, fp.chars[1]), (1, 9, 0));
        assert_eq!(exp_state(&fp.store, fp.chars[2]), (1, 1, 0));
    }

    #[test]
    fn party_kill_clears_stale_overhit_context_on_dead_killer_and_empty_party() {
        // 1) Dead killer: grants nothing AND clears stale overhit_context.
        let mut f_dead = fixture(&[1, 1], &[0, 0], crate::config::C4_MAX_LEVEL);
        let now = f_dead.state.wall_clock.now_ms();
        f_dead.state.npc_world.overhit_context.insert(
            f_dead.mob_id,
            (
                f_dead.chars[0] as u32,
                OverhitInput {
                    eligible: true,
                    overhit_damage: 100.0,
                    target_max_hp: 100.0,
                },
            ),
        );
        let snap = f_dead.state.hot_world.get_entity(f_dead.chars[0] as u32).unwrap();
        let _ = f_dead
            .state
            .hot_world
            .set_flags(f_dead.chars[0] as u32, snap.flags & !l2_hot_world_core::FLAG_ALIVE);
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f_dead.world_data,
            &f_dead.store,
            &mut f_dead.state,
            f_dead.chars[0] as u32,
            f_dead.mob_id,
            now,
            &mut out,
        );
        assert!(
            f_dead.state.npc_world.overhit_context.is_empty(),
            "dead killer must clear stale overhit_context"
        );
        assert_eq!(exp_state(&f_dead.store, f_dead.chars[0]), (1, 0, 0));

        // 2) Empty eligible participant set (killer far out of party range):
        //    grants nothing AND clears stale overhit_context.
        let mut f_empty = fixture(&[1, 1], &[0, 0], crate::config::C4_MAX_LEVEL);
        let now2 = f_empty.state.wall_clock.now_ms();
        f_empty.state.npc_world.overhit_context.insert(
            f_empty.mob_id,
            (
                f_empty.chars[0] as u32,
                OverhitInput {
                    eligible: true,
                    overhit_damage: 100.0,
                    target_max_hp: 100.0,
                },
            ),
        );
        // Move both members far outside reward range.
        for &cid in &f_empty.chars {
            f_empty.state.hot_world.set_position(cid as u32, 9000.0, 9000.0, 0.0);
        }
        let mut out2 = Vec::new();
        grant_party_kill_experience(
            &f_empty.world_data,
            &f_empty.store,
            &mut f_empty.state,
            f_empty.chars[0] as u32,
            f_empty.mob_id,
            now2,
            &mut out2,
        );
        assert!(
            f_empty.state.npc_world.overhit_context.is_empty(),
            "empty participant list must clear stale overhit_context"
        );

        // 3) Positive control: living killer in range consumes overhit_context and grants bonus.
        let mut f_ok = fixture(&[1, 1], &[0, 0], crate::config::C4_MAX_LEVEL);
        let now3 = f_ok.state.wall_clock.now_ms();
        f_ok.state.npc_world.overhit_context.insert(
            f_ok.mob_id,
            (
                f_ok.chars[0] as u32,
                OverhitInput {
                    eligible: true,
                    overhit_damage: 100.0,
                    target_max_hp: 100.0,
                },
            ),
        );
        let mut out3 = Vec::new();
        grant_party_kill_experience(
            &f_ok.world_data,
            &f_ok.store,
            &mut f_ok.state,
            f_ok.chars[0] as u32,
            f_ok.mob_id,
            now3,
            &mut out3,
        );
        assert!(f_ok.state.npc_world.overhit_context.is_empty());
        assert!(exp_state(&f_ok.store, f_ok.chars[0]).1 > 0);
    }
}
