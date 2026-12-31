//! Rolling dice handler emitting C4 `Dice` (`0xd4`) to the actor and AoI viewers.
//!
//! Handles both C4 rolling-dice utility items (`4625..=4628` via
//! `l2_items_core::utility_items::resolve_utility_item`) and the `/dice` chat command.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use l2_c4_protocol::game_responses::{encode_action_failed, encode_dice};
use l2_hot_world_core::FLAG_ALIVE;
use l2_items_core::utility_items::resolve_utility_item;
use l2_sim_clock::SimClock;

use crate::persistence::WorldStore;

use super::aoi::broadcast_to_player_and_viewers;
use super::{queue_send, ConnPhase, OutboundCmd, WorldState};

const DEFAULT_DICE_ITEM_ID: i32 = 4625;
const DICE_COOLDOWN_MS: u64 = 2_000;
static DICE_ROLL_SEQ: AtomicU64 = AtomicU64::new(1);

/// Deterministic SplitMix64 mixer mapping `seed` uniformly onto `1..=6`.
pub(super) fn roll_die_face(seed: u64) -> i32 {
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    ((z % 6) + 1) as i32
}

fn next_dice_seed(state: &WorldState, char_id: i64, dice_item_id: i32) -> u64 {
    let seq = DICE_ROLL_SEQ.fetch_add(1, Ordering::Relaxed);
    let now_ms = state.wall_clock.now_ms();
    let tick = state.tick_count;
    (char_id as u64)
        ^ tick.rotate_left(17)
        ^ now_ms.rotate_left(31)
        ^ (dice_item_id as u64).rotate_left(47)
        ^ seq.wrapping_mul(0x517c_c1b7_2722_0a95)
}

fn broadcast_dice_roll(
    state: &mut WorldState,
    conn_id: u64,
    dice_item_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let now_ms = state.wall_clock.now_ms();
    broadcast_dice_roll_at(state, conn_id, dice_item_id, now_ms, outbound);
}

fn broadcast_dice_roll_at(
    state: &mut WorldState,
    conn_id: u64,
    dice_item_id: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, alive, x, y, z)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| s.actor.as_ref())
        .and_then(|a| {
            let snap = state.hot_world.get_entity(a.char_id as u32)?;
            Some((
                a.char_id,
                (snap.flags & FLAG_ALIVE) != 0,
                snap.x.round() as i32,
                snap.y.round() as i32,
                snap.z.round() as i32,
            ))
        })
    else {
        return;
    };
    if !alive {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let cooldown_ok = state.sessions.get_mut(&conn_id).is_some_and(|s| {
        if let Some(last) = s.last_dice_roll_ms {
            if now_ms.saturating_sub(last) < DICE_COOLDOWN_MS {
                return false;
            }
        }
        s.last_dice_roll_ms = Some(now_ms);
        true
    });
    if !cooldown_ok {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let face = roll_die_face(next_dice_seed(state, char_id, dice_item_id));
    let pkt = encode_dice(char_id as i32, dice_item_id, face, x, y, z);
    broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
}

/// Intercepts exact `/dice` chat commands (case-insensitive) and broadcasts `Dice` (`0xd4`).
/// Always returns `true` when the trimmed text matches `/dice` (even if missing from
/// `hot_world`, dead, or on cooldown) so `/dice` never leaks into public chat.
pub(super) fn try_handle_dice_chat(
    state: &mut WorldState,
    conn_id: u64,
    text: &str,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if !text.trim().eq_ignore_ascii_case("/dice") {
        return false;
    }
    broadcast_dice_roll(state, conn_id, DEFAULT_DICE_ITEM_ID, outbound);
    true
}

/// Intercepts `UseItem` on owned C4 rolling dice items (`4625..=4628`) and broadcasts `Dice` (`0xd4`).
/// Returns `false` for non-dice items or unowned/unavailable entries so `on_use_item` handles them.
pub(super) fn try_handle_dice_use_item(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    object_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if object_id <= 0 {
        return false;
    }
    let Some(char_id) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
    else {
        return false;
    };
    let target_id = i64::from(object_id);
    let dice_self_id = {
        let Ok(st) = store.lock() else {
            return false;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return false;
        };
        ch.items
            .iter()
            .find(|it| it.id == target_id && it.amount > 0)
            .and_then(|it| {
                let id_i32 = i32::try_from(it.self_id).ok()?;
                (resolve_utility_item(id_i32) == Some("RollingDice")).then_some(id_i32)
            })
    };
    let Some(self_id) = dice_self_id else {
        return false;
    };
    broadcast_dice_roll(state, conn_id, self_id, outbound);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_loader::LoadedWorldData;
    use crate::game_server::{
        build_user_info_and_view_with_stats, geodata, ConnSession, GroundItemWorld, NpcWorld,
        WorldSim,
    };
    use crate::persistence::{NewCharacterSpec, NewItemSpec};
    use l2_c4_protocol::PacketReader;
    use l2_hot_world_core::{
        EntitySpec, HotWorldEngine, MultiRateClock, DEFAULT_SPATIAL_CELL_SIZE, FLAG_REAL_PLAYER,
    };
    use l2_sim_clock::WallClock;
    use l2_spatial_core::SpatialGrid2D;
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn seed_world(tag: &str) -> (PathBuf, Arc<Mutex<WorldStore>>, WorldState, i64, i64, i64) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("l2_dice_{tag}_{nanos}"));
        let _ = std::fs::create_dir_all(&dir);
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut st, _) = WorldStore::open(&dir.join("world.sqlite")).expect("open store");
        st.set_world_data(Arc::clone(&world_data));
        let mk = |store: &mut WorldStore, acc: &str, name: &str, x: i32, items: Vec<NewItemSpec>| {
            store.ensure_account(acc, "test").unwrap();
            store
                .create_character(NewCharacterSpec {
                    username: acc.to_string(),
                    name: name.to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 1,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 40.0,
                    max_cp: 40.0,
                    loc_x: x,
                    loc_y: 2000,
                    loc_z: -300,
                    starter_items: items,
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap()
        };
        let ch1 = mk(
            &mut st,
            "headless_d1",
            "DiceRoller",
            1000,
            vec![NewItemSpec {
                self_id: 4626,
                name: "Dice (Spade)".to_string(),
                amount: 1,
                slot: 0,
                equipped: false,
                class1: 0,
                class2: 0,
            }],
        );
        let ch2 = mk(&mut st, "headless_d2", "DiceViewer", 1020, vec![]);
        let dice_obj_id = ch1.items[0].id;
        let store = Arc::new(Mutex::new(st));
        let wall = WallClock::new();
        let now = wall.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(now),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(now),
            wall_clock: wall,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: now,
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
        for (conn_id, ch, x) in [(1u64, &ch1, 1000.0f32), (2u64, &ch2, 1020.0f32)] {
            let mut s = ConnSession::new([0; 8]);
            s.phase = ConnPhase::InWorld;
            s.username = Some(ch.username.clone());
            s.selected_char_id = Some(ch.id);
            s.actor = Some(build_user_info_and_view_with_stats(ch, &world_data, 0, true).1);
            state.char_to_conn.insert(ch.id, conn_id);
            state.sessions.insert(conn_id, s);
            state
                .hot_world
                .upsert_entity(EntitySpec {
                    entity_id: ch.id as u32,
                    flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 40.0,
                    max_cp: 40.0,
                    hp_regen: 0.0,
                    mp_regen: 0.0,
                    cp_regen: 0.0,
                    x,
                    y: 2000.0,
                    z: -300.0,
                    move_speed: 120.0,
                    aggro_radius: 0.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                })
                .unwrap();
        }
        state.sessions.get_mut(&1).unwrap().known_actors.insert(ch2.id);
        state.sessions.get_mut(&2).unwrap().known_actors.insert(ch1.id);
        (dir, store, state, ch1.id, ch2.id, dice_obj_id)
    }

    fn decode_dice_frame(cmds: &[OutboundCmd], cid: u64) -> Option<(i32, i32, i32, i32, i32, i32, usize)> {
        cmds.iter().find_map(|c| match c {
            OutboundCmd::Send(id, frame) if *id == cid => {
                let body = l2_c4_protocol::unframe_body(frame).ok()?;
                if body.first() != Some(&0xd4) {
                    return None;
                }
                let mut r = PacketReader::new(&body);
                Some((
                    r.read_d().ok()?,
                    r.read_d().ok()?,
                    r.read_d().ok()?,
                    r.read_d().ok()?,
                    r.read_d().ok()?,
                    r.read_d().ok()?,
                    body.len(),
                ))
            }
            _ => None,
        })
    }

    #[test]
    fn roll_die_face_is_deterministic_uniform_and_bounded() {
        let mut counts = [0usize; 6];
        for seed in 0..600u64 {
            let f = roll_die_face(seed);
            assert_eq!(f, roll_die_face(seed));
            assert!((1..=6).contains(&f), "face out of range: {f}");
            counts[(f - 1) as usize] += 1;
        }
        assert!(counts.iter().all(|&c| c > 50), "skewed distribution: {counts:?}");
    }

    #[test]
    fn chat_and_item_dice_broadcast_to_self_and_viewers_and_guard_dead() {
        let (dir, store, mut state, ch1_id, _ch2_id, dice_obj_id) = seed_world("broadcast");

        let mut out = Vec::new();
        for passthrough in ["hello", "/loc", "/dice 6"] {
            assert!(
                !try_handle_dice_chat(&mut state, 1, passthrough, &mut out),
                "non-dice message must pass through: {passthrough}"
            );
        }
        assert!(out.is_empty());

        // /dice broadcasts 0xd4 with 32-byte checksum-padded frame to roller and viewer.
        assert!(try_handle_dice_chat(&mut state, 1, " /DICE ", &mut out));
        let self_pkt = decode_dice_frame(&out, 1).expect("self 0xd4");
        let view_pkt = decode_dice_frame(&out, 2).expect("viewer 0xd4");
        assert_eq!(self_pkt, view_pkt);
        assert_eq!(self_pkt.0, ch1_id as i32);
        assert_eq!(self_pkt.1, 4625);
        assert!((1..=6).contains(&self_pkt.2));
        assert_eq!((self_pkt.3, self_pkt.4, self_pkt.5), (970, 1970, -300));
        assert_eq!(self_pkt.6, 32);

        // Immediate second /dice and UseItem share the cooldown and emit ActionFailed (0x25).
        let is_action_failed = |cmds: &[OutboundCmd], cid: u64| {
            cmds.iter().any(|c| match c {
                OutboundCmd::Send(id, frame) if *id == cid => {
                    l2_c4_protocol::unframe_body(frame).ok().is_some_and(|b| b.first() == Some(&0x25))
                }
                _ => false,
            })
        };
        out.clear();
        assert!(try_handle_dice_chat(&mut state, 1, "/dice", &mut out));
        assert!(decode_dice_frame(&out, 1).is_none());
        assert!(decode_dice_frame(&out, 2).is_none());
        assert!(is_action_failed(&out, 1));

        out.clear();
        assert!(try_handle_dice_use_item(&store, &mut state, 1, dice_obj_id as i32, &mut out));
        assert!(decode_dice_frame(&out, 1).is_none());
        assert!(is_action_failed(&out, 1));

        // After cooldown elapses (exact boundary: 1999ms blocked, 2000ms allowed), item roll succeeds.
        let t0 = state.sessions[&1].last_dice_roll_ms.expect("cooldown timestamp recorded");
        out.clear();
        broadcast_dice_roll_at(&mut state, 1, 4626, t0 + DICE_COOLDOWN_MS - 1, &mut out);
        assert!(decode_dice_frame(&out, 1).is_none());
        assert!(is_action_failed(&out, 1));

        out.clear();
        broadcast_dice_roll_at(&mut state, 1, 4626, t0 + DICE_COOLDOWN_MS, &mut out);
        let item_pkt = decode_dice_frame(&out, 1).expect("item self 0xd4");
        assert_eq!(item_pkt.1, 4626);
        assert!((1..=6).contains(&item_pkt.2));
        assert!(decode_dice_frame(&out, 2).is_some());

        // Also verify try_handle_dice_use_item end-to-end when cooldown is cleared.
        state.sessions.get_mut(&1).unwrap().last_dice_roll_ms = None;
        out.clear();
        assert!(try_handle_dice_use_item(&store, &mut state, 1, dice_obj_id as i32, &mut out));
        let item_pkt2 = decode_dice_frame(&out, 1).expect("item use_item 0xd4");
        assert_eq!(item_pkt2.1, 4626);
        assert!((1..=6).contains(&item_pkt2.2));
        assert!(decode_dice_frame(&out, 2).is_some());

        // Unknown object id falls through cleanly.
        out.clear();
        assert!(!try_handle_dice_use_item(&store, &mut state, 1, 999999, &mut out));
        assert!(out.is_empty());

        // Missing hot_world entity still consumes /dice so it never leaks to public chat.
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().char_id = 999_999;
        out.clear();
        assert!(try_handle_dice_chat(&mut state, 2, "/dice", &mut out));
        assert!(out.is_empty());

        // Dead actor receives ActionFailed (0x25), no 0xd4 broadcast.
        state.sessions.get_mut(&1).unwrap().last_dice_roll_ms = None;
        state.hot_world.set_flags(ch1_id as u32, 0);
        out.clear();
        assert!(try_handle_dice_chat(&mut state, 1, "/dice", &mut out));
        assert!(decode_dice_frame(&out, 1).is_none());
        assert!(decode_dice_frame(&out, 2).is_none());
        assert!(is_action_failed(&out, 1));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
