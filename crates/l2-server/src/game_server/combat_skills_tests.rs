//! Regression tests for active-skill requirements, dagger blow execution and
//! toggle skill lifecycle (TON14/L2Solo#276, TON14/L2Solo#277).
//!
//! These drive the real hot-world handlers with the real C4 data directory
//! (`data/`): a Human Mystic (class 10) with arbitrary learned skills body-swaps
//! as a deterministic `headless_*` actor against one Gremlin (5198).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use l2_c4_protocol::wire::PacketReader;
use l2_hot_combat_core::CombatRng;
use l2_hot_world_core::{EntitySpec, DEFAULT_SPATIAL_CELL_SIZE, FLAG_ALIVE, FLAG_REAL_PLAYER};

use crate::data_loader::{
    LoadedWorldData, NpcSpawnArea, NpcSpawnCoord, NpcSpawnDef, NpcTemplate, SpawnPeriod,
};
use crate::persistence::{NewCharacterSpec, NewItemSpec, NewSkillSpec, WorldStore};

use super::tests::TempDirGuard;
use super::*;

const MOB_X: i32 = -90600;
const WORLD_Y: i32 = 248250;
const WORLD_Z: i32 = -3568;
const CONSOLE_ACTOR_HIT: i32 = 35;
const CONSOLE_MISSED_HIT: i32 = 43;

const DAGGER_ID: u32 = 10;
const SWORD_ID: u32 = 2369;
const ARROW_GRADE_A_ID: u32 = 1461;

fn gremlin_template(mob_hp: f64) -> NpcTemplate {
    NpcTemplate {
        self_id: 5198,
        display_id: None,
        kind: "Monster".to_string(),
        name: "Gremlin".to_string(),
        title: String::new(),
        level: 1,
        hostile: false,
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
        max_hp: mob_hp,
        max_mp: 44.0,
        rev_hp: 3.16,
        rev_mp: 0.91,
        corpse_time_ms: 500,
        radius: 10.0,
        size: 15.0,
        weapon: 0,
        shield: 0,
        armor: 0,
        reuse_time: 0,
        exp: 29.0,
        sp: 2,
        undead: false,
    }
}

struct WorldSpec<'a> {
    equipped: &'a [(u32, i32)],
    carried: &'a [(u32, i64)],
    skills: &'a [(i32, i32)],
    level: i32,
    player_x: i32,
    mob_x: i32,
    mob_hp: f64,
    seed: u64,
    hp_fraction: f64,
    seated: bool,
}

fn base_spec<'a>() -> WorldSpec<'a> {
    WorldSpec {
        equipped: &[],
        carried: &[],
        skills: &[],
        level: 60,
        player_x: MOB_X - 30,
        mob_x: MOB_X,
        mob_hp: 50_000.0,
        seed: 7,
        hp_fraction: 1.0,
        seated: false,
    }
}

struct CombatWorld {
    _dir: TempDirGuard,
    world_data: LoadedWorldData,
    store: Arc<Mutex<WorldStore>>,
    state: WorldState,
    player_id: u32,
    mob_id: u32,
}

impl CombatWorld {
    fn entity_hp(&self, id: u32) -> f32 {
        self.state.hot_world.get_entity(id).expect("entity").hp
    }
    fn entity_mp(&self, id: u32) -> f32 {
        self.state.hot_world.get_entity(id).expect("entity").mp
    }
    fn session(&self) -> &ConnSession {
        self.state.sessions.get(&1).unwrap()
    }
}

fn build_world(tag: &str, spec: WorldSpec<'_>) -> CombatWorld {
    let dir = TempDirGuard::new(tag);
    let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let mut world_data = LoadedWorldData::load_from_dir(&data_dir).expect("real C4 data");
    world_data.npc_templates.clear();
    world_data.npc_spawns.clear();
    world_data.seven_signs_npcs.clear();
    world_data.add_test_npc(
        gremlin_template(spec.mob_hp),
        NpcSpawnArea {
            self_id: "ti_combat_skills_mob".to_string(),
            bounds: Vec::new(),
            spawns: vec![NpcSpawnDef {
                self_id: 5198,
                name: "Gremlin".to_string(),
                coords: vec![NpcSpawnCoord {
                    loc_x: spec.mob_x,
                    loc_y: WORLD_Y,
                    loc_z: WORLD_Z,
                    head: 0,
                }],
                total: 1,
                respawn_sec: 10,
                bias_sec: 0,
                period: SpawnPeriod::Always,
            }],
        },
    );
    let (mut store, _) = WorldStore::open(&dir.path.join("world.sqlite")).unwrap();
    store.ensure_account("headless_1", "").unwrap();
    let mut starter_items = Vec::new();
    for &(self_id, slot) in spec.equipped {
        starter_items.push(NewItemSpec {
            self_id,
            name: String::new(),
            amount: 1,
            equipped: true,
            slot,
            class1: 0,
            class2: 0,
        });
    }
    for &(self_id, amount) in spec.carried {
        starter_items.push(NewItemSpec {
            self_id,
            name: String::new(),
            amount,
            equipped: false,
            slot: 0,
            class1: 0,
            class2: 0,
        });
    }
    let starter_skills: Vec<NewSkillSpec> = spec
        .skills
        .iter()
        .map(|&(self_id, level)| NewSkillSpec {
            self_id: self_id as u32,
            name: world_data
                .skill_def(self_id as u32)
                .map(|d| d.name.clone())
                .unwrap_or_default(),
            passive: false,
            level,
        })
        .collect();
    let ch = store
        .create_character(NewCharacterSpec {
            username: "headless_1".to_string(),
            name: "SkillProbe".to_string(),
            class_id: 10,
            race: 0,
            sex: 0,
            face: 0,
            hair: 0,
            hair_color: 0,
            level: spec.level,
            hp: 500.0,
            max_hp: 500.0,
            mp: 500.0,
            max_mp: 500.0,
            cp: 100.0,
            max_cp: 100.0,
            loc_x: spec.player_x,
            loc_y: WORLD_Y,
            loc_z: WORLD_Z,
            starter_items,
            starter_skills,
            starter_shortcuts: Vec::new(),
        })
        .unwrap();
    let ch_rec = store.character_by_id(ch.id).unwrap();
    let mods = l2_hot_combat_core::EffectStatModifiers::default();
    let (_, view, max_hp, max_mp, max_cp) = build_user_info_and_view_with_effects(
        &ch_rec,
        &world_data,
        0,
        true,
        0,
        spec.seated,
        &mods,
        0,
        false,
    );
    let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
    let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
    let mut npc_world = NpcWorld::new(spec.seed);
    assert_eq!(
        spawn_initial_npcs(&world_data, &mut npc_world, &mut hot_world, &mut aoi_grid),
        1
    );
    let mob_id = *npc_world.npcs.keys().next().unwrap();
    let player_id = ch.id as u32;
    hot_world
        .upsert_entity(EntitySpec {
            entity_id: player_id,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: (max_hp * spec.hp_fraction) as f32,
            max_hp: max_hp as f32,
            mp: max_mp as f32,
            max_mp: max_mp as f32,
            cp: max_cp as f32,
            max_cp: max_cp as f32,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: spec.player_x as f32,
            y: WORLD_Y as f32,
            z: WORLD_Z as f32,
            move_speed: view.run_speed as f32,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        })
        .unwrap();
    aoi_grid.upsert(player_id, spec.player_x as f64, WORLD_Y as f64);
    let mut session = ConnSession::new([0u8; 8]);
    session.phase = ConnPhase::InWorld;
    session.username = Some("headless_1".to_string());
    session.selected_char_id = Some(ch.id);
    session.actor = Some(view);
    session.known_npcs.insert(mob_id);
    for &(id, level) in spec.skills {
        session.known_skills.insert(id, (level, false));
    }
    session.target_id = Some(mob_id as i32);
    let mut sessions = HashMap::new();
    sessions.insert(1u64, session);
    let mut char_to_conn = HashMap::new();
    char_to_conn.insert(ch.id, 1u64);
    let wall_clock = WallClock::new();
    let start_ms = wall_clock.now_ms();
    let state = WorldState {
        sim: WorldSim::default(),
        sessions,
        char_to_conn,
        hot_world,
        aoi_grid,
        npc_world,
        ground_items: GroundItemWorld::new(),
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
    CombatWorld {
        _dir: dir,
        world_data,
        store: Arc::new(Mutex::new(store)),
        state,
        player_id,
        mob_id,
    }
}

fn packets_of(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
    outbound
        .iter()
        .filter_map(|cmd| match cmd {
            OutboundCmd::Send(_, frame) => l2_c4_protocol::unframe_body(frame).ok().map(|b| b.to_vec()),
            _ => None,
        })
        .collect()
}

fn opcodes(pkts: &[Vec<u8>]) -> Vec<u8> {
    pkts.iter().map(|p| p[0]).collect()
}

fn speak_text(pkts: &[Vec<u8>]) -> Option<String> {
    let pkt = pkts.iter().find(|p| p[0] == 0x4a)?;
    let mut r = PacketReader::new(pkt);
    assert_eq!(r.opcode(), Some(0x4a));
    let _actor = r.read_d().unwrap();
    let _kind = r.read_d().unwrap();
    let _name = r.read_s().unwrap();
    Some(r.read_s().unwrap())
}

fn console_captions(pkts: &[Vec<u8>]) -> Vec<i32> {
    pkts.iter()
        .filter(|p| p[0] == 0x64)
        .map(|p| PacketReader::new(p).read_d().unwrap())
        .collect()
}

fn skill_started_hit_time(pkts: &[Vec<u8>]) -> i32 {
    let pkt = pkts
        .iter()
        .find(|p| p[0] == 0x48)
        .expect("SkillStarted (0x48)");
    let mut r = PacketReader::new(pkt);
    assert_eq!(r.opcode(), Some(0x48));
    let _actor = r.read_d().unwrap();
    let _target = r.read_d().unwrap();
    let _skill = r.read_d().unwrap();
    let _level = r.read_d().unwrap();
    r.read_d().unwrap()
}

fn request_skill(w: &mut CombatWorld, skill_id: i32) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    handle_skill_use_request(&w.world_data, &w.store, &mut w.state, 1, skill_id, false, &mut out);
    packets_of(&out)
}

/// Ticks combat just past the cast's landing time, using the wire hit time.
fn land_skill(w: &mut CombatWorld, hit_time_ms: i32) -> Vec<Vec<u8>> {
    let now = w.state.wall_clock.now_ms();
    let mut out = Vec::new();
    tick_combat(
        &w.world_data,
        &w.store,
        &mut w.state,
        now + hit_time_ms.max(0) as u64 + 50,
        &mut out,
    );
    packets_of(&out)
}

fn etc_charges(pkts: &[Vec<u8>]) -> Option<i32> {
    let pkt = pkts.iter().rev().find(|p| p[0] == 0xf3)?;
    let mut r = PacketReader::new(pkt);
    assert_eq!(r.opcode(), Some(0xf3));
    Some(r.read_d().unwrap())
}

fn seed_with_first_roll(pred: impl Fn(f64) -> bool) -> u64 {
    (1u64..20_000)
        .find(|&seed| {
            let mut rng = CombatRng::new(seed);
            pred(rng.next_f64())
        })
        .expect("deterministic seed")
}

// ---------------------------------------------------------------------------
// #276: dagger blow skills + active skill gear/condition/charge/item requirements
// ---------------------------------------------------------------------------

#[test]
fn blow_skills_require_a_dagger_and_land_by_position() {
    // --- 1. Sword equipped: Mortal Blow (16) must be rejected before cast/MP. ---
    let mut w = build_world(
        "blow_sword",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            carried: &[(DAGGER_ID, 1)],
            skills: &[(16, 6), (3, 6), (30, 6)],
            ..base_spec()
        },
    );
    let mp_before = w.entity_mp(w.player_id);
    let hp_before = w.entity_hp(w.mob_id);
    let pkts = request_skill(&mut w, 16);
    let ops = opcodes(&pkts);
    assert!(
        !ops.contains(&0x48),
        "sword Mortal Blow must not start a cast, got opcodes {ops:?}"
    );
    assert!(ops.contains(&0x25), "sword Mortal Blow must send ActionFailed: {ops:?}");
    assert_eq!(speak_text(&pkts).as_deref(), Some("Incorrect weapon."));
    assert!(w.session().combat.active_cast.is_none());
    assert_eq!(w.entity_mp(w.player_id), mp_before, "rejected cast must not spend MP");
    assert_eq!(w.entity_hp(w.mob_id), hp_before);

    // Positive control: Power Strike (3) still casts and damages with the same sword.
    let pkts = request_skill(&mut w, 3);
    assert!(opcodes(&pkts).contains(&0x48), "Power Strike must start");
    let hit_ms = skill_started_hit_time(&pkts);
    let pkts = land_skill(&mut w, hit_ms);
    assert!(
        w.entity_hp(w.mob_id) < hp_before,
        "Power Strike must damage the target (captions {:?})",
        console_captions(&pkts)
    );

    // --- 2. Dagger equipped, behind the target: Backstab (30) lands for blow damage. ---
    let mut w = build_world(
        "blow_backstab_behind",
        WorldSpec {
            equipped: &[(DAGGER_ID, 7)],
            skills: &[(30, 6), (16, 6)],
            ..base_spec()
        },
    );
    let hp_before = w.entity_hp(w.mob_id);
    let mp_before = w.entity_mp(w.player_id);
    let pkts = request_skill(&mut w, 30);
    assert!(
        opcodes(&pkts).contains(&0x48),
        "Backstab must start with a dagger, got opcodes {:?}",
        opcodes(&pkts)
    );
    let hit_ms = skill_started_hit_time(&pkts);
    let pkts = land_skill(&mut w, hit_ms);
    let hp_after = w.entity_hp(w.mob_id);
    assert!(
        hp_after < hp_before,
        "Backstab from behind must deal blow damage ({hp_before} -> {hp_after}); captions {:?}",
        console_captions(&pkts)
    );
    assert!(
        console_captions(&pkts).contains(&CONSOLE_ACTOR_HIT),
        "landed blow must send actor-hit console text 35: {:?}",
        console_captions(&pkts)
    );
    assert!(
        !console_captions(&pkts).contains(&CONSOLE_MISSED_HIT),
        "landed blow must not report a miss"
    );
    assert!(w.entity_mp(w.player_id) < mp_before, "Backstab spends MP at landing");

    // --- 3. Dagger equipped, in front of the target: Backstab requires the rear, so it misses. ---
    let mut w = build_world(
        "blow_backstab_front",
        WorldSpec {
            equipped: &[(DAGGER_ID, 7)],
            skills: &[(30, 6)],
            player_x: MOB_X + 30,
            ..base_spec()
        },
    );
    let hp_before = w.entity_hp(w.mob_id);
    let mp_before = w.entity_mp(w.player_id);
    let pkts = request_skill(&mut w, 30);
    assert!(opcodes(&pkts).contains(&0x48), "Backstab cast still starts in front");
    let hit_ms = skill_started_hit_time(&pkts);
    let pkts = land_skill(&mut w, hit_ms);
    assert_eq!(w.entity_hp(w.mob_id), hp_before, "Backstab cannot land from the front");
    assert!(
        console_captions(&pkts).contains(&CONSOLE_MISSED_HIT),
        "missed blow must send missed-hit console text 43: {:?}",
        console_captions(&pkts)
    );
    assert!(!console_captions(&pkts).contains(&CONSOLE_ACTOR_HIT));
    assert!(w.entity_mp(w.player_id) < mp_before, "a missed blow still spends its MP");
    assert!(w.state.npc_world.npcs.get(&w.mob_id).is_some_and(|n| !n.dead));

    // --- 4. Mortal Blow (16) with a dagger rolls by DEX/position (condition bit 0x10). ---
    let land_seed = seed_with_first_roll(|roll| roll < 0.5);
    let mut w = build_world(
        "blow_mortal_land",
        WorldSpec {
            equipped: &[(DAGGER_ID, 7)],
            skills: &[(16, 6)],
            seed: land_seed,
            ..base_spec()
        },
    );
    let hp_before = w.entity_hp(w.mob_id);
    let pkts = request_skill(&mut w, 16);
    assert!(opcodes(&pkts).contains(&0x48), "dagger Mortal Blow must start");
    let hit_ms = skill_started_hit_time(&pkts);
    let _ = land_skill(&mut w, hit_ms);
    assert!(
        w.entity_hp(w.mob_id) < hp_before,
        "Mortal Blow (roll {:.3}) must land from behind with a dagger",
        land_seed as f64
    );

    let miss_seed = seed_with_first_roll(|roll| roll > 0.9);
    let mut w = build_world(
        "blow_mortal_miss",
        WorldSpec {
            equipped: &[(DAGGER_ID, 7)],
            skills: &[(16, 6)],
            seed: miss_seed,
            ..base_spec()
        },
    );
    let hp_before = w.entity_hp(w.mob_id);
    let pkts = request_skill(&mut w, 16);
    assert!(opcodes(&pkts).contains(&0x48));
    let hit_ms = skill_started_hit_time(&pkts);
    let pkts = land_skill(&mut w, hit_ms);
    assert_eq!(w.entity_hp(w.mob_id), hp_before, "high roll must miss");
    assert!(
        console_captions(&pkts).contains(&CONSOLE_MISSED_HIT),
        "a failed blow roll sends missed-hit 43: {:?}",
        console_captions(&pkts)
    );
}

#[test]
fn active_skill_conditions_reject_before_cast() {
    // Snipe (313) requires the actor to be standing.
    let mut w = build_world(
        "cond_standing_sit",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(313, 1)],
            seated: true,
            ..base_spec()
        },
    );
    let mp_before = w.entity_mp(w.player_id);
    let pkts = request_skill(&mut w, 313);
    assert!(
        !opcodes(&pkts).contains(&0x48),
        "seated Snipe must not start a cast, got {:?}",
        opcodes(&pkts)
    );
    assert_eq!(speak_text(&pkts).as_deref(), Some("Cannot use while sitting."));
    assert!(opcodes(&pkts).contains(&0x25));
    assert!(w.session().combat.active_cast.is_none());
    assert_eq!(w.entity_mp(w.player_id), mp_before);

    // Positive control: standing starts the same cast.
    let mut w = build_world(
        "cond_standing_ok",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(313, 1)],
            ..base_spec()
        },
    );
    let pkts = request_skill(&mut w, 313);
    assert!(opcodes(&pkts).contains(&0x48), "standing Snipe must start");

    // Guts (139) is restricted to 30% HP or less.
    let mut w = build_world(
        "cond_guts_full",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(139, 1)],
            ..base_spec()
        },
    );
    let mp_before = w.entity_mp(w.player_id);
    let pkts = request_skill(&mut w, 139);
    assert!(!opcodes(&pkts).contains(&0x48), "Guts at full HP must not start");
    assert_eq!(
        speak_text(&pkts).as_deref(),
        Some("Can only be used when one's own remaining HP is 30% or less.")
    );
    assert!(opcodes(&pkts).contains(&0x25));
    assert_eq!(w.entity_mp(w.player_id), mp_before);

    // Positive control: Guts at 20% HP casts.
    let mut w = build_world(
        "cond_guts_low",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(139, 1)],
            hp_fraction: 0.2,
            ..base_spec()
        },
    );
    let pkts = request_skill(&mut w, 139);
    assert!(opcodes(&pkts).contains(&0x48), "Guts at 20% HP must start");
}

#[test]
fn active_skill_charge_and_item_requirements() {
    // --- Charges: Sonic Blaster (6) requires 1 charge; Focus Sonic (8) grants it. ---
    let mut w = build_world(
        "charge_req",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(6, 1), (8, 1)],
            ..base_spec()
        },
    );
    let hp_before = w.entity_hp(w.mob_id);
    let mp_before = w.entity_mp(w.player_id);
    let pkts = request_skill(&mut w, 6);
    let ops = opcodes(&pkts);
    assert!(!ops.contains(&0x48), "uncharged Sonic Blaster must be rejected: {ops:?}");
    assert!(ops.contains(&0x25));
    assert_eq!(speak_text(&pkts).as_deref(), Some("Not enough charges."));
    assert_eq!(w.entity_mp(w.player_id), mp_before, "rejected charged cast keeps MP");
    assert_eq!(w.entity_hp(w.mob_id), hp_before);

    let pkts = request_skill(&mut w, 8);
    assert!(opcodes(&pkts).contains(&0x48), "Focus Sonic must start");
    let hit_ms = skill_started_hit_time(&pkts);
    let pkts = land_skill(&mut w, hit_ms);
    assert_eq!(etc_charges(&pkts), Some(1), "Focus Sonic grants and reports 1 charge");

    let hp_before = w.entity_hp(w.mob_id);
    let pkts = request_skill(&mut w, 6);
    assert!(
        opcodes(&pkts).contains(&0x48),
        "Sonic Blaster must start once charged: {:?}",
        opcodes(&pkts)
    );
    let hit_ms = skill_started_hit_time(&pkts);
    let pkts = land_skill(&mut w, hit_ms);
    assert!(w.entity_hp(w.mob_id) < hp_before, "charged Sonic Blaster deals damage");
    assert_eq!(etc_charges(&pkts), Some(0), "Sonic Blaster consumes the required charge");

    // --- Items: Quiver of Arrow: Grade A (323) needs Arrow (1461) x1. ---
    let mut w = build_world(
        "item_missing",
        WorldSpec {
            skills: &[(323, 1)],
            ..base_spec()
        },
    );
    let mp_before = w.entity_mp(w.player_id);
    let pkts = request_skill(&mut w, 323);
    let ops = opcodes(&pkts);
    assert!(!ops.contains(&0x48), "Quiver without arrows must be rejected: {ops:?}");
    assert!(ops.contains(&0x25));
    assert_eq!(speak_text(&pkts).as_deref(), Some("Not enough required items."));
    assert_eq!(w.entity_mp(w.player_id), mp_before);

    let mut w = build_world(
        "item_present",
        WorldSpec {
            carried: &[(ARROW_GRADE_A_ID, 1)],
            skills: &[(323, 1)],
            ..base_spec()
        },
    );
    let pkts = request_skill(&mut w, 323);
    assert!(
        opcodes(&pkts).contains(&0x48),
        "Quiver with arrows must start: {:?}",
        opcodes(&pkts)
    );
}
