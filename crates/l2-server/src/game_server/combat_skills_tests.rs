//! Regression tests for active-skill requirements, dagger blow execution and
//! toggle skill lifecycle (TON14/L2Solo#276, TON14/L2Solo#277).
//!
//! These drive the real hot-world handlers with the real C4 data directory
//! (`data/`): a Human Mystic (class 10) with arbitrary learned skills body-swaps
//! as a deterministic `headless_*` actor against one Gremlin (5198).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};

use l2_c4_protocol::wire::PacketReader;
use l2_hot_combat_core::{
    calc_magic_damage, calc_melee_damage, critical_anger_add, hit_chance, js_round,
    physical_skill_crit_rate, CombatRng, DamageModifierStats, PlayerCombatStats, PositionContext,
    HITFLAG_CRIT,
};
use l2_c4_rules_core::{
    calc_skill_effect_success_rate, debuff_resist_stat_code, resolve_effect_level_depend,
    STAT_MEN,
};
use l2_skills_core::skill_rules::resolve_rule;
use l2_hot_world_core::{
    EntitySpec, DEFAULT_SPATIAL_CELL_SIZE, FLAG_ALIVE, FLAG_HOSTILE, FLAG_RAID_BOSS, FLAG_REAL_PLAYER,
};

use crate::auth_server::SessionAdmissionBook;
use crate::data_loader::{
    LoadedWorldData, NpcSpawnArea, NpcSpawnCoord, NpcSpawnDef, NpcTemplate, SpawnPeriod,
};
use crate::persistence::{
    EquipStateChange, NewCharacterSpec, NewItemSpec, NewSkillSpec, WorldStore,
};

use super::tests::TempDirGuard;
use super::*;

const MOB_X: i32 = -90600;
const WORLD_Y: i32 = 248250;
const WORLD_Z: i32 = -3568;
const CONSOLE_ACTOR_HIT: i32 = 35;
const CONSOLE_MISSED_HIT: i32 = 43;

const DAGGER_ID: u32 = 10;
const SWORD_ID: u32 = 2369;
const RING_OF_BAIUM_ID: u32 = 6658;
const CRITICAL_DAMAGE_SWORD_ID: u32 = 4688;
const STORMBRINGER_ID: u32 = 4681;
const SAINT_SPEAR_ID: u32 = 6370;
const IMPERIAL_STAFF_ID: u32 = 6366;
const LEATHER_SHIELD_ID: u32 = 18;
const DUAL_FIST_ID: u32 = 2368;
const CRYSTAL_A_GRADE_ID: u32 = 1461;
const MITHRIL_ARROW_ID: u32 = 1344;
const HELPER_NPC_ID: u32 = 5199;
const CONSOLE_DEPLETED_MP: i32 = 24;

fn gremlin_template(mob_hp: f64, evasion: f64) -> NpcTemplate {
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
        evasion,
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
        strong_type_max_hp_mul: 1.0,
        strong_type_skill_ids: Vec::new(),
        race: String::new(),
        undead: false,
        passive_damage_modifiers: Default::default(),
        passive_abnormal_mods: Default::default(),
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
    mob_race: &'a str,
    mob_undead: bool,
    mob_passive_modifiers: DamageModifierStats,
    mob_evasion: f64,
    mob_hostile: bool,
    mob_clan: &'a str,
    spawn_helper: bool,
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
        mob_race: "",
        mob_undead: false,
        mob_passive_modifiers: DamageModifierStats::default(),
        mob_evasion: 0.0,
        mob_hostile: false,
        mob_clan: "",
        spawn_helper: false,
        seed: 7,
        hp_fraction: 1.0,
        seated: false,
    }
}

struct CombatWorld {
    _dir: TempDirGuard,
    world_data: Arc<LoadedWorldData>,
    store: Arc<Mutex<WorldStore>>,
    state: WorldState,
    player_id: u32,
    mob_id: u32,
    helper_id: Option<u32>,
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
    let mut gremlin = gremlin_template(spec.mob_hp, spec.mob_evasion);
    gremlin.hostile = spec.mob_hostile;
    gremlin.race = spec.mob_race.to_string();
    gremlin.undead = spec.mob_undead;
    gremlin.passive_damage_modifiers = spec.mob_passive_modifiers;
    world_data.add_test_npc(
        gremlin,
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
                    // Non-zero heading: fixed spawns with head 0 randomize the
                    // heading from the RNG; heading 1 faces +x (the player at
                    // mob_x - 30 is behind, at mob_x + 30 is in front).
                    head: 1,
                }],
                total: 1,
                respawn_sec: 10,
                bias_sec: 0,
                period: SpawnPeriod::Always,
            }],
        },
    );
    if spec.spawn_helper {
        let mut helper = gremlin_template(spec.mob_hp, spec.mob_evasion);
        helper.self_id = HELPER_NPC_ID;
        helper.name = "Gremlin Helper".to_string();
        helper.hostile = false;
        helper.race = spec.mob_race.to_string();
        helper.undead = spec.mob_undead;
        helper.passive_damage_modifiers = spec.mob_passive_modifiers;
        world_data.add_test_npc(
            helper,
            NpcSpawnArea {
                self_id: "ti_combat_skills_helper".to_string(),
                bounds: Vec::new(),
                spawns: vec![NpcSpawnDef {
                    self_id: HELPER_NPC_ID,
                    name: "Gremlin Helper".to_string(),
                    coords: vec![NpcSpawnCoord {
                        loc_x: spec.mob_x + 150,
                        loc_y: WORLD_Y,
                        loc_z: WORLD_Z,
                        head: 1,
                    }],
                    total: 1,
                    respawn_sec: 10,
                    bias_sec: 0,
                    period: SpawnPeriod::Always,
                }],
            },
        );
    }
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
    let expected_spawns = if spec.spawn_helper { 2 } else { 1 };
    assert_eq!(
        spawn_initial_npcs(&world_data, &mut npc_world, &mut hot_world, &mut aoi_grid),
        expected_spawns
    );
    // Reset RNG after spawn aggro-delay draws so `seed_with_first_roll` controls combat rolls.
    npc_world.rng = CombatRng::new(spec.seed);
    let mob_id = npc_world
        .npcs
        .values()
        .find(|npc| npc.template.self_id == 5198)
        .expect("gremlin spawned")
        .id;
    let helper_id = npc_world
        .npcs
        .values()
        .find(|npc| npc.template.self_id == HELPER_NPC_ID)
        .map(|npc| npc.id);
    if !spec.mob_clan.is_empty() {
        for npc in npc_world.npcs.values_mut() {
            let blueprint = npc.blueprint.as_mut().expect("spawned blueprint");
            let blueprint = Arc::get_mut(blueprint).expect("unique spawn blueprint");
            blueprint.clan_name = Arc::from(spec.mob_clan);
            blueprint.help_radius = 300.0;
        }
    }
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
    CombatWorld {
        _dir: dir,
        world_data: Arc::new(world_data),
        store: Arc::new(Mutex::new(store)),
        state,
        player_id,
        mob_id,
        helper_id,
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

fn seed_with_rolls(n: usize, pred: impl Fn(&[f64]) -> bool) -> u64 {
    (1u64..500_000)
        .find(|&seed| {
            let mut rng = CombatRng::new(seed);
            let rolls: Vec<f64> = (0..n).map(|_| rng.next_f64()).collect();
            pred(&rolls)
        })
        .expect("deterministic seed")
}

/// Decodes an Attack (0x05) packet into `(src, target, damage, flags)`.
fn attack_packet(pkts: &[Vec<u8>]) -> Option<(i32, i32, i32, u8)> {
    let pkt = pkts.iter().find(|p| p.first() == Some(&0x05))?;
    let mut r = PacketReader::new(pkt);
    assert_eq!(r.opcode(), Some(0x05));
    Some((
        r.read_d().unwrap(),
        r.read_d().unwrap(),
        r.read_d().unwrap(),
        r.read_c().unwrap(),
    ))
}

/// Decodes the actor-hit ConsoleText (0x64, caption 35) damage parameter.
fn actor_hit_damage(pkts: &[Vec<u8>]) -> Option<i32> {
    for pkt in pkts.iter().filter(|p| p.first() == Some(&0x64)) {
        let mut r = PacketReader::new(pkt);
        assert_eq!(r.opcode(), Some(0x64));
        let caption = r.read_d().unwrap();
        let count = r.read_d().unwrap();
        if caption != CONSOLE_ACTOR_HIT || count < 1 {
            continue;
        }
        let kind = r.read_d().unwrap();
        let value = r.read_d().unwrap();
        if kind == 1 {
            return Some(value);
        }
    }
    None
}

fn expected_melee_damage(
    stats: &PlayerCombatStats,
    critical: bool,
    crit_add: f64,
    spread: f64,
    p_def: f64,
) -> i32 {
    js_round(calc_melee_damage(
        stats.p_atk,
        stats.p_atk_rnd,
        p_def,
        critical,
        false,
        0.0,
        stats.crit_damage_mul,
        crit_add,
        spread,
    ))
    .max(0.0) as i32
}

fn skill_started_time_for(pkts: &[Vec<u8>], skill_id: i32) -> i32 {
    for pkt in pkts.iter().filter(|p| p.first() == Some(&0x48)) {
        let mut r = PacketReader::new(pkt);
        assert_eq!(r.opcode(), Some(0x48));
        let _actor = r.read_d().unwrap();
        let _target = r.read_d().unwrap();
        let sid = r.read_d().unwrap();
        let _level = r.read_d().unwrap();
        let hit = r.read_d().unwrap();
        if sid == skill_id {
            return hit;
        }
    }
    panic!("SkillStarted (0x48) for skill {skill_id} not found");
}

fn attack_damage_and_flags(pkts: &[Vec<u8>]) -> (i32, u8) {
    let pkt = pkts
        .iter()
        .find(|p| p.first() == Some(&0x05))
        .expect("Attack (0x05)");
    let mut r = PacketReader::new(pkt);
    assert_eq!(r.opcode(), Some(0x05));
    let _src = r.read_d().unwrap();
    let _dst = r.read_d().unwrap();
    let damage = r.read_d().unwrap();
    let flags = r.read_c().unwrap();
    (damage, flags)
}

fn set_auto_shots(w: &mut CombatWorld, item_ids: &[i32]) {
    let session = w.state.sessions.get_mut(&1).expect("session");
    for item_id in item_ids {
        session.auto_soulshots.insert(*item_id);
    }
}

fn owned_amount(w: &CombatWorld, self_id: u32) -> i64 {
    w.store
        .lock()
        .unwrap()
        .character_by_id(w.player_id as i64)
        .unwrap()
        .items
        .iter()
        .find(|item| item.self_id == self_id)
        .map(|item| item.amount)
        .unwrap_or(0)
}

fn session_shots(w: &CombatWorld) -> (bool, bool, bool) {
    let session = w.session();
    (
        session.soulshot_loaded,
        session.spiritshot_loaded,
        session.blessed_spiritshot_loaded,
    )
}

/// Starts a real melee swing at the harness player's current position.
fn start_melee_swing(w: &mut CombatWorld) -> (Vec<Vec<u8>>, u64, u64) {
    let now = w.state.wall_clock.now_ms();
    let mut out = Vec::new();
    super::combat::start_player_melee_swing(
        &w.world_data,
        &w.store,
        &mut w.state,
        1,
        w.player_id,
        w.mob_id,
        now,
        &mut out,
    );
    let hit_at = w
        .session()
        .combat
        .pending_hit
        .expect("melee pending hit")
        .hit_at_ms;
    let swing_end = w.session().combat.swing_end_ms;
    // Stop the automatic follow-up swing chain so the swing-completion shot
    // state is observable without the next swing charging another shot.
    if let Some(session) = w.state.sessions.get_mut(&1) {
        session.combat.auto_target_id = None;
        session.combat.repeat_target_id = None;
    }
    (packets_of(&out), hit_at, swing_end)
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
    let backstab_land_seed = seed_with_first_roll(|roll| roll < 0.70);
    let mut w = build_world(
        "blow_backstab_behind",
        WorldSpec {
            equipped: &[(DAGGER_ID, 7)],
            skills: &[(30, 6), (16, 6)],
            seed: backstab_land_seed,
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

    // --- 3. Dagger equipped, in front of the target: Backstab caps at 3% (miss at >=0.03, land at <0.03). ---
    let front_miss_seed = seed_with_first_roll(|roll| roll >= 0.03);
    let mut w = build_world(
        "blow_backstab_front",
        WorldSpec {
            equipped: &[(DAGGER_ID, 7)],
            skills: &[(30, 6)],
            player_x: MOB_X + 30,
            seed: front_miss_seed,
            ..base_spec()
        },
    );
    let hp_before = w.entity_hp(w.mob_id);
    let mp_before = w.entity_mp(w.player_id);
    let pkts = request_skill(&mut w, 30);
    assert!(opcodes(&pkts).contains(&0x48), "Backstab cast still starts in front");
    let hit_ms = skill_started_hit_time(&pkts);
    let pkts = land_skill(&mut w, hit_ms);
    assert_eq!(w.entity_hp(w.mob_id), hp_before, "Backstab front misses when roll >= 0.03");
    assert!(
        console_captions(&pkts).contains(&CONSOLE_MISSED_HIT),
        "missed blow must send missed-hit console text 43: {:?}",
        console_captions(&pkts)
    );
    assert!(!console_captions(&pkts).contains(&CONSOLE_ACTOR_HIT));
    assert!(w.entity_mp(w.player_id) < mp_before, "a missed blow still spends its MP");
    assert!(w.state.npc_world.npcs.get(&w.mob_id).is_some_and(|n| !n.dead));

    // --- 3b. 90-degree rear sector boundary: 38° off back lands, 52° off back misses at roll >= 0.03. ---
    let mut w_in = build_world(
        "blow_backstab_38deg",
        WorldSpec {
            equipped: &[(DAGGER_ID, 7)],
            skills: &[(30, 6)],
            player_x: MOB_X - 30,
            seed: seed_with_first_roll(|roll| roll < 0.70),
            ..base_spec()
        },
    );
    let _ = w_in
        .state
        .hot_world
        .set_position(w_in.player_id, (MOB_X - 30) as f32, (WORLD_Y + 23) as f32, WORLD_Z as f32);
    let hp_in = w_in.entity_hp(w_in.mob_id);
    let pkts = request_skill(&mut w_in, 30);
    let _ = land_skill(&mut w_in, skill_started_hit_time(&pkts));
    assert!(w_in.entity_hp(w_in.mob_id) < hp_in, "38° off back axis must count as behind");

    let mut w_out = build_world(
        "blow_backstab_52deg",
        WorldSpec {
            equipped: &[(DAGGER_ID, 7)],
            skills: &[(30, 6)],
            player_x: MOB_X - 23,
            seed: seed_with_first_roll(|roll| roll >= 0.03),
            ..base_spec()
        },
    );
    let _ = w_out
        .state
        .hot_world
        .set_position(w_out.player_id, (MOB_X - 23) as f32, (WORLD_Y - 30) as f32, WORLD_Z as f32);
    let hp_out = w_out.entity_hp(w_out.mob_id);
    let pkts = request_skill(&mut w_out, 30);
    let _ = land_skill(&mut w_out, skill_started_hit_time(&pkts));
    assert_eq!(w_out.entity_hp(w_out.mob_id), hp_out, "52° off back axis must count as side (<=3% cap)");

    // --- 3c. Backstab front positive control: low roll (< 0.02) CAN land on the 3% cap. ---
    let mut w_low = build_world(
        "blow_backstab_front_3pct",
        WorldSpec {
            equipped: &[(DAGGER_ID, 7)],
            skills: &[(30, 6)],
            player_x: MOB_X + 30,
            seed: seed_with_first_roll(|roll| roll < 0.02),
            ..base_spec()
        },
    );
    let hp_low = w_low.entity_hp(w_low.mob_id);
    let pkts = request_skill(&mut w_low, 30);
    let _ = land_skill(&mut w_low, skill_started_hit_time(&pkts));
    assert!(w_low.entity_hp(w_low.mob_id) < hp_low, "Backstab front roll < 0.02 must land on 3% cap");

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
fn blow_dex_crit_80_cap_and_90_deg_front_side_behind_sectors() {
    use l2_c4_rules_core::{base_stat_mod, STAT_DEX};

    // 1. Backstab (30) behind caps at 100% (DEX 40: 1.3 * 1.20 * 70 = 109.2%),
    //    while non-Backstab Mortal Blow (16) behind caps at 80% (DEX 50 pushes uncapped rate > 80%).
    let find_seed_land = |target_lo: f64, target_hi: f64| -> u64 {
        for seed in 1..200_000u64 {
            let mut r = CombatRng::new(seed);
            let roll = r.next_f64();
            if roll >= target_lo && roll < target_hi {
                return seed;
            }
        }
        panic!("no seed in [{target_lo}, {target_hi})");
    };
    let cap_hit_seed = find_seed_land(0.75, 0.795);
    let cap_miss_seed = find_seed_land(0.805, 0.85);
    let mut w_bs_high = build_world(
        "blow_bs_100_hit",
        WorldSpec {
            equipped: &[(DAGGER_ID, 7)],
            skills: &[(30, 6)],
            seed: cap_miss_seed,
            ..base_spec()
        },
    );
    if let Some(s) = w_bs_high.state.sessions.get_mut(&1)
        && let Some(actor) = s.actor.as_mut()
    {
        actor.combat.dex = 40;
    }
    let hp_before = w_bs_high.entity_hp(w_bs_high.mob_id);
    let pkts = request_skill(&mut w_bs_high, 30);
    w_bs_high.state.npc_world.rng = CombatRng::new(cap_miss_seed);
    let _ = land_skill(&mut w_bs_high, skill_started_hit_time(&pkts));
    assert!(
        w_bs_high.entity_hp(w_bs_high.mob_id) < hp_before,
        "Backstab roll in [0.805, 0.85) must land behind (100% rear cap)"
    );

    let mut w_cap_hit = build_world(
        "blow_80_hit",
        WorldSpec {
            equipped: &[(DAGGER_ID, 7)],
            skills: &[(16, 6)],
            seed: cap_hit_seed,
            ..base_spec()
        },
    );
    if let Some(s) = w_cap_hit.state.sessions.get_mut(&1)
        && let Some(actor) = s.actor.as_mut()
    {
        actor.combat.dex = 50;
    }
    let hp_before = w_cap_hit.entity_hp(w_cap_hit.mob_id);
    let pkts = request_skill(&mut w_cap_hit, 16);
    w_cap_hit.state.npc_world.rng = CombatRng::new(cap_hit_seed);
    let _ = land_skill(&mut w_cap_hit, skill_started_hit_time(&pkts));
    assert!(w_cap_hit.entity_hp(w_cap_hit.mob_id) < hp_before, "Mortal Blow roll < 0.80 must land behind");

    let mut w_cap_miss = build_world(
        "blow_80_miss",
        WorldSpec {
            equipped: &[(DAGGER_ID, 7)],
            skills: &[(16, 6)],
            seed: cap_miss_seed,
            ..base_spec()
        },
    );
    if let Some(s) = w_cap_miss.state.sessions.get_mut(&1)
        && let Some(actor) = s.actor.as_mut()
    {
        actor.combat.dex = 50;
    }
    let hp_before = w_cap_miss.entity_hp(w_cap_miss.mob_id);
    let pkts = request_skill(&mut w_cap_miss, 16);
    w_cap_miss.state.npc_world.rng = CombatRng::new(cap_miss_seed);
    let _ = land_skill(&mut w_cap_miss, skill_started_hit_time(&pkts));
    assert_eq!(w_cap_miss.entity_hp(w_cap_miss.mob_id), hp_before, "Mortal Blow roll >= 0.80 must miss behind (80% cap)");

    // 2. Live `apply_blow_damage` DEX-scaled 2x blow crit (without setting SkillSemantic::base_crit_rate).
    // DEX 20 (dex_factor=1.01) -> crit pct = 0.4545% (roll 0.004545).
    // DEX 40 (dex_factor=1.20) -> crit pct = 0.5400% (roll 0.005400).
    let dex20_pct = l2_hot_combat_core::c4_blow_crit_chance_pct(base_stat_mod(STAT_DEX, 20), 45.0) / 100.0;
    let dex40_pct = l2_hot_combat_core::c4_blow_crit_chance_pct(base_stat_mod(STAT_DEX, 40), 45.0) / 100.0;
    assert!(dex40_pct > dex20_pct);
    let mut crit_between_seed = None;
    let mut noncrit_seed = None;
    for seed in 1..200_000u64 {
        let mut r = CombatRng::new(seed);
        let land = r.next_f64();
        let _spread = r.next_f64();
        let crit = r.next_f64();
        if land < 0.50 {
            if crit_between_seed.is_none() && crit > dex20_pct && crit < dex40_pct {
                crit_between_seed = Some(seed);
            }
            if noncrit_seed.is_none() && crit > dex40_pct + 0.05 {
                noncrit_seed = Some(seed);
            }
            if crit_between_seed.is_some() && noncrit_seed.is_some() {
                break;
            }
        }
    }
    let crit_between_seed = crit_between_seed.expect("seed with crit roll between DEX 20 and DEX 40");
    let noncrit_seed = noncrit_seed.expect("seed above DEX 40 crit roll");
    let run_blow_with_dex = |tag: &str, dex: i32, seed: u64| -> (i32, PlayerCombatStats, PlayerActiveCast) {
        let mut w = build_world(
            tag,
            WorldSpec {
                equipped: &[(DAGGER_ID, 7)],
                skills: &[(16, 6)],
                seed,
                ..base_spec()
            },
        );
        if let Some(s) = w.state.sessions.get_mut(&1)
            && let Some(actor) = s.actor.as_mut()
        {
            actor.combat.dex = dex;
        }
        let pkts = request_skill(&mut w, 16);
        let hit_ms = skill_started_hit_time(&pkts);
        let cast = w.session().combat.active_cast.expect("active cast");
        let stats = w.session().actor.as_ref().unwrap().combat;
        w.state.npc_world.rng = CombatRng::new(seed);
        let pkts = land_skill(&mut w, hit_ms);
        (actor_hit_damage(&pkts).expect("landed blow damage"), stats, cast)
    };
    let (d_dex20_no_crit, stats20, cast20) = run_blow_with_dex("blow_dex20_nocrit", 20, crit_between_seed);
    let (d_dex40_crit, _, _) = run_blow_with_dex("blow_dex40_crit", 40, crit_between_seed);
    let (d_dex40_base, _, _) = run_blow_with_dex("blow_dex40_base", 40, noncrit_seed);
    let mut r_probe = CombatRng::new(crit_between_seed);
    let _land = r_probe.next_f64();
    let spread_r = r_probe.next_f64();
    let spread_mul = 1.0 + (2.0 * spread_r.clamp(0.0, 1.0) - 1.0) * (stats20.p_atk_rnd.max(0.0) / 100.0);
    let expected_raw = l2_hot_combat_core::c4_blow_raw_damage(
        stats20.p_atk,
        cast20.power,
        1.0,
        spread_mul,
        stats20.crit_damage_mul,
        1.0,
        0.0,
        stats20.crit_damage_add,
        1.0,
        1.0,
        1.0,
        0.0,
        39.0,
        false,
        false,
    );
    assert_eq!(d_dex20_no_crit, expected_raw.trunc() as i32);
    assert_eq!(
        d_dex40_crit,
        (expected_raw * 2.0).trunc() as i32,
        "DEX 40 must double pre-trunc blow damage on crit roll between DEX 20 and DEX 40 thresholds"
    );
    assert!(d_dex40_crit > d_dex40_base);

    // 3. 90-degree front vs side vs behind ordering in `apply_blow_damage` via Mortal Blow (16)
    // (DEX 20, flat ground): front 40° = 50.5%, side 50° = 55.55%, behind 40° = 65.65%.
    let seed_front_vs_side = find_seed_land(0.515, 0.545);
    let seed_side_vs_behind = find_seed_land(0.575, 0.640);
    let test_pos = |tag: &str, dx: i32, dy: i32, seed: u64| -> bool {
        let mut w = build_world(
            tag,
            WorldSpec {
                equipped: &[(DAGGER_ID, 7)],
                skills: &[(16, 6)],
                player_x: MOB_X + dx,
                seed,
                ..base_spec()
            },
        );
        if let Some(s) = w.state.sessions.get_mut(&1)
            && let Some(actor) = s.actor.as_mut()
        {
            actor.combat.dex = 20;
        }
        let _ = w.state.hot_world.set_position(
            w.player_id,
            (MOB_X + dx) as f32,
            (WORLD_Y + dy) as f32,
            WORLD_Z as f32,
        );
        let hp0 = w.entity_hp(w.mob_id);
        let pkts = request_skill(&mut w, 16);
        let hit_ms = skill_started_hit_time(&pkts);
        w.state.npc_world.rng = CombatRng::new(seed);
        let _ = land_skill(&mut w, hit_ms);
        w.entity_hp(w.mob_id) < hp0
    };
    // Target faces +X (head = 0):
    // (+30, +23) = 37.5° off front axis -> FRONT (50.5%)
    // (+23, +30) = 52.5° off front axis -> SIDE  (55.55%)
    // (-30, +23) = 37.5° off back axis  -> BEHIND (65.65%)
    assert!(!test_pos("sec_front_40", 30, 23, seed_front_vs_side), "front 37.5° misses 51.5-54.5% roll");
    assert!(test_pos("sec_side_50", 23, 30, seed_front_vs_side), "side 52.5° hits 51.5-54.5% roll");
    assert!(!test_pos("sec_side_50_hi", 23, 30, seed_side_vs_behind), "side 52.5° misses 57.5-64% roll");
    assert!(test_pos("sec_behind_40", -30, 23, seed_side_vs_behind), "behind 37.5° hits 57.5-64% roll");

    // 4. 90-degree front vs side vs behind boundary in `combat.rs` normal melee hit resolution
    // (`start_player_melee_swing` -> `position_context` -> `hit_chance`).
    // With accuracy 20 below evasion (30 vs 50): front = 50.85%, side = 61.02%,
    // behind = 66.11% (all unclamped, no global night penalty). Reverting front 90° -> 120° makes (+23, +30) miss!
    let night_now = super::stat_sources::is_game_night_now();
    let _night = super::stat_sources::force_game_night_for_test(night_now);
    let melee_front_ch = hit_chance(
        30.0,
        50.0,
        PositionContext { behind: false, front: true, night: night_now },
        0.0,
    );
    let melee_side_ch = hit_chance(
        30.0,
        50.0,
        PositionContext { behind: false, front: false, night: night_now },
        0.0,
    );
    let melee_behind_ch = hit_chance(
        30.0,
        50.0,
        PositionContext { behind: true, front: false, night: night_now },
        0.0,
    );
    let melee_seed_fs = find_seed_land(melee_front_ch + 0.005, melee_side_ch - 0.005);
    let melee_seed_sb = find_seed_land(melee_side_ch + 0.005, melee_behind_ch - 0.005);
    let test_melee_pos = |tag: &str, dx: i32, dy: i32, seed: u64| -> bool {
        let mut w = build_world(
            tag,
            WorldSpec {
                equipped: &[(DAGGER_ID, 7)],
                player_x: MOB_X + dx,
                mob_evasion: 50.0,
                seed,
                ..base_spec()
            },
        );
        let mob_eff_evasion = l2_hot_combat_core::npc_collective_evasion(1.0, 30, 50.0);
        if let Some(s) = w.state.sessions.get_mut(&1)
            && let Some(actor) = s.actor.as_mut()
        {
            actor.combat.accur = mob_eff_evasion - 20.0;
        }
        let _ = w.state.hot_world.set_position(
            w.player_id,
            (MOB_X + dx) as f32,
            (WORLD_Y + dy) as f32,
            WORLD_Z as f32,
        );
        let hp0 = w.entity_hp(w.mob_id);
        w.state.npc_world.rng = CombatRng::new(seed);
        let (_, hit_at, _) = start_melee_swing(&mut w);
        let mut out = Vec::new();
        tick_combat(&w.world_data, &w.store, &mut w.state, hit_at + 1, &mut out);
        w.entity_hp(w.mob_id) < hp0
    };
    assert!(!test_melee_pos("melee_front_37", 30, 23, melee_seed_fs), "melee front 37.5° misses");
    assert!(test_melee_pos("melee_side_52", 23, 30, melee_seed_fs), "melee side 52.5° hits");
    assert!(!test_melee_pos("melee_side_rear_52", -23, -30, melee_seed_sb), "melee rear-side 52.5° misses");
    assert!(test_melee_pos("melee_behind_37", -30, 23, melee_seed_sb), "melee behind 37.5° hits");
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

    // --- Items: Quiver of Arrow: Grade A (323) needs Crystal: A-Grade (1461) x1. ---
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
    assert!(!ops.contains(&0x48), "Quiver without Crystal: A-Grade must be rejected: {ops:?}");
    assert!(ops.contains(&0x25));
    assert_eq!(speak_text(&pkts).as_deref(), Some("Not enough required items."));
    assert_eq!(w.entity_mp(w.player_id), mp_before);

    let mut w = build_world(
        "item_present",
        WorldSpec {
            carried: &[(CRYSTAL_A_GRADE_ID, 1)],
            skills: &[(323, 1)],
            ..base_spec()
        },
    );
    let pkts = request_skill(&mut w, 323);
    assert!(
        opcodes(&pkts).contains(&0x48),
        "Quiver with Crystal: A-Grade must start: {:?}",
        opcodes(&pkts)
    );
}

// ---------------------------------------------------------------------------
// Audit review-fix coverage: Fake Death vs NPC fights, toggle gear sync,
// createItem landing, basic-action gates and the charge lifecycle.
// ---------------------------------------------------------------------------

fn empty_state(seed: u64) -> WorldState {
    let wall_clock = WallClock::new();
    let start_ms = wall_clock.now_ms();
    WorldState {
        sim: WorldSim::default(),
        sessions: HashMap::new(),
        char_to_conn: HashMap::new(),
        hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
        aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
        npc_world: NpcWorld::new(seed),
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
    }
}

fn test_runtime(w: &CombatWorld) -> GameRuntime {
    GameRuntime {
        opts: GameServerOptions::default(),
        world_data: Arc::clone(&w.world_data),
        store: Arc::clone(&w.store),
        admissions: SessionAdmissionBook::new(),
        state: Mutex::new(empty_state(1)),
        tcp: Mutex::new(None),
        tick_stop: (Mutex::new(false), Condvar::new()),
        perf: Default::default(),
    }
}

fn spawn_test_ground_item(w: &mut CombatWorld, amount: i64) -> u32 {
    let snap = w.state.hot_world.get_entity(w.player_id).unwrap();
    let aoi_radius = w.state.npc_world.aoi_radius;
    let mut out = Vec::new();
    super::ground_items::spawn_ground_item_and_notify(
        &mut w.state,
        Some(1),
        aoi_radius,
        1060,
        "Lesser Healing Potion".to_string(),
        amount,
        0,
        true,
        5.0,
        f64_to_i32(f64::from(snap.x)),
        f64_to_i32(f64::from(snap.y)),
        f64_to_i32(f64::from(snap.z)),
        &mut out,
    )
}

fn item_row_id(w: &CombatWorld, self_id: u32) -> i64 {
    let char_id = w.player_id as i64;
    w.store
        .lock()
        .unwrap()
        .character_by_id(char_id)
        .unwrap()
        .items
        .iter()
        .find(|item| item.self_id == self_id)
        .unwrap_or_else(|| panic!("missing item {self_id}"))
        .id
}

/// Arms a spawned NPC as a hostile auto-aggro candidate for the #427 agg sweep.
fn arm_hostile_aggro(w: &mut CombatWorld, npc_id: u32, extra_flags: u32) {
    let snap = w.state.hot_world.get_entity(npc_id).expect("npc snapshot");
    let _ = w
        .state
        .hot_world
        .set_flags(npc_id, snap.flags | FLAG_HOSTILE | extra_flags);
    assert!(w.state.hot_world.set_aggro_state(npc_id, 500.0, 0));
}

#[test]
fn fake_death_ends_npc_fight_and_blocks_npc_damage() {
    let mut w = build_world(
        "fake_death_npc_fight",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(60, 1)],
            hp_fraction: 0.5,
            ..base_spec()
        },
    );
    let now = w.state.wall_clock.now_ms();
    let mut out = Vec::new();
    super::combat::enter_npc_combat(&mut w.state, w.mob_id, w.player_id, now, &mut out);
    assert!(
        w.state.npc_world.npcs.get(&w.mob_id).and_then(|n| n.combat.as_ref()).is_some(),
        "NPC fight must start"
    );
    // A landed NPC hit is queued against the player (the pre-fix M1 path).
    let hit_at = now + 1500;
    if let Some(npc) = w.state.npc_world.npcs.get_mut(&w.mob_id) {
        if let Some(combat) = npc.combat.as_mut() {
            combat.pending_hit = Some(super::npc_world::NpcPendingHit {
                target_id: w.player_id,
                hit_at_ms: hit_at,
                damage: 50,
                landed: true,
                critical: false,
                reflected: 0,
            });
        }
    }
    let hp_before = w.entity_hp(w.player_id);

    // Fake Death ends the NPC fight immediately; the pending hit never lands.
    let pkts = request_skill(&mut w, 60);
    assert!(opcodes(&pkts).contains(&0x2f), "Fake Death ChangeWaitType: {:?}", opcodes(&pkts));
    assert!(has_toggle_effect(&w, 60));
    assert!(
        w.state.npc_world.npcs.get(&w.mob_id).and_then(|n| n.combat.as_ref()).is_none(),
        "Fake Death ends the NPC fight"
    );
    assert!(!w.state.npc_world.active_combat_set.contains(&w.mob_id));
    for step in 0..10 {
        let mut out = Vec::new();
        tick_combat(&w.world_data, &w.store, &mut w.state, hit_at + step * 300, &mut out);
    }
    assert_eq!(
        w.entity_hp(w.player_id),
        hp_before,
        "queued NPC hit must not land on a fake-dead player"
    );

    // Defense in depth: a forced damage path refuses fake-dead targets.
    let mut out = Vec::new();
    let dealt = super::combat::apply_damage_with_stats(
        &w.world_data,
        &w.store,
        &mut w.state,
        w.mob_id,
        w.player_id,
        50,
        hit_at + 5_000,
        &mut out,
    );
    assert_eq!(dealt, 0, "apply_damage_to_player skips fake-dead targets");
    assert_eq!(w.entity_hp(w.player_id), hp_before);

    // Defense in depth: a new fight cannot be started against a fake-dead actor
    // (aggro sweep, social assist, guard and DoT paths all go through
    // enter_npc_combat); a stale fight forced while fake-dead is ended by the
    // NPC tick without hitting.
    let now_forced = w.state.wall_clock.now_ms();
    let mut out = Vec::new();
    super::combat::enter_npc_combat(&mut w.state, w.mob_id, w.player_id, now_forced, &mut out);
    assert!(
        w.state.npc_world.npcs.get(&w.mob_id).and_then(|n| n.combat.as_ref()).is_none(),
        "Fake Death prevents a new NPC fight"
    );
    if let Some(npc) = w.state.npc_world.npcs.get_mut(&w.mob_id) {
        npc.state_run = true;
        npc.state_attack = true;
        npc.combat = Some(super::npc_world::NpcCombatState {
            target_id: w.player_id,
            combat_start_at_ms: now_forced,
            combat_active_at_ms: now_forced,
            swing_end_ms: 0,
            unreachable_since_ms: None,
            pending_hit: Some(super::npc_world::NpcPendingHit {
                target_id: w.player_id,
                hit_at_ms: now_forced + 1_500,
                damage: 50,
                landed: true,
                critical: false,
                reflected: 0,
            }),
        });
    }
    w.state.npc_world.register_combat_npc(w.mob_id);
    for step in 0..6 {
        let mut out = Vec::new();
        tick_combat(
            &w.world_data,
            &w.store,
            &mut w.state,
            now_forced + 1_100 + step * 300,
            &mut out,
        );
    }
    assert!(
        w.state.npc_world.npcs.get(&w.mob_id).and_then(|n| n.combat.as_ref()).is_none(),
        "NPC tick ends a fake-dead target's fight"
    );
    assert_eq!(w.entity_hp(w.player_id), hp_before);

    // Fake Death OFF: a fresh NPC fight resumes and its hit lands again.
    let pkts = request_skill(&mut w, 60);
    assert!(!has_toggle_effect(&w, 60));
    assert!(revive_ids(&pkts).contains(&(w.player_id as i32)));
    let now_off = w.state.wall_clock.now_ms();
    let mut out = Vec::new();
    super::combat::enter_npc_combat(&mut w.state, w.mob_id, w.player_id, now_off, &mut out);
    if let Some(npc) = w.state.npc_world.npcs.get_mut(&w.mob_id) {
        if let Some(combat) = npc.combat.as_mut() {
            combat.pending_hit = Some(super::npc_world::NpcPendingHit {
                target_id: w.player_id,
                hit_at_ms: now_off + 1_500,
                damage: 50,
                landed: true,
                critical: false,
                reflected: 0,
            });
        }
    }
    let mut out = Vec::new();
    tick_combat(&w.world_data, &w.store, &mut w.state, now_off + 2_000, &mut out);
    assert!(
        w.entity_hp(w.player_id) < hp_before,
        "NPC hits resume after Fake Death OFF ({} -> {})",
        hp_before,
        w.entity_hp(w.player_id)
    );
}

#[test]
fn silent_move_toggle_suppresses_aggro_sweep() {
    // Silent Move (221) is a toggle whose effect carries `silentMoving` as a
    // boolean stat; the #427 aggro sweep must treat it like the C4 silent state.
    let mut w = build_world(
        "silent_move_aggro",
        WorldSpec {
            skills: &[(221, 1)],
            ..base_spec()
        },
    );
    let mob_id = w.mob_id;
    let now = w.state.wall_clock.now_ms();
    arm_hostile_aggro(&mut w, mob_id, 0);
    let pkts = request_skill(&mut w, 221);
    assert!(has_toggle_effect(&w, 221), "Silent Move toggle active: {:?}", opcodes(&pkts));

    // Sweep with Silent Move on: the hostile NPC must not auto-aggro the actor.
    for step in 0..3 {
        let mut out = Vec::new();
        tick_combat(
            &w.world_data,
            &w.store,
            &mut w.state,
            now + 10_000 + step * 1_000,
            &mut out,
        );
    }
    assert!(
        w.state.npc_world.npcs.get(&mob_id).and_then(|n| n.combat.as_ref()).is_none(),
        "Silent Move toggle must suppress the 1 Hz aggro sweep"
    );

    // Off: the next sweep engages normally (positive control: the same hostile
    // NPC and position start a fight once stealth ends).
    let pkts = request_skill(&mut w, 221);
    assert!(!has_toggle_effect(&w, 221), "Silent Move off: {:?}", opcodes(&pkts));
    let mut out = Vec::new();
    tick_combat(&w.world_data, &w.store, &mut w.state, now + 14_000, &mut out);
    assert_eq!(
        w.state
            .npc_world
            .npcs
            .get(&mob_id)
            .and_then(|n| n.combat.as_ref())
            .map(|c| c.target_id),
        Some(w.player_id),
        "aggro sweep engages after Silent Move is turned off"
    );
}

#[test]
fn fake_death_excludes_aggro_and_social_aggro() {
    let mut w = build_world(
        "fake_death_aggro",
        WorldSpec {
            skills: &[(60, 1)],
            mob_clan: "Goblin",
            spawn_helper: true,
            ..base_spec()
        },
    );
    let mob_id = w.mob_id;
    let helper_id = w.helper_id.expect("helper spawned");
    let player_id = w.player_id;
    // Arm the primary as a hostile raid boss: raid bosses see through Silent
    // Move, but Fake Death must still remove the actor from aggro candidates.
    arm_hostile_aggro(&mut w, mob_id, FLAG_RAID_BOSS);
    let now = w.state.wall_clock.now_ms();
    let pkts = request_skill(&mut w, 60);
    assert!(has_toggle_effect(&w, 60), "Fake Death active: {:?}", opcodes(&pkts));

    // Repeated sweeps never start a new fight while Fake Death is on.
    for step in 0..4 {
        let mut out = Vec::new();
        tick_combat(
            &w.world_data,
            &w.store,
            &mut w.state,
            now + 10_000 + step * 1_000,
            &mut out,
        );
    }
    assert!(
        w.state.npc_world.npcs.get(&mob_id).and_then(|n| n.combat.as_ref()).is_none(),
        "fake-dead player must not be auto-aggroed by any sweep"
    );
    assert!(
        w.state.npc_world.npcs.get(&helper_id).and_then(|n| n.combat.as_ref()).is_none(),
        "fake-dead player must not pull social-assist helpers"
    );

    // Direct defense: enter_npc_combat and social assist both refuse a fake-dead target.
    let mut out = Vec::new();
    super::combat::enter_npc_combat(&mut w.state, mob_id, player_id, now + 15_000, &mut out);
    super::combat::notify_social_aggro(
        &mut w.state,
        mob_id,
        player_id,
        now + 15_000,
        &mut out,
    );
    assert!(
        w.state.npc_world.npcs.get(&mob_id).and_then(|n| n.combat.as_ref()).is_none(),
        "fake-dead player cannot be pulled into a new fight"
    );
    assert!(
        w.state.npc_world.npcs.get(&helper_id).and_then(|n| n.combat.as_ref()).is_none(),
        "social aggro skips a fake-dead attacker"
    );

    // Off: the next sweep engages the hostile actor and social assist joins with
    // the same-clan helper.
    let pkts = request_skill(&mut w, 60);
    assert!(!has_toggle_effect(&w, 60), "Fake Death off: {:?}", opcodes(&pkts));
    let mut out = Vec::new();
    tick_combat(&w.world_data, &w.store, &mut w.state, now + 16_000, &mut out);
    assert_eq!(
        w.state
            .npc_world
            .npcs
            .get(&mob_id)
            .and_then(|n| n.combat.as_ref())
            .map(|c| c.target_id),
        Some(player_id),
        "aggro sweep resumes after Fake Death is turned off"
    );
    let mut out = Vec::new();
    super::combat::notify_social_aggro(
        &mut w.state,
        mob_id,
        player_id,
        now + 16_100,
        &mut out,
    );
    assert_eq!(
        w.state
            .npc_world
            .npcs
            .get(&helper_id)
            .and_then(|n| n.combat.as_ref())
            .map(|c| c.target_id),
        Some(player_id),
        "social assist joins after Fake Death is turned off"
    );
}

#[test]
fn toggle_equipment_sync_drops_invalid_toggles() {
    // Fist Fury (222) requires DualFist; swapping it out drops the toggle.
    let mut w = build_world(
        "sync_fist_fury",
        WorldSpec {
            equipped: &[(DUAL_FIST_ID, 14)],
            carried: &[(SWORD_ID, 1)],
            skills: &[(222, 1)],
            hp_fraction: 0.5,
            ..base_spec()
        },
    );
    let pkts = request_skill(&mut w, 222);
    assert!(has_toggle_effect(&w, 222), "Fist Fury active with DualFist: {:?}", opcodes(&pkts));
    let char_id = w.player_id as i64;
    let dual_id = item_row_id(&w, DUAL_FIST_ID);
    let sword_id = item_row_id(&w, SWORD_ID);
    {
        let mut st = w.store.lock().unwrap();
        st.apply_equip_changes(
            char_id,
            &[
                EquipStateChange {
                    item_id: dual_id,
                    equipped: false,
                    slot: 0,
                },
                EquipStateChange {
                    item_id: sword_id,
                    equipped: true,
                    slot: 7,
                },
            ],
        )
        .unwrap();
    }
    let mut out = Vec::new();
    super::items::refresh_actor_equipment_and_stats(
        &w.world_data, &w.store, &mut w.state, 1, true, true, true, &mut out,
    );
    let pkts = packets_of(&out);
    assert!(!has_toggle_effect(&w, 222), "Fist Fury dropped after the DualFist is swapped out");
    assert!(w.session().toggle_states.is_empty());
    assert!((mods_now(&w).p_atk_spd_mul - 1.0).abs() < 1e-9, "Fist Fury attack-speed bonus reverted");
    assert!(!opcodes(&pkts).contains(&0x25), "equipment sync sends no ActionFailed: {:?}", opcodes(&pkts));
    assert!(pkts.iter().any(|p| p[0] == 0x7f), "AbnormalStatusUpdate after sync removal: {:?}", opcodes(&pkts));
    assert!(pkts.iter().any(|p| p[0] == 0x04), "UserInfo after sync removal");

    // Shield Fortress (322) requires a shield; an unrelated weapon swap keeps it.
    let mut w = build_world(
        "sync_shield_fortress",
        WorldSpec {
            equipped: &[(SWORD_ID, 7), (LEATHER_SHIELD_ID, 8)],
            carried: &[(DAGGER_ID, 1)],
            skills: &[(322, 1)],
            ..base_spec()
        },
    );
    let pkts = request_skill(&mut w, 322);
    assert!(has_toggle_effect(&w, 322), "Shield Fortress active with shield: {:?}", opcodes(&pkts));
    assert!((mods_now(&w).s_def_add - 446.0).abs() < 1e-9);
    let char_id = w.player_id as i64;
    let sword_id = item_row_id(&w, SWORD_ID);
    let dagger_id = item_row_id(&w, DAGGER_ID);
    let shield_id = item_row_id(&w, LEATHER_SHIELD_ID);
    {
        let mut st = w.store.lock().unwrap();
        st.apply_equip_changes(
            char_id,
            &[
                EquipStateChange {
                    item_id: sword_id,
                    equipped: false,
                    slot: 0,
                },
                EquipStateChange {
                    item_id: dagger_id,
                    equipped: true,
                    slot: 7,
                },
            ],
        )
        .unwrap();
    }
    let mut out = Vec::new();
    super::items::refresh_actor_equipment_and_stats(
        &w.world_data, &w.store, &mut w.state, 1, true, true, true, &mut out,
    );
    assert!(
        has_toggle_effect(&w, 322),
        "Shield Fortress survives an unrelated weapon swap: {:?}",
        opcodes(&packets_of(&out))
    );
    {
        let mut st = w.store.lock().unwrap();
        st.apply_equip_changes(
            char_id,
            &[EquipStateChange {
                item_id: shield_id,
                equipped: false,
                slot: 0,
            }],
        )
        .unwrap();
    }
    let mut out = Vec::new();
    super::items::refresh_actor_equipment_and_stats(
        &w.world_data, &w.store, &mut w.state, 1, true, true, true, &mut out,
    );
    let pkts = packets_of(&out);
    assert!(!has_toggle_effect(&w, 322), "Shield Fortress dropped when the shield is removed");
    assert!(w.session().toggle_states.is_empty());
    assert!(mods_now(&w).s_def_add.abs() < 1e-9, "Shield Fortress defence bonus reverted");
    assert!(!opcodes(&pkts).contains(&0x25), "shield sync sends no ActionFailed: {:?}", opcodes(&pkts));
}

#[test]
fn create_item_quiver_recipes_consume_crystal_and_create_arrows() {
    // Quiver of Arrow: Grade A (323): 1 Crystal: A-Grade (1461) -> weighted
    // 450 (30%) / 900 (50%) / 1800 (20%) Mithril Arrows (1344). Grade S (324):
    // 1 Crystal: S Grade (1462) -> 650 Shining Arrows (1345).
    let mut w = build_world(
        "create_item_quiver",
        WorldSpec {
            carried: &[(CRYSTAL_A_GRADE_ID, 1)],
            skills: &[(323, 1)],
            ..base_spec()
        },
    );
    let pkts = request_skill(&mut w, 323);
    assert!(
        opcodes(&pkts).contains(&0x48),
        "Quiver with Crystal: A-Grade must start: {:?}",
        opcodes(&pkts)
    );
    let hit_ms = skill_started_hit_time(&pkts);
    let pkts = land_skill(&mut w, hit_ms);
    let items = {
        let st = w.store.lock().unwrap();
        st.character_by_id(w.player_id as i64).unwrap().items
    };
    assert!(
        items.iter().all(|item| item.self_id != CRYSTAL_A_GRADE_ID),
        "Crystal: A-Grade (1461) material must be consumed"
    );
    let created = items
        .iter()
        .find(|item| item.self_id == MITHRIL_ARROW_ID)
        .expect("Mithril Arrow (1344) created");
    assert!(
        matches!(created.amount, 450 | 900 | 1800),
        "Quiver A (323) must roll 450/900/1800 Mithril Arrows, got {}",
        created.amount
    );
    let ops = opcodes(&pkts);
    assert!(ops.contains(&0x1b), "ItemsList after material consume/create: {ops:?}");
    assert!(ops.contains(&0x04), "UserInfo after award: {ops:?}");
    assert!(ops.contains(&0x0e), "StatusUpdate at landing/load: {ops:?}");
    // C4/JS ordering: consume ItemsList -> load StatusUpdate -> UserInfo -> award ItemsList.
    let first_items = ops.iter().position(|&op| op == 0x1b).expect("consume ItemsList");
    let user_info = ops.iter().position(|&op| op == 0x04).expect("UserInfo");
    let award_items = ops.iter().rposition(|&op| op == 0x1b).expect("award ItemsList");
    assert!(first_items < user_info && user_info < award_items, "ItemsList -> UserInfo -> ItemsList: {ops:?}");
    assert!(first_items < award_items && ops[first_items..user_info].contains(&0x0e), "load StatusUpdate between consume and award: {ops:?}");

    // Mid-cast material loss: C4 split MP charges mpConsume1 (20% = 26) at cast start
    // (0x48), and the landing re-checks the material before charging mpConsume2 (80% = 104),
    // so the cast fails with ActionFailed without charging mpConsume2 or creating a product.
    let mut w = build_world(
        "create_item_mid_cast_loss",
        WorldSpec {
            carried: &[(CRYSTAL_A_GRADE_ID, 1)],
            skills: &[(323, 1)],
            ..base_spec()
        },
    );
    let player_id = w.player_id;
    let mp_before = w.entity_mp(player_id);
    let pkts = request_skill(&mut w, 323);
    assert!(opcodes(&pkts).contains(&0x48), "cast starts with material present");
    let mp_after_start = w.entity_mp(player_id);
    assert!(
        ((mp_before - mp_after_start) - 26.0).abs() < 0.01,
        "Quiver A (323) must spend mpConsume1=26 at cast start: before={mp_before}, after_start={mp_after_start}"
    );
    let land_at = w
        .session()
        .combat
        .active_cast
        .as_ref()
        .expect("active createItem cast")
        .land_at_ms;
    let row_id = item_row_id(&w, CRYSTAL_A_GRADE_ID);
    assert!(
        w.store
            .lock()
            .unwrap()
            .consume_item(player_id as i64, row_id, 1, true)
            .is_ok(),
        "material removed mid-cast"
    );
    let mut out = Vec::new();
    tick_combat(&w.world_data, &w.store, &mut w.state, land_at, &mut out);
    let pkts = packets_of(&out);
    let ops = opcodes(&pkts);
    assert_eq!(ops.iter().filter(|&&op| op == 0x25).count(), 1, "missing material at landing fails: {ops:?}");
    assert!(!ops.contains(&0x04) && !ops.contains(&0x1b), "no award packets: {ops:?}");
    assert_eq!(w.entity_mp(player_id), mp_after_start, "mpConsume2 must not be spent when material vanished");
    let items = w.store.lock().unwrap().character_by_id(player_id as i64).unwrap().items;
    assert!(items.iter().all(|item| item.self_id != MITHRIL_ARROW_ID), "no Mithril Arrow created");
}

#[test]
fn basic_actions_gated_by_fake_death_and_stun() {
    let mut w = build_world(
        "basic_action_gates",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(60, 1)],
            hp_fraction: 0.5,
            ..base_spec()
        },
    );
    let rt = test_runtime(&w);
    let ground1 = spawn_test_ground_item(&mut w, 1);
    let ground2 = spawn_test_ground_item(&mut w, 1);

    // Positive controls: an unimpaired actor can sit/stand, toggle gait, use
    // ChangeWaitType, social action, select a target and pick up a ground item.
    let mut out = Vec::new();
    rt.on_action_use_request(&mut w.state, 1, 0x00, false, &mut out);
    assert!(change_wait_types(&packets_of(&out)).contains(&0), "normal sit");
    assert!(w.session().actor.as_ref().unwrap().seated);
    let mut out = Vec::new();
    rt.on_action_use_request(&mut w.state, 1, 0x00, false, &mut out);
    assert!(change_wait_types(&packets_of(&out)).contains(&1), "normal stand");
    let mut out = Vec::new();
    rt.on_action_use_request(&mut w.state, 1, 0x01, false, &mut out);
    assert!(packets_of(&out).iter().any(|p| p[0] == 0x2e), "normal walk/run toggle");
    let mut out = Vec::new();
    rt.on_action_use_request(&mut w.state, 1, 0x01, false, &mut out);
    let mut out = Vec::new();
    rt.on_change_wait_type(&mut w.state, 1, 0, &mut out);
    assert!(change_wait_types(&packets_of(&out)).contains(&0), "normal ChangeWaitType sit");
    let mut out = Vec::new();
    rt.on_change_wait_type(&mut w.state, 1, 1, &mut out);
    let mut out = Vec::new();
    rt.on_social_action(&mut w.state, 1, 2, &mut out);
    assert!(packets_of(&out).iter().any(|p| p[0] == 0x2d), "normal social action");
    // Selection: clear the fixture's initial target so the click selects instead
    // of starting a melee swing (second click attacks in C4).
    let mut out = Vec::new();
    rt.on_dest_cancel(&mut w.state, 1, &mut out);
    assert_eq!(w.session().target_id, None);
    let mut out = Vec::new();
    rt.on_action(&mut w.state, 1, w.mob_id as i32, &mut out);
    assert_eq!(w.session().target_id, Some(w.mob_id as i32), "normal select");
    assert!(!opcodes(&packets_of(&out)).contains(&0x25), "normal select succeeds: {:?}", opcodes(&packets_of(&out)));
    let mut out = Vec::new();
    rt.on_action(&mut w.state, 1, ground1 as i32, &mut out);
    assert!(!w.state.ground_items.contains(ground1), "normal pickup: {:?}", opcodes(&packets_of(&out)));

    // Fake Death blocks every basic action with ActionFailed only.
    let pkts = request_skill(&mut w, 60);
    assert!(has_toggle_effect(&w, 60), "Fake Death active: {:?}", opcodes(&pkts));
    let selected = w.session().target_id;
    let mut out = Vec::new();
    rt.on_action_use_request(&mut w.state, 1, 0x00, false, &mut out);
    assert_eq!(opcodes(&packets_of(&out)), vec![0x25], "fake-dead sit rejected");
    assert!(!w.session().actor.as_ref().unwrap().seated);
    let mut out = Vec::new();
    rt.on_action_use_request(&mut w.state, 1, 0x01, false, &mut out);
    assert_eq!(opcodes(&packets_of(&out)), vec![0x25], "fake-dead walk/run rejected");
    let mut out = Vec::new();
    rt.on_change_wait_type(&mut w.state, 1, 0, &mut out);
    assert_eq!(opcodes(&packets_of(&out)), vec![0x25], "fake-dead ChangeWaitType rejected");
    let mut out = Vec::new();
    rt.on_social_action(&mut w.state, 1, 2, &mut out);
    assert_eq!(opcodes(&packets_of(&out)), vec![0x25], "fake-dead social action rejected");
    let mut out = Vec::new();
    rt.on_action(&mut w.state, 1, w.mob_id as i32, &mut out);
    assert_eq!(opcodes(&packets_of(&out)), vec![0x25], "fake-dead select rejected");
    assert_eq!(w.session().target_id, selected);
    let mut out = Vec::new();
    rt.on_action(&mut w.state, 1, ground2 as i32, &mut out);
    assert_eq!(opcodes(&packets_of(&out)), vec![0x25], "fake-dead pickup rejected");
    assert!(w.state.ground_items.contains(ground2), "ground item stays while fake-dead");
    let mut out = Vec::new();
    rt.on_move_to_location(&mut w.state, 1, MOB_X + 100, WORLD_Y, WORLD_Z, &mut out);
    assert_eq!(opcodes(&packets_of(&out)), vec![0x25], "fake-dead move rejected");

    // Fake Death OFF restores every basic action.
    let pkts = request_skill(&mut w, 60);
    assert!(!has_toggle_effect(&w, 60));
    assert!(revive_ids(&pkts).contains(&(w.player_id as i32)));
    let mut out = Vec::new();
    rt.on_action_use_request(&mut w.state, 1, 0x00, false, &mut out);
    assert!(change_wait_types(&packets_of(&out)).contains(&0), "sit works after Fake Death OFF");
    let mut out = Vec::new();
    rt.on_action_use_request(&mut w.state, 1, 0x00, false, &mut out);
    let mut out = Vec::new();
    rt.on_dest_cancel(&mut w.state, 1, &mut out);
    let mut out = Vec::new();
    rt.on_action(&mut w.state, 1, w.mob_id as i32, &mut out);
    assert_eq!(w.session().target_id, Some(w.mob_id as i32), "select works after Fake Death OFF");
    let mut out = Vec::new();
    rt.on_action(&mut w.state, 1, ground2 as i32, &mut out);
    assert!(!w.state.ground_items.contains(ground2), "pickup works after Fake Death OFF");

    // Control impairment (Stun) blocks the same basic actions.
    let mut w = build_world(
        "basic_action_stun",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            ..base_spec()
        },
    );
    let rt = test_runtime(&w);
    let ground = spawn_test_ground_item(&mut w, 1);
    let stun = super::effects::ActiveEffect {
        key: "stun".to_string(),
        id: 100,
        level: 1,
        name: "Stun".to_string(),
        kind: l2_hot_combat_core::EffectKind::Debuff,
        category: "stun".to_string(),
        stack_family: None,
        stack_order: 1.0,
        dispellable: true,
        toggle: false,
        stats: vec![],
        conditional_stats: vec![],
        bool_stats: vec![],
        dot: None,
        hot: None,
        mana_dot: None,
        mana_hot: None,
        source_id: 0,
        source_playable: false,
        expires_at_ms: None,
        sequence: 1,
    };
    w.state.sessions.get_mut(&1).unwrap().effects.push(stun);
    let mut out = Vec::new();
    rt.on_action_use_request(&mut w.state, 1, 0x00, false, &mut out);
    assert_eq!(opcodes(&packets_of(&out)), vec![0x25], "stunned sit rejected");
    let mut out = Vec::new();
    rt.on_action_use_request(&mut w.state, 1, 0x01, false, &mut out);
    assert_eq!(opcodes(&packets_of(&out)), vec![0x25], "stunned walk/run rejected");
    let mut out = Vec::new();
    rt.on_change_wait_type(&mut w.state, 1, 0, &mut out);
    assert_eq!(opcodes(&packets_of(&out)), vec![0x25], "stunned ChangeWaitType rejected");
    let mut out = Vec::new();
    rt.on_social_action(&mut w.state, 1, 2, &mut out);
    assert_eq!(opcodes(&packets_of(&out)), vec![0x25], "stunned social action rejected");
    let selected_before = w.session().target_id;
    let mut out = Vec::new();
    rt.on_action(&mut w.state, 1, w.mob_id as i32, &mut out);
    assert_eq!(opcodes(&packets_of(&out)), vec![0x25], "stunned select rejected");
    assert_eq!(w.session().target_id, selected_before, "stunned select keeps the old target");
    let mut out = Vec::new();
    rt.on_action(&mut w.state, 1, ground as i32, &mut out);
    assert_eq!(opcodes(&packets_of(&out)), vec![0x25], "stunned pickup rejected");
    assert!(w.state.ground_items.contains(ground));
    let mut out = Vec::new();
    rt.on_move_to_location(&mut w.state, 1, MOB_X + 100, WORLD_Y, WORLD_Z, &mut out);
    assert_eq!(opcodes(&packets_of(&out)), vec![0x25], "stunned move rejected");

    // Positive control: after the stun ends, the same actions are accepted.
    w.state.sessions.get_mut(&1).unwrap().effects.clear();
    let mut out = Vec::new();
    rt.on_action_use_request(&mut w.state, 1, 0x00, false, &mut out);
    assert!(change_wait_types(&packets_of(&out)).contains(&0), "sit works after stun expires");
    let mut out = Vec::new();
    rt.on_action(&mut w.state, 1, ground as i32, &mut out);
    assert!(!w.state.ground_items.contains(ground), "pickup works after stun expires");
    // Stand up again: movement from a seated posture is rejected by the posture guard.
    let mut out = Vec::new();
    rt.on_action_use_request(&mut w.state, 1, 0x00, false, &mut out);
    assert!(!w.session().actor.as_ref().unwrap().seated);
    let mut out = Vec::new();
    rt.on_move_to_location(&mut w.state, 1, MOB_X + 100, WORLD_Y, WORLD_Z, &mut out);
    assert!(opcodes(&packets_of(&out)).contains(&0x01), "move works after stun expires: {:?}", opcodes(&packets_of(&out)));
}

#[test]
fn charge_expiry_and_death_clear_emit_etc_status_update() {
    // 10-minute expiry: Focus Sonic (8) grants one charge; after 600 s the stack
    // clears, reports EtcStatusUpdate(0), and Sonic Blaster (6) is uncharged again.
    let mut w = build_world(
        "charge_expiry",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(8, 1), (6, 1)],
            ..base_spec()
        },
    );
    let pkts = request_skill(&mut w, 8);
    assert!(opcodes(&pkts).contains(&0x48), "Focus Sonic must start");
    let hit_ms = skill_started_hit_time(&pkts);
    let pkts = land_skill(&mut w, hit_ms);
    assert_eq!(etc_charges(&pkts), Some(1), "Focus Sonic grants 1 charge with EtcStatusUpdate");
    let expiry = w.session().charges_expire_at_ms;
    assert!(expiry > 0, "granted charge stack records a 10-minute deadline");
    let pkts = tick_at(&mut w, expiry + 10);
    assert_eq!(etc_charges(&pkts), Some(0), "10-minute stack expiry reports EtcStatusUpdate(0)");
    assert_eq!(w.session().charges, 0);
    let pkts = request_skill(&mut w, 6);
    assert!(!opcodes(&pkts).contains(&0x48), "expired charges must reject Sonic Blaster");
    assert_eq!(speak_text(&pkts).as_deref(), Some("Not enough charges."));

    // Death clears charges immediately (Die.js ChargeLifecycle.clear) and reports it.
    let mut w = build_world(
        "charge_death",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(8, 1)],
            ..base_spec()
        },
    );
    let pkts = request_skill(&mut w, 8);
    let hit_ms = skill_started_hit_time(&pkts);
    let _ = land_skill(&mut w, hit_ms);
    assert_eq!(w.session().charges, 1);
    let mut out = Vec::new();
    let now = w.state.wall_clock.now_ms();
    super::combat::apply_damage_with_stats(
        &w.world_data,
        &w.store,
        &mut w.state,
        w.mob_id,
        w.player_id,
        100_000,
        now + 10,
        &mut out,
    );
    let pkts = packets_of(&out);
    assert_eq!(w.session().charges, 0, "death clears charges");
    assert_eq!(etc_charges(&pkts), Some(0), "death charge clear emits EtcStatusUpdate(0)");
    assert!(pkts.iter().any(|p| p[0] == 0x06), "Die still sent: {:?}", opcodes(&pkts));
}

// ---------------------------------------------------------------------------
// #277: toggle skill lifecycle (activate/deactivate, drain, flags, relogin)
// ---------------------------------------------------------------------------

fn change_wait_types(pkts: &[Vec<u8>]) -> Vec<i32> {
    pkts.iter()
        .filter(|p| p[0] == 0x2f)
        .map(|p| {
            let mut r = PacketReader::new(p);
            assert_eq!(r.opcode(), Some(0x2f));
            let _actor = r.read_d().unwrap();
            r.read_d().unwrap()
        })
        .collect()
}

fn revive_ids(pkts: &[Vec<u8>]) -> Vec<i32> {
    pkts.iter()
        .filter(|p| p[0] == 0x07)
        .map(|p| PacketReader::new(p).read_d().unwrap())
        .collect()
}

fn abnormal_effect_ids(pkts: &[Vec<u8>]) -> Vec<i32> {
    let Some(pkt) = pkts.iter().rev().find(|p| p[0] == 0x7f) else {
        return Vec::new();
    };
    let mut r = PacketReader::new(pkt);
    assert_eq!(r.opcode(), Some(0x7f));
    let count = r.read_h().unwrap();
    let mut ids = Vec::new();
    for _ in 0..count {
        ids.push(r.read_d().unwrap());
        let _level = r.read_h().unwrap();
        let _duration = r.read_d().unwrap();
    }
    ids
}

fn tick_at(w: &mut CombatWorld, at_ms: u64) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    tick_effects(&w.world_data, &w.store, &mut w.state, at_ms, true, &mut out);
    packets_of(&out)
}

fn mods_now(w: &CombatWorld) -> l2_hot_combat_core::EffectStatModifiers {
    super::effects::compute_modifiers(&w.session().effects, w.state.wall_clock.now_ms())
}

fn has_toggle_effect(w: &CombatWorld, skill_id: u32) -> bool {
    w.session().effects.iter().any(|e| e.id == skill_id && e.toggle)
}

fn set_hp(w: &mut CombatWorld, hp: f32) {
    let snap = w.state.hot_world.get_entity(w.player_id).unwrap();
    w.state
        .hot_world
        .set_vitals(w.player_id, hp, snap.max_hp, snap.mp, snap.max_mp, snap.cp, snap.max_cp);
}

fn set_mp(w: &mut CombatWorld, mp: f32) {
    let snap = w.state.hot_world.get_entity(w.player_id).unwrap();
    w.state
        .hot_world
        .set_vitals(w.player_id, snap.hp, snap.max_hp, mp, snap.max_mp, snap.cp, snap.max_cp);
}

#[test]
fn relax_toggle_sits_drains_mp_and_stops_on_full_hp_or_standing() {
    let mut w = build_world(
        "toggle_relax",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(226, 1)],
            hp_fraction: 0.5,
            ..base_spec()
        },
    );
    let max_hp = w.state.hot_world.get_entity(w.player_id).unwrap().max_hp;
    let mp_before = w.entity_mp(w.player_id);

    // Standing caster: Relax sits the body and applies its toggle effect (no cast).
    let pkts = request_skill(&mut w, 226);
    assert!(
        !opcodes(&pkts).contains(&0x48),
        "toggle must not start a cast, got {:?}",
        opcodes(&pkts)
    );
    assert!(w.session().actor.as_ref().unwrap().seated, "Relax sits the caster");
    assert!(
        change_wait_types(&pkts).contains(&0),
        "sit ChangeWaitType (0x2f wait 0): {:?}",
        change_wait_types(&pkts)
    );
    assert!(
        abnormal_effect_ids(&pkts).contains(&226),
        "Relax icon in AbnormalStatusUpdate: {:?}",
        abnormal_effect_ids(&pkts)
    );
    assert!(has_toggle_effect(&w, 226), "Relax toggle effect stored");
    assert!(super::toggle_skills::is_relaxing(w.session()), "relaxing flag set");
    assert!(
        (w.entity_mp(w.player_id) - (mp_before - 2.0)).abs() < 1e-4,
        "Relax initial MP 2"
    );
    let t0 = w.state.wall_clock.now_ms();
    assert!((mods_now(&w).reg_hp_add - 5.0).abs() < 1e-9, "Relax regHpAdd 5");
    assert!(w.session().combat.active_cast.is_none());

    // 2 s tick: 2 MP drain and StatusUpdate only (no AbnormalStatusUpdate).
    let pkts = tick_at(&mut w, t0 + 2000);
    assert!(
        pkts.iter().any(|p| p[0] == 0x0e),
        "MP drain sends StatusUpdate: {:?}",
        opcodes(&pkts)
    );
    assert!(
        (w.entity_mp(w.player_id) - (mp_before - 4.0)).abs() < 1e-4,
        "Relax drains 2 MP per 2 s"
    );
    assert!(!pkts.iter().any(|p| p[0] == 0x7f), "MP tick does not refresh abnormal icons");
    assert!(has_toggle_effect(&w, 226));

    // Full HP: Relax stops and removes its effect, without charging another tick.
    set_hp(&mut w, max_hp);
    let pkts = tick_at(&mut w, t0 + 4000);
    assert!(!has_toggle_effect(&w, 226), "Relax stops at full HP");
    assert_eq!(
        abnormal_effect_ids(&pkts),
        Vec::<i32>::new(),
        "auto-off sends an empty AbnormalStatusUpdate"
    );
    assert!(
        (w.entity_mp(w.player_id) - (mp_before - 4.0)).abs() < 1e-4,
        "full-HP stop does not drain"
    );

    // Activation at full HP is refused (stopAtFullHp) with ActionFailed and no MP.
    let pkts = request_skill(&mut w, 226);
    assert!(!opcodes(&pkts).contains(&0x48));
    assert!(opcodes(&pkts).contains(&0x25), "full-HP Relax activation rejected");
    assert!(!has_toggle_effect(&w, 226));
    assert!((w.entity_mp(w.player_id) - (mp_before - 4.0)).abs() < 1e-4);

    // Seated activation + re-cast OFF (ActionFailed, no SkillStarted) restores stats.
    set_hp(&mut w, max_hp / 2.0);
    let pkts = request_skill(&mut w, 226);
    assert!(!opcodes(&pkts).contains(&0x48));
    assert!(has_toggle_effect(&w, 226));
    let mp_active = w.entity_mp(w.player_id);
    let pkts = request_skill(&mut w, 226);
    assert!(!opcodes(&pkts).contains(&0x48), "toggle-off is not a cast");
    assert!(opcodes(&pkts).contains(&0x25), "toggle-off sends ActionFailed");
    assert!(!has_toggle_effect(&w, 226), "second use removes Relax");
    assert!(!super::toggle_skills::is_relaxing(w.session()), "relaxing flag cleared");
    assert!(mods_now(&w).reg_hp_add.abs() < 1e-9);
    assert_eq!(w.entity_mp(w.player_id), mp_active, "toggle-off costs no MP");

    // Standing up stops the toggle on the next upkeep tick.
    let _ = request_skill(&mut w, 226);
    assert!(has_toggle_effect(&w, 226));
    let mut out = Vec::new();
    super::private_store::set_posture(&mut w.state, 1, false, &mut out);
    assert!(!w.session().actor.as_ref().unwrap().seated);
    let t = w.state.wall_clock.now_ms() + 2000;
    let pkts = tick_at(&mut w, t);
    assert!(
        !has_toggle_effect(&w, 226),
        "Relax stops after standing: {:?}",
        opcodes(&pkts)
    );
}

fn inject_stun_debuff(w: &mut CombatWorld) {
    let now = w.state.wall_clock.now_ms();
    w.state
        .sessions
        .get_mut(&1)
        .unwrap()
        .effects
        .push(super::effects::ActiveEffect {
            key: "stun".to_string(),
            id: 100,
            level: 1,
            name: "Stun".to_string(),
            kind: l2_hot_combat_core::EffectKind::Debuff,
            category: "shock".to_string(),
            stack_family: Some("Stun".to_string()),
            stack_order: 1.0,
            dispellable: true,
            toggle: false,
            stats: Vec::new(),
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: Some(now.saturating_add(9_000)),
            sequence: 500,
        });
}

#[test]
fn control_blocks_toggle_activation_but_an_active_toggle_can_still_turn_off() {
    let mut w = build_world(
        "toggle_cc_gate",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(226, 1)],
            hp_fraction: 0.5,
            ..base_spec()
        },
    );
    // Stunned: canCast is false, so an inactive toggle must not activate.
    inject_stun_debuff(&mut w);
    let pkts = request_skill(&mut w, 226);
    assert!(
        opcodes(&pkts).contains(&0x25),
        "stunned player must get ActionFailed, ops={:?}",
        opcodes(&pkts)
    );
    assert!(
        !has_toggle_effect(&w, 226),
        "stunned player must not activate a toggle"
    );

    // Clear the stun, activate Relax, then stun again.
    w.state.sessions.get_mut(&1).unwrap().effects.clear();
    let pkts = request_skill(&mut w, 226);
    assert!(
        has_toggle_effect(&w, 226),
        "Relax activates once the stun expires: {:?}",
        opcodes(&pkts)
    );
    inject_stun_debuff(&mut w);
    // Switching an already-active toggle off stays possible under control.
    let pkts = request_skill(&mut w, 226);
    assert!(
        !opcodes(&pkts).contains(&0x25) || !has_toggle_effect(&w, 226),
        "active toggle off must not be blocked by control, ops={:?}",
        opcodes(&pkts)
    );
    assert!(
        !has_toggle_effect(&w, 226),
        "stunned player can switch an active toggle off"
    );
}

fn inject_magic_mute_debuff(w: &mut CombatWorld) {
    let now = w.state.wall_clock.now_ms();
    w.state
        .sessions
        .get_mut(&1)
        .unwrap()
        .effects
        .push(super::effects::ActiveEffect {
            key: "curse_of_doom".to_string(),
            id: 1336,
            level: 1,
            name: "Curse of Doom".to_string(),
            kind: l2_hot_combat_core::EffectKind::Debuff,
            category: "mute".to_string(),
            stack_family: None,
            stack_order: 1.0,
            dispellable: true,
            toggle: false,
            stats: Vec::new(),
            conditional_stats: Vec::new(),
            bool_stats: vec![("magicMute".to_string(), true)],
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: Some(now.saturating_add(60_000)),
            sequence: 501,
        });
}

#[test]
fn magic_mute_blocks_toggle_activation_but_active_toggle_can_still_turn_off() {
    let mut w = build_world(
        "toggle_mute_gate",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(221, 1), (256, 1)],
            ..base_spec()
        },
    );
    // Silent Move 221 activates normally.
    let pkts = request_skill(&mut w, 221);
    assert!(
        has_toggle_effect(&w, 221),
        "Silent Move activates without impairments: {:?}",
        opcodes(&pkts)
    );
    inject_magic_mute_debuff(&mut w);
    // Turning an already-active toggle OFF works even under magicMute.
    let _ = request_skill(&mut w, 221);
    assert!(
        !has_toggle_effect(&w, 221),
        "active toggle can be switched off under magicMute"
    );
    // A fresh toggle activation is rejected: ActionFailed, no effect, no MP.
    let mp_before = w.entity_mp(w.player_id);
    let pkts = request_skill(&mut w, 256);
    assert!(
        opcodes(&pkts).contains(&0x25),
        "magicMute must reject toggle activation: {:?}",
        opcodes(&pkts)
    );
    assert!(
        !has_toggle_effect(&w, 256),
        "rejected toggle activation stores no effect"
    );
    assert!(
        (w.entity_mp(w.player_id) - mp_before).abs() < 1e-4,
        "rejected toggle activation spends no MP"
    );
}

#[test]
fn toggle_effect_stats_and_drains_match_c4_values() {
    let mut w = build_world(
        "toggle_stats",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(221, 1), (256, 1), (312, 20), (288, 4)],
            ..base_spec()
        },
    );

    // Silent Move 221: initial 7 MP, 7 MP / 5 s, runSpdMul 0.6.
    let mp = w.entity_mp(w.player_id);
    let pkts = request_skill(&mut w, 221);
    assert!(!opcodes(&pkts).contains(&0x48));
    assert!(has_toggle_effect(&w, 221));
    assert!(super::toggle_skills::is_silent_moving(w.session()), "silent-move flag set");
    assert!(abnormal_effect_ids(&pkts).contains(&221));
    assert!((w.entity_mp(w.player_id) - (mp - 7.0)).abs() < 1e-4);
    assert!((mods_now(&w).run_spd_mul - 0.6).abs() < 1e-9);
    let t = w.state.wall_clock.now_ms() + 5000;
    let _ = tick_at(&mut w, t);
    assert!(
        (w.entity_mp(w.player_id) - (mp - 14.0)).abs() < 1e-4,
        "Silent Move drains 7 MP per 5 s"
    );
    assert!(has_toggle_effect(&w, 221));
    let pkts = request_skill(&mut w, 221);
    assert!(opcodes(&pkts).contains(&0x25));
    assert!(!has_toggle_effect(&w, 221));
    assert!(!super::toggle_skills::is_silent_moving(w.session()), "silent-move flag cleared");
    assert!((mods_now(&w).run_spd_mul - 1.0).abs() < 1e-9);

    // Accuracy 256: initial 1 MP, 0.2/level/3 s at level 60 = 4.72 MP per tick.
    let mp = w.entity_mp(w.player_id);
    let pkts = request_skill(&mut w, 256);
    assert!(!opcodes(&pkts).contains(&0x48));
    assert!(has_toggle_effect(&w, 256));
    assert!((w.entity_mp(w.player_id) - (mp - 1.0)).abs() < 1e-4);
    assert!((mods_now(&w).p_accuracy_combat_add - 3.0).abs() < 1e-9);
    let t = w.state.wall_clock.now_ms() + 3000;
    let _ = tick_at(&mut w, t);
    let expected = 59.0 / 7.5 * 0.2 * 3.0;
    assert!(
        (w.entity_mp(w.player_id) - (mp - 1.0 - expected)).abs() < 1e-4,
        "Accuracy per-level drain: {} vs {}",
        w.entity_mp(w.player_id),
        mp - 1.0 - expected
    );
    let _ = request_skill(&mut w, 256);
    assert!(!has_toggle_effect(&w, 256));

    // Vicious Stance 312 lvl 20: initial 14 MP, 0.4/level/3 s, +609 crit damage.
    let mp = w.entity_mp(w.player_id);
    let pkts = request_skill(&mut w, 312);
    assert!(!opcodes(&pkts).contains(&0x48));
    assert!(has_toggle_effect(&w, 312));
    assert!((w.entity_mp(w.player_id) - (mp - 14.0)).abs() < 1e-4);
    assert!((mods_now(&w).p_crit_damage_add - 609.0).abs() < 1e-9);
    let t = w.state.wall_clock.now_ms() + 3000;
    let _ = tick_at(&mut w, t);
    let expected = 59.0 / 7.5 * 0.4 * 3.0;
    assert!(
        (w.entity_mp(w.player_id) - (mp - 14.0 - expected)).abs() < 1e-4,
        "Vicious Stance per-level drain"
    );
    let _ = request_skill(&mut w, 312);
    assert!(!has_toggle_effect(&w, 312));

    // Guard Stance 288 lvl 4: initial 13 MP, 1/level/3 s, pDefAdd 256.5, rShldMul 1.5.
    let p_def_base = w.session().actor.as_ref().unwrap().combat.p_def;
    let mp = w.entity_mp(w.player_id);
    let pkts = request_skill(&mut w, 288);
    assert!(!opcodes(&pkts).contains(&0x48));
    assert!(has_toggle_effect(&w, 288));
    assert!((w.entity_mp(w.player_id) - (mp - 13.0)).abs() < 1e-4);
    assert!((mods_now(&w).p_def_add - 256.5).abs() < 1e-9);
    assert!((mods_now(&w).r_shld_mul - 1.5).abs() < 1e-9);
    assert!(
        w.session().actor.as_ref().unwrap().combat.p_def > p_def_base,
        "Guard Stance raises live P.Def"
    );
    let t = w.state.wall_clock.now_ms() + 3000;
    let _ = tick_at(&mut w, t);
    let expected = 59.0 / 7.5 * 1.0 * 3.0;
    assert!(
        (w.entity_mp(w.player_id) - (mp - 13.0 - expected)).abs() < 1e-4,
        "Guard Stance per-level drain"
    );
    let _ = request_skill(&mut w, 288);
    assert!(!has_toggle_effect(&w, 288));
    assert_eq!(
        w.session().actor.as_ref().unwrap().combat.p_def,
        p_def_base,
        "Guard Stance OFF restores P.Def"
    );
}

#[test]
fn toggle_requirements_shield_dualfist_and_hp_drain_floor() {
    // Fist Fury needs DualFist; Shield Fortress needs a shield.
    let mut w = build_world(
        "toggle_gear_reject",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(222, 1), (322, 1)],
            hp_fraction: 0.5,
            ..base_spec()
        },
    );
    let mp = w.entity_mp(w.player_id);
    for skill in [222, 322] {
        let pkts = request_skill(&mut w, skill);
        assert!(
            !opcodes(&pkts).contains(&0x48),
            "skill {skill} must not cast: {:?}",
            opcodes(&pkts)
        );
        assert!(
            opcodes(&pkts).contains(&0x25),
            "skill {skill} rejected with ActionFailed: {:?}",
            opcodes(&pkts)
        );
        assert!(!w.session().effects.iter().any(|e| e.id == skill as u32));
    }
    assert_eq!(
        w.entity_mp(w.player_id),
        mp,
        "rejected toggle activation costs no MP"
    );

    // DualFist equipped: Fist Fury activates, costs 8 MP, drains 13 HP / 1 s; floor auto-off.
    let mut w = build_world(
        "toggle_fist_fury",
        WorldSpec {
            equipped: &[(DUAL_FIST_ID, 14)],
            skills: &[(222, 1)],
            hp_fraction: 0.5,
            ..base_spec()
        },
    );
    let mp = w.entity_mp(w.player_id);
    let hp = w.entity_hp(w.player_id);
    let pkts = request_skill(&mut w, 222);
    assert!(!opcodes(&pkts).contains(&0x48));
    assert!(has_toggle_effect(&w, 222));
    assert!((w.entity_mp(w.player_id) - (mp - 8.0)).abs() < 1e-4);
    assert!((mods_now(&w).p_atk_spd_mul - 1.25).abs() < 1e-9);
    let t1 = w.state.wall_clock.now_ms() + 1000;
    let pkts = tick_at(&mut w, t1);
    assert!(
        pkts.iter().any(|p| p[0] == 0x0e),
        "HP drain sends StatusUpdate: {:?}",
        opcodes(&pkts)
    );
    assert!(
        (w.entity_hp(w.player_id) - (hp - 13.0)).abs() < 1e-4,
        "Fist Fury drains 13 HP per 1 s"
    );
    assert!(has_toggle_effect(&w, 222), "Fist Fury stays active above the floor");
    set_hp(&mut w, 10.0);
    let pkts = tick_at(&mut w, t1 + 1000);
    assert!(
        !has_toggle_effect(&w, 222),
        "Fist Fury auto-stops at the 1 HP floor: {:?}",
        opcodes(&pkts)
    );
    assert!(
        (w.entity_hp(w.player_id) - 10.0).abs() < 1e-4,
        "floor tick leaves HP untouched"
    );
    assert_eq!(abnormal_effect_ids(&pkts), Vec::<i32>::new());

    // Shield equipped: Shield Fortress activates (sDefAdd 446, 12 initial MP, 0.4/level/3 s).
    let mut w = build_world(
        "toggle_shield_fortress",
        WorldSpec {
            equipped: &[(SWORD_ID, 7), (LEATHER_SHIELD_ID, 8)],
            skills: &[(322, 1)],
            ..base_spec()
        },
    );
    let mp = w.entity_mp(w.player_id);
    let pkts = request_skill(&mut w, 322);
    assert!(
        !opcodes(&pkts).contains(&0x48),
        "Shield Fortress must not start a cast: {:?}",
        opcodes(&pkts)
    );
    assert!(has_toggle_effect(&w, 322));
    assert!((w.entity_mp(w.player_id) - (mp - 12.0)).abs() < 1e-4);
    assert!((mods_now(&w).s_def_add - 446.0).abs() < 1e-9);
    let t = w.state.wall_clock.now_ms() + 3000;
    let _ = tick_at(&mut w, t);
    let expected = 59.0 / 7.5 * 0.4 * 3.0;
    assert!(
        (w.entity_mp(w.player_id) - (mp - 12.0 - expected)).abs() < 1e-4,
        "Shield Fortress per-level drain"
    );
    let _ = request_skill(&mut w, 322);
    assert!(!has_toggle_effect(&w, 322));
}

#[test]
fn fake_death_blocks_actions_and_toggle_off_restores() {
    let mut w = build_world(
        "toggle_fake_death",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(60, 1), (3, 6)],
            hp_fraction: 0.5,
            ..base_spec()
        },
    );
    let mp = w.entity_mp(w.player_id);
    let pkts = request_skill(&mut w, 60);
    assert!(
        !opcodes(&pkts).contains(&0x48),
        "Fake Death must not cast: {:?}",
        opcodes(&pkts)
    );
    assert!(
        change_wait_types(&pkts).contains(&2),
        "fake-death ChangeWaitType 2: {:?}",
        change_wait_types(&pkts)
    );
    assert!(abnormal_effect_ids(&pkts).contains(&60));
    assert!(has_toggle_effect(&w, 60), "Fake Death toggle effect stored");
    assert!(super::toggle_skills::is_fake_dead(w.session()), "fake-death flag set");
    let now = w.state.clock.now_ms();
    let imp = super::effects::player_impairments(w.session(), now);
    assert!(imp.fake_death && !imp.disabled);
    assert!(super::effects::basic_action_blocked(w.session(), now));
    assert!(!l2_hot_combat_core::can_attack(&imp));
    assert!(!l2_hot_combat_core::can_move(&imp));
    assert!(!l2_hot_combat_core::can_cast(&imp, false));
    assert!(!l2_hot_combat_core::can_cast(&imp, true));
    assert!(
        (w.entity_mp(w.player_id) - (mp - 200.0)).abs() < 1e-4,
        "Fake Death initial MP 200"
    );

    // The shared attack/movement gate rejects actions while fake-dead.
    let mut out = Vec::new();
    assert!(
        super::toggle_skills::reject_fake_dead_action(&mut w.state, 1, &mut out),
        "fake death blocks attacks and movement"
    );
    assert!(opcodes(&packets_of(&out)).contains(&0x25));

    // Ordinary skills are rejected while fake-dead.
    let hp = w.entity_hp(w.mob_id);
    let pkts = request_skill(&mut w, 3);
    assert!(
        !opcodes(&pkts).contains(&0x48),
        "Power Strike must be blocked while fake-dead"
    );
    assert!(opcodes(&pkts).contains(&0x25));
    assert_eq!(w.entity_hp(w.mob_id), hp);

    // Re-cast off: ChangeWaitType 3 + Revive, ActionFailed, no MP cost.
    let mp_active = w.entity_mp(w.player_id);
    let pkts = request_skill(&mut w, 60);
    assert!(!opcodes(&pkts).contains(&0x48));
    assert!(
        change_wait_types(&pkts).contains(&3),
        "fake-death stop ChangeWaitType 3: {:?}",
        change_wait_types(&pkts)
    );
    assert!(
        revive_ids(&pkts).contains(&(w.player_id as i32)),
        "fake-death stop sends Revive: {:?}",
        revive_ids(&pkts)
    );
    assert!(opcodes(&pkts).contains(&0x25));
    assert!(!has_toggle_effect(&w, 60));
    assert!(!super::toggle_skills::is_fake_dead(w.session()), "fake-death flag cleared");
    assert_eq!(w.entity_mp(w.player_id), mp_active, "turning Fake Death off costs no MP");
    let pkts = request_skill(&mut w, 3);
    assert!(
        opcodes(&pkts).contains(&0x48),
        "Power Strike works after Fake Death OFF: {:?}",
        opcodes(&pkts)
    );

    // Insufficient MP rejects Fake Death (ConsoleText 24 + ActionFailed) with no effect.
    let mut w = build_world(
        "toggle_fake_death_mp",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(60, 1)],
            hp_fraction: 0.5,
            ..base_spec()
        },
    );
    set_mp(&mut w, 100.0);
    let pkts = request_skill(&mut w, 60);
    assert!(!opcodes(&pkts).contains(&0x48));
    assert!(
        console_captions(&pkts).contains(&CONSOLE_DEPLETED_MP),
        "depleted MP console text 24: {:?}",
        console_captions(&pkts)
    );
    assert!(opcodes(&pkts).contains(&0x25));
    assert!(!has_toggle_effect(&w, 60));
    assert!((w.entity_mp(w.player_id) - 100.0).abs() < 1e-4);
}

#[test]
fn toggle_state_is_dropped_on_logout_and_relogin_like_js() {
    let mut w = build_world(
        "toggle_relogin",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(221, 1), (226, 1)],
            seated: true,
            hp_fraction: 0.5,
            ..base_spec()
        },
    );
    let _ = request_skill(&mut w, 221);
    let _ = request_skill(&mut w, 226);
    assert!(
        has_toggle_effect(&w, 221) && has_toggle_effect(&w, 226),
        "toggles active before logout"
    );
    let now = w.state.wall_clock.now_ms();
    let effects_json = super::effects::serialize_effects_json(&w.session().effects, now);
    assert!(
        effects_json.contains("silent_move") && effects_json.contains("relax"),
        "CharacterStatus.serializeEffects persists active toggles: {effects_json}"
    );
    let mut seq = 0u64;
    let restored = super::effects::restore_effects_from_json(&effects_json, now, &mut seq);
    assert_eq!(restored.len(), 2, "CharacterStatus.restoreEffects restores active toggles");
    assert!(restored.iter().all(|e| e.toggle && e.expires_at_ms.is_none()));

    // Pin the real logout save: the persisted effects row carries both toggles.
    let char_id = w.player_id as i64;
    let mut out = Vec::new();
    despawn_session_actor(&mut w.state, &w.store, 1, &mut out);
    let persisted = w.store.lock().unwrap().fetch_character_effects(char_id);
    assert!(
        persisted.contains("silent_move") && persisted.contains("relax"),
        "persisted effects retain active toggles: {persisted}"
    );
    assert!(w.state.sessions.get(&1).unwrap().effects.is_empty());
    let fresh = ConnSession::new([0x11; 8]);
    assert!(fresh.effects.is_empty());
}

fn debuff_test_effect(key: &str, category: &str) -> super::effects::ActiveEffect {
    super::effects::ActiveEffect {
        key: key.to_string(),
        id: 100,
        level: 1,
        name: key.to_string(),
        kind: l2_hot_combat_core::EffectKind::Debuff,
        category: category.to_string(),
        stack_family: None,
        stack_order: 1.0,
        dispellable: true,
        toggle: false,
        stats: vec![],
        conditional_stats: vec![],
        bool_stats: vec![],
        dot: None,
        hot: None,
        mana_dot: None,
        mana_hot: None,
        source_id: 0,
        source_playable: false,
        expires_at_ms: None,
        sequence: 1,
    }
}

fn player_position(w: &CombatWorld) -> (i32, i32, i32) {
    let snap = w.state.hot_world.get_entity(w.player_id).unwrap();
    (
        f64_to_i32(f64::from(snap.x)),
        f64_to_i32(f64::from(snap.y)),
        f64_to_i32(f64::from(snap.z)),
    )
}

fn validate_at(w: &mut CombatWorld, rt: &GameRuntime, x: i32, y: i32, z: i32) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    rt.on_validate_position(&mut w.state, 1, x, y, z, 77, 0, &mut out);
    packets_of(&out)
}

#[test]
fn validate_position_gates_immobile_actors_and_fall_cooldown() {
    let mut w = build_world(
        "validate_position_gates",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(60, 1)],
            hp_fraction: 0.5,
            ..base_spec()
        },
    );
    let rt = test_runtime(&w);

    // A mobile actor's valid report updates the server silently.
    let start = player_position(&w);
    let pkts = validate_at(&mut w, &rt, start.0 + 100, start.1, start.2);
    assert!(pkts.is_empty(), "an accepted position needs no correction");
    assert_eq!(player_position(&w), (start.0 + 100, start.1, start.2));

    // Seated: an ignored report never moves the actor. Beyond 16 XY / 64 Z the
    // server emits StopMove (0x47) at the authoritative position; within
    // tolerance it is silent (no ActionFailed, no ValidateLocation).
    w.state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().seated = true;
    let before = player_position(&w);
    let pkts = validate_at(&mut w, &rt, before.0 + 100, before.1, before.2);
    assert_eq!(
        opcodes(&pkts),
        vec![0x47],
        "seated far report replies StopMove only: {:?}",
        opcodes(&pkts)
    );
    let mut r = PacketReader::new(&pkts[0]);
    assert_eq!(r.read_d().unwrap(), w.player_id as i32);
    assert_eq!(r.read_d().unwrap(), before.0);
    assert_eq!(r.read_d().unwrap(), before.1);
    assert_eq!(r.read_d().unwrap(), before.2);
    assert_eq!(player_position(&w), before, "seated report must not move the actor");
    assert!(
        validate_at(&mut w, &rt, before.0 + 16, before.1, before.2 - 64).is_empty(),
        "seated within 16 XY / 64 Z is ignored silently"
    );
    assert_eq!(
        opcodes(&validate_at(&mut w, &rt, before.0 + 17, before.1, before.2)),
        vec![0x47],
        "seated XY 17 exceeds the immobile tolerance"
    );
    assert_eq!(
        opcodes(&validate_at(&mut w, &rt, before.0, before.1, before.2 + 65)),
        vec![0x47],
        "seated Z 65 exceeds the immobile tolerance"
    );
    assert_eq!(player_position(&w), before);

    // Private store and Weight Penalty Lv4 (JS adds an `immobile` effect for
    // players) are immobile too.
    {
        let actor = w.state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
        actor.seated = false;
        actor.private_store_type = 1;
    }
    let pkts = validate_at(&mut w, &rt, before.0 + 100, before.1, before.2);
    assert_eq!(opcodes(&pkts), vec![0x47], "private store far report -> StopMove only");
    assert_eq!(player_position(&w), before);
    {
        let actor = w.state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
        actor.private_store_type = 0;
        actor.weight_penalty = 4;
    }
    let pkts = validate_at(&mut w, &rt, before.0 + 100, before.1, before.2);
    assert_eq!(opcodes(&pkts), vec![0x47], "weight penalty Lv4 -> StopMove only");
    assert_eq!(player_position(&w), before);
    w.state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().weight_penalty = 0;

    // Rooted/disabled control and effect `immobile` stats are immobile.
    w.state
        .sessions
        .get_mut(&1)
        .unwrap()
        .effects
        .push(debuff_test_effect("root", "root"));
    let pkts = validate_at(&mut w, &rt, before.0 + 100, before.1, before.2);
    assert_eq!(opcodes(&pkts), vec![0x47], "rooted far report -> StopMove only");
    assert_eq!(player_position(&w), before);
    w.state.sessions.get_mut(&1).unwrap().effects.clear();
    let mut immobile = debuff_test_effect("custom_immobile", "custom");
    immobile.stats.push(("immobile".to_string(), 1.0));
    w.state.sessions.get_mut(&1).unwrap().effects.push(immobile);
    let pkts = validate_at(&mut w, &rt, before.0 + 100, before.1, before.2);
    assert_eq!(opcodes(&pkts), vec![0x47], "immobile effect stat -> StopMove only");
    assert_eq!(player_position(&w), before);
    w.state.sessions.get_mut(&1).unwrap().effects.clear();

    // Fake Death: blocked while active, accepted again after toggling off.
    let pkts = request_skill(&mut w, 60);
    assert!(has_toggle_effect(&w, 60), "Fake Death active: {:?}", opcodes(&pkts));
    let pkts = validate_at(&mut w, &rt, before.0 + 100, before.1, before.2);
    assert_eq!(opcodes(&pkts), vec![0x47], "fake-dead far report -> StopMove only");
    assert_eq!(player_position(&w), before);
    assert!(
        validate_at(&mut w, &rt, before.0 + 5, before.1, before.2).is_empty(),
        "fake-dead within tolerance is ignored silently"
    );
    let _ = request_skill(&mut w, 60);
    assert!(!has_toggle_effect(&w, 60), "Fake Death toggled off");
    let pkts = validate_at(&mut w, &rt, before.0 + 50, before.1, before.2);
    assert!(pkts.is_empty(), "report accepted after Fake Death ends");
    let accepted = player_position(&w);
    assert_eq!(accepted, (before.0 + 50, before.1, before.2));

    // Fall cooldown ignores normal reports silently; the report is accepted
    // once the deadline has passed.
    let now = w.state.wall_clock.now_ms();
    w.state.sessions.get_mut(&1).unwrap().falling_until_ms = now + 10_000;
    assert!(
        validate_at(&mut w, &rt, accepted.0 + 100, accepted.1, accepted.2).is_empty(),
        "fall cooldown ignores the report silently"
    );
    assert_eq!(player_position(&w), accepted);
    w.state.sessions.get_mut(&1).unwrap().falling_until_ms = 0;
    let pkts = validate_at(&mut w, &rt, accepted.0 + 100, accepted.1, accepted.2);
    assert!(pkts.is_empty(), "report accepted after the cooldown");
    assert_eq!(player_position(&w), (accepted.0 + 100, accepted.1, accepted.2));

    // Dead actors are immobile: far reports reply StopMove (not ActionFailed)
    // and never move the corpse.
    let dead_pos = player_position(&w);
    let snap = w.state.hot_world.get_entity(w.player_id).unwrap();
    let _ = w.state.hot_world.set_flags(w.player_id, snap.flags & !FLAG_ALIVE);
    let pkts = validate_at(&mut w, &rt, dead_pos.0 + 100, dead_pos.1, dead_pos.2);
    assert_eq!(
        opcodes(&pkts),
        vec![0x47],
        "dead far report replies StopMove only: {:?}",
        opcodes(&pkts)
    );
    assert_eq!(player_position(&w), dead_pos, "dead report must not move the actor");
}

/// `Attack.prepareMeleeHit` passes pCritDamageMul/Add and WeaponSA.criticalAnger
/// into HitRules.melee. Drive real hot melee swings with representative stats
/// and weapons and compare the Attack packet damage/flags with the JS formula.
#[test]
fn melee_crit_damage_modifiers_and_critical_anger_follow_stats() {
    // (a) Vicious Stance 312 lvl 20 adds pCritDamageAdd 609 on a normal crit.
    let mut w = build_world(
        "melee_vicious_stance",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(312, 20)],
            ..base_spec()
        },
    );
    let pkts = request_skill(&mut w, 312);
    assert!(!opcodes(&pkts).contains(&0x48));
    assert!(has_toggle_effect(&w, 312), "Vicious Stance active: {:?}", opcodes(&pkts));
    let stats = w.session().actor.as_ref().unwrap().combat;
    assert!(
        (stats.crit_damage_add - 609.0).abs() < 1e-9,
        "Vicious Stance 312 lvl 20 pCritDamageAdd: {}",
        stats.crit_damage_add
    );
    let seed = seed_with_rolls(5, |r| r[0] < 0.97 && r[3] * 1000.0 < stats.crit_rate);
    w.state.npc_world.rng = CombatRng::new(seed);
    let rt = test_runtime(&w);
    let mut out = Vec::new();
    rt.on_action(&mut w.state, 1, w.mob_id as i32, &mut out);
    let pkts = packets_of(&out);
    let (src, dst, damage, flags) = attack_packet(&pkts).expect("player melee Attack (0x05)");
    assert_eq!((src, dst), (w.player_id as i32, w.mob_id as i32));
    assert_ne!(flags & HITFLAG_CRIT, 0, "seed {seed} must crit");
    let mut rng = CombatRng::new(seed);
    let _hit = rng.next_f64();
    let _perfect = rng.next_f64();
    let _block = rng.next_f64();
    let _crit = rng.next_f64();
    let spread = rng.next_f64();
    let expected = expected_melee_damage(&stats, true, stats.crit_damage_add, spread, 39.0);
    assert_eq!(damage, expected, "Vicious Stance crit damage");
    let without_stance = expected_melee_damage(&stats, true, 0.0, spread, 39.0);
    assert!(damage > without_stance, "pCritDamageAdd 609 must raise a crit");

    // (b) Ring of Baium 6658 adds pCritDamageMul 1.15 from the full stat snapshot.
    let mut w = build_world(
        "melee_ring_baium",
        WorldSpec {
            equipped: &[(SWORD_ID, 7), (RING_OF_BAIUM_ID, 4)],
            ..base_spec()
        },
    );
    let stats = w.session().actor.as_ref().unwrap().combat;
    assert!(
        (stats.crit_damage_mul - 1.15).abs() < 1e-9,
        "Ring of Baium pCritDamageMul: {}",
        stats.crit_damage_mul
    );
    let seed = seed_with_rolls(5, |r| r[0] < 0.97 && r[3] * 1000.0 < stats.crit_rate);
    w.state.npc_world.rng = CombatRng::new(seed);
    let rt = test_runtime(&w);
    let mut out = Vec::new();
    rt.on_action(&mut w.state, 1, w.mob_id as i32, &mut out);
    let pkts = packets_of(&out);
    let (_, _, damage, flags) = attack_packet(&pkts).expect("Ring of Baium Attack");
    assert_ne!(flags & HITFLAG_CRIT, 0);
    let mut rng = CombatRng::new(seed);
    let _hit = rng.next_f64();
    let _perfect = rng.next_f64();
    let _block = rng.next_f64();
    let _crit = rng.next_f64();
    let spread = rng.next_f64();
    let expected = expected_melee_damage(&stats, true, stats.crit_damage_add, spread, 39.0);
    assert_eq!(damage, expected, "Ring of Baium crit damage with x1.15");

    // (c) SA Critical Damage weapon 4688 (Katana - Critical Damage, skill 3023 lvl 2)
    // adds pCritDamageAdd 194.1.
    let mut w = build_world(
        "melee_sa_crit_damage",
        WorldSpec {
            equipped: &[(CRITICAL_DAMAGE_SWORD_ID, 7)],
            ..base_spec()
        },
    );
    let stats = w.session().actor.as_ref().unwrap().combat;
    assert!(
        (stats.crit_damage_add - 194.1).abs() < 1e-9,
        "Katana - Critical Damage pCritDamageAdd: {}",
        stats.crit_damage_add
    );
    let seed = seed_with_rolls(5, |r| r[0] < 0.97 && r[3] * 1000.0 < stats.crit_rate);
    w.state.npc_world.rng = CombatRng::new(seed);
    let rt = test_runtime(&w);
    let mut out = Vec::new();
    rt.on_action(&mut w.state, 1, w.mob_id as i32, &mut out);
    let pkts = packets_of(&out);
    let (_, _, damage, flags) = attack_packet(&pkts).expect("SA crit damage Attack");
    assert_ne!(flags & HITFLAG_CRIT, 0);
    let mut rng = CombatRng::new(seed);
    let _hit = rng.next_f64();
    let _perfect = rng.next_f64();
    let _block = rng.next_f64();
    let _crit = rng.next_f64();
    let spread = rng.next_f64();
    let expected = expected_melee_damage(&stats, true, stats.crit_damage_add, spread, 39.0);
    assert_eq!(damage, expected, "SA Critical Damage crit damage");

    // (d) Stormbringer 4681 adds Critical Anger 248 on a crit above 12 HP.
    let mut w = build_world(
        "melee_critical_anger_high_hp",
        WorldSpec {
            equipped: &[(STORMBRINGER_ID, 7)],
            hp_fraction: 0.5,
            ..base_spec()
        },
    );
    let hp = f64::from(w.state.hot_world.get_entity(w.player_id).unwrap().hp);
    assert!(hp > 12.0, "high-HP world starts above 12 HP: {hp}");
    let stats = w.session().actor.as_ref().unwrap().combat;
    let anger = critical_anger_add(STORMBRINGER_ID, hp);
    assert!((anger - 248.0).abs() < 1e-9);
    let seed = seed_with_rolls(5, |r| r[0] < 0.97 && r[3] * 1000.0 < stats.crit_rate);
    w.state.npc_world.rng = CombatRng::new(seed);
    let rt = test_runtime(&w);
    let mut out = Vec::new();
    rt.on_action(&mut w.state, 1, w.mob_id as i32, &mut out);
    let pkts = packets_of(&out);
    let (_, _, damage, flags) = attack_packet(&pkts).expect("Critical Anger Attack");
    assert_ne!(flags & HITFLAG_CRIT, 0);
    let mut rng = CombatRng::new(seed);
    let _hit = rng.next_f64();
    let _perfect = rng.next_f64();
    let _block = rng.next_f64();
    let _crit = rng.next_f64();
    let spread = rng.next_f64();
    let expected = expected_melee_damage(&stats, true, stats.crit_damage_add + anger, spread, 39.0);
    assert_eq!(damage, expected, "Critical Anger +248 on crit");
    let no_anger = expected_melee_damage(&stats, true, stats.crit_damage_add, spread, 39.0);
    assert!(damage > no_anger, "Critical Anger must raise a crit");
    // Advance past hit_at_ms so the landed crit deducts the 12 HP Critical Anger self-cost.
    let pending = w.session().combat.pending_hit.expect("pending Critical Anger hit");
    assert_eq!(pending.critical_anger_hp_cost, 12.0);
    let mut land_out = Vec::new();
    super::combat::tick_combat(
        &w.world_data,
        &w.store,
        &mut w.state,
        pending.hit_at_ms,
        &mut land_out,
    );
    let after_hp = f64::from(w.state.hot_world.get_entity(w.player_id).unwrap().hp);
    assert!(
        (after_hp - (hp - 12.0).max(1.0)).abs() < 1e-3,
        "landed Stormbringer crit must deduct 12 HP (before={hp}, after={after_hp})"
    );
    let land_pkts = packets_of(&land_out);
    assert!(
        land_pkts.iter().any(|p| {
            p.first().copied() == Some(0x0e)
                && p.len() >= 5
                && i32::from_le_bytes([p[1], p[2], p[3], p[4]]) == w.player_id as i32
        }),
        "landed Stormbringer crit must emit StatusUpdate for player"
    );

    // (e) Same weapon at 12 HP or below gets no Critical Anger bonus.
    let mut w = build_world(
        "melee_critical_anger_low_hp",
        WorldSpec {
            equipped: &[(STORMBRINGER_ID, 7)],
            hp_fraction: 0.008,
            ..base_spec()
        },
    );
    let hp = f64::from(w.state.hot_world.get_entity(w.player_id).unwrap().hp);
    assert!(hp > 0.0 && hp <= 12.0, "low-HP world stays above 0 and <= 12 HP: {hp}");
    assert_eq!(critical_anger_add(STORMBRINGER_ID, hp), 0.0);
    let stats = w.session().actor.as_ref().unwrap().combat;
    let seed = seed_with_rolls(5, |r| r[0] < 0.97 && r[3] * 1000.0 < stats.crit_rate);
    w.state.npc_world.rng = CombatRng::new(seed);
    let rt = test_runtime(&w);
    let mut out = Vec::new();
    rt.on_action(&mut w.state, 1, w.mob_id as i32, &mut out);
    let pkts = packets_of(&out);
    let (_, _, damage, flags) = attack_packet(&pkts).expect("low-HP Critical Anger Attack");
    assert_ne!(flags & HITFLAG_CRIT, 0);
    let mut rng = CombatRng::new(seed);
    let _hit = rng.next_f64();
    let _perfect = rng.next_f64();
    let _block = rng.next_f64();
    let _crit = rng.next_f64();
    let spread = rng.next_f64();
    let expected = expected_melee_damage(&stats, true, stats.crit_damage_add, spread, 39.0);
    assert_eq!(damage, expected, "no Critical Anger at <= 12 HP");
    let low_pending = w.session().combat.pending_hit.expect("low-HP pending hit");
    assert_eq!(low_pending.critical_anger_hp_cost, 0.0);
    let mut low_land_out = Vec::new();
    super::combat::tick_combat(
        &w.world_data,
        &w.store,
        &mut w.state,
        low_pending.hit_at_ms,
        &mut low_land_out,
    );
    let low_after_hp = f64::from(w.state.hot_world.get_entity(w.player_id).unwrap().hp);
    assert!(
        (low_after_hp - hp).abs() < 1e-3,
        "low-HP Stormbringer crit must not deduct HP (before={hp}, after={low_after_hp})"
    );
    let low_pkts = packets_of(&low_land_out);
    assert!(
        !low_pkts.iter().any(|p| {
            p.first().copied() == Some(0x0e)
                && p.len() >= 5
                && i32::from_le_bytes([p[1], p[2], p[3], p[4]]) == w.player_id as i32
        }),
        "low-HP Stormbringer crit must not emit player StatusUpdate"
    );
}

/// Shock Blast 361 and Spoil Crush 348 carry BaseCritRate 15: the hot generic
/// physical-skill path rolls `15 * 10 * STR_mod` after the rounded formula and
/// doubles the rounded damage on success (`HitRules.physicalSkill`).
#[test]
fn physical_skill_crit_rolls_and_doubles_damage() {
    let crit_world = |tag: &str, seed: u64| {
        build_world(
            tag,
            WorldSpec {
                equipped: &[(SAINT_SPEAR_ID, 7)],
                skills: &[(361, 1)],
                seed,
                ..base_spec()
            },
        )
    };
    let stats_for = |w: &CombatWorld| w.session().actor.as_ref().unwrap().combat;
    let probe = crit_world("phys_skill_probe", 7);
    let probe_stats = stats_for(&probe);
    let rate = physical_skill_crit_rate(15.0, f64::from(probe_stats.str));
    assert!(rate > 0.0, "BaseCritRate 15 with STR {} gives a rate", probe_stats.str);
    let crit_seed = seed_with_rolls(2, |r| r[1] * 1000.0 < rate);
    let plain_seed = seed_with_rolls(2, |r| r[1] * 1000.0 >= rate);

    for (tag, seed, expect_crit) in [
        ("phys_skill_shock_blast_crit", crit_seed, true),
        ("phys_skill_shock_blast_plain", plain_seed, false),
    ] {
        let mut w = crit_world(tag, seed);
        let stats = stats_for(&w);
        let mp_before = w.entity_mp(w.player_id);
        let hp_before = w.entity_hp(w.mob_id);
        let pkts = request_skill(&mut w, 361);
        assert!(opcodes(&pkts).contains(&0x48), "361 cast starts: {:?}", opcodes(&pkts));
        let cast = w.session().combat.active_cast.expect("active cast snapshot");
        assert_eq!(cast.base_crit_rate, 15.0, "Shock Blast BaseCritRate loaded");
        let power = cast.power;
        let hit_ms = skill_started_hit_time(&pkts);
        w.state.npc_world.rng = CombatRng::new(seed);
        let pkts = land_skill(&mut w, hit_ms);
        let damage = actor_hit_damage(&pkts).expect("Shock Blast damage console text");
        let mut rng = CombatRng::new(seed);
        let spread = rng.next_f64();
        let crit_roll = rng.next_f64();
        let raw = l2_hot_combat_core::c4_calc_melee_damage(
            stats.p_atk,
            stats.p_atk_rnd,
            39.0,
            false,
            false,
            power,
            stats.crit_damage_mul,
            stats.crit_damage_add,
            spread,
        );
        let rolled_crit = rate > 0.0 && crit_roll * 1000.0 < rate;
        assert_eq!(rolled_crit, expect_crit, "seed {seed} crit roll {crit_roll}");
        let expected = (raw * if rolled_crit { 2.0 } else { 1.0 })
            .trunc()
            .max(0.0) as i32;
        assert_eq!(damage, expected, "{tag}: crit={expect_crit} rate={rate}");
        assert!(w.entity_hp(w.mob_id) < hp_before, "{tag}: damage applied");
        assert!(w.entity_mp(w.player_id) < mp_before, "{tag}: MP spent");
    }

    // Spoil Crush 348 (damage + spoil_on_hit) uses the same loaded BaseCritRate
    // for both a critical and a non-critical roll.
    let probe = build_world(
        "phys_skill_spoil_crush_probe",
        WorldSpec {
            equipped: &[(IMPERIAL_STAFF_ID, 14)],
            skills: &[(348, 1)],
            ..base_spec()
        },
    );
    let probe_rate = physical_skill_crit_rate(15.0, f64::from(stats_for(&probe).str));
    let crit_seed = seed_with_rolls(2, |r| r[1] * 1000.0 < probe_rate);
    let plain_seed = seed_with_rolls(2, |r| r[1] * 1000.0 >= probe_rate);
    for (tag, seed, expect_crit) in [
        ("phys_skill_spoil_crush_crit", crit_seed, true),
        ("phys_skill_spoil_crush_plain", plain_seed, false),
    ] {
        let mut w = build_world(
            tag,
            WorldSpec {
                equipped: &[(IMPERIAL_STAFF_ID, 14)],
                skills: &[(348, 1)],
                seed,
                ..base_spec()
            },
        );
        let stats = stats_for(&w);
        let rate = physical_skill_crit_rate(15.0, f64::from(stats.str));
        w.state.npc_world.rng = CombatRng::new(seed);
        let pkts = request_skill(&mut w, 348);
        assert!(opcodes(&pkts).contains(&0x48), "{tag}: 348 cast starts: {:?}", opcodes(&pkts));
        let cast = w.session().combat.active_cast.expect("Spoil Crush cast");
        assert_eq!(cast.base_crit_rate, 15.0, "Spoil Crush BaseCritRate loaded");
        let power = cast.power;
        let hit_ms = skill_started_hit_time(&pkts);
        w.state.npc_world.rng = CombatRng::new(seed);
        let pkts = land_skill(&mut w, hit_ms);
        let damage = actor_hit_damage(&pkts).expect("Spoil Crush damage");
        let mut rng = CombatRng::new(seed);
        let spread = rng.next_f64();
        let crit_roll = rng.next_f64();
        let raw = l2_hot_combat_core::c4_calc_melee_damage(
            stats.p_atk,
            stats.p_atk_rnd,
            39.0,
            false,
            false,
            power,
            stats.crit_damage_mul,
            stats.crit_damage_add,
            spread,
        );
        let rolled_crit = rate > 0.0 && crit_roll * 1000.0 < rate;
        assert_eq!(rolled_crit, expect_crit, "{tag}: seed {seed} crit roll {crit_roll}");
        let expected = (raw * if rolled_crit { 2.0 } else { 1.0 })
            .trunc()
            .max(0.0) as i32;
        assert_eq!(damage, expected, "{tag}: Spoil Crush crit={expect_crit}");
    }
}

/// Wild Magic 1303 lvl 2 gives mCritRateMul 4.0; hot magic damage must use it
/// when resolving the magic critical (`Attack.prepareSkillDamage` ->
/// `Formulas.magicCriticalRate`). The seed crits under x4 but not under x1.
#[test]
fn magic_crit_rate_uses_wild_magic_multiplier() {
    let mut w = build_world(
        "magic_wild_magic_buff",
        WorldSpec {
            skills: &[(1303, 2), (1177, 1)],
            ..base_spec()
        },
    );
    let base_stats = w.session().actor.as_ref().unwrap().combat;
    let base_rate = l2_hot_combat_core::magic_critical_rate(
        base_stats.m_crit_rate_mul,
        base_stats.m_crit_rate_add,
        base_stats.wit,
        base_stats.weapon_kind.is_armed(),
    );
    assert!((base_stats.m_crit_rate_mul - 1.0).abs() < 1e-9);

    // Wild Magic 1303 lvl 2 is a friendly buff; target self.
    w.state.sessions.get_mut(&1).unwrap().target_id = Some(w.player_id as i32);
    let pkts = request_skill(&mut w, 1303);
    assert!(opcodes(&pkts).contains(&0x48), "Wild Magic cast starts: {:?}", opcodes(&pkts));
    let hit_ms = skill_started_hit_time(&pkts);
    let _ = land_skill(&mut w, hit_ms);
    let mods = mods_now(&w);
    assert!(
        (mods.m_crit_rate_mul - 4.0).abs() < 1e-9,
        "Wild Magic lvl 2 mCritRateMul: {}",
        mods.m_crit_rate_mul
    );
    let buff_stats = w.session().actor.as_ref().unwrap().combat;
    assert!((buff_stats.m_crit_rate_mul - 4.0).abs() < 1e-9);
    let buff_rate = l2_hot_combat_core::magic_critical_rate(
        buff_stats.m_crit_rate_mul,
        buff_stats.m_crit_rate_add,
        buff_stats.wit,
        buff_stats.weapon_kind.is_armed(),
    );
    assert!((buff_rate - base_rate * 4.0).abs() < 1e-9, "x4 rate: base {base_rate} buff {buff_rate}");

    let seed = seed_with_rolls(3, |r| {
        r[0] < 0.5 && r[2] * 1000.0 >= base_rate && r[2] * 1000.0 < buff_rate
    });
    w.state.sessions.get_mut(&1).unwrap().target_id = Some(w.mob_id as i32);
    w.state.npc_world.rng = CombatRng::new(seed);
    let pkts = request_skill(&mut w, 1177);
    assert!(opcodes(&pkts).contains(&0x48), "Wind Strike cast starts: {:?}", opcodes(&pkts));
    let hit_ms = skill_started_hit_time(&pkts);
    let pkts = land_skill(&mut w, hit_ms);
    let damage = actor_hit_damage(&pkts).expect("Wind Strike damage with Wild Magic");
    let expected = js_round(calc_magic_damage(
        buff_stats.m_atk,
        12.0,
        32.0,
        false,
        false,
        true,
    ))
    .max(0.0) as i32;
    assert_eq!(damage, expected, "Wild Magic x4 magic crit damage");

    // Negative control: the same seed and cast without Wild Magic does not crit.
    let mut plain = build_world(
        "magic_plain",
        WorldSpec {
            skills: &[(1177, 1)],
            ..base_spec()
        },
    );
    let plain_stats = plain.session().actor.as_ref().unwrap().combat;
    let plain_rate = l2_hot_combat_core::magic_critical_rate(
        plain_stats.m_crit_rate_mul,
        plain_stats.m_crit_rate_add,
        plain_stats.wit,
        plain_stats.weapon_kind.is_armed(),
    );
    assert!((plain_rate - base_rate).abs() < 1e-9);
    plain.state.npc_world.rng = CombatRng::new(seed);
    let pkts = request_skill(&mut plain, 1177);
    assert!(opcodes(&pkts).contains(&0x48));
    let hit_ms = skill_started_hit_time(&pkts);
    let pkts = land_skill(&mut plain, hit_ms);
    let plain_damage = actor_hit_damage(&pkts).expect("Wind Strike damage without Wild Magic");
    let plain_expected = js_round(calc_magic_damage(
        plain_stats.m_atk,
        12.0,
        32.0,
        false,
        false,
        false,
    ))
    .max(0.0) as i32;
    assert_eq!(plain_damage, plain_expected, "plain magic damage");
    assert!(damage > plain_damage * 3, "x4 crit {damage} vs non-crit {plain_damage}");
}

/// C4 normal melee hit resolution has no global night hit penalty (night hit
/// modifiers come only from specific skills). Verify that day and night both
/// compute the same hit chance and both land the same roll.
#[test]
fn night_hit_chance_penalty_applies_to_hot_melee() {
    let seed = seed_with_first_roll(|roll| roll > 0.87 && roll < 0.93);
    let make_world = |tag: &str| {
        build_world(
            tag,
            WorldSpec {
                equipped: &[(SWORD_ID, 7)],
                player_x: MOB_X + 30,
                mob_evasion: 46.14,
                seed,
                ..base_spec()
            },
        )
    };

    let mut day = make_world("night_penalty_day");
    let stats = day.session().actor.as_ref().unwrap().combat;
    let front = PositionContext {
        behind: false,
        front: true,
        night: false,
    };
    let night = PositionContext {
        night: true,
        ..front
    };
    let target_evasion = l2_hot_combat_core::npc_collective_evasion(1.0, 30, 46.14);
    let day_chance = hit_chance(stats.accur, target_evasion, front, 0.0);
    let night_chance = hit_chance(stats.accur, target_evasion, night, 0.0);
    assert!(
        (day_chance - night_chance).abs() < 1e-12 && day_chance > 0.95,
        "C4 has no global night hit penalty; got day={day_chance} night={night_chance}"
    );

    let guard = super::stat_sources::force_game_night_for_test(false);
    day.state.npc_world.rng = CombatRng::new(seed);
    let rt = test_runtime(&day);
    let mut out = Vec::new();
    rt.on_action(&mut day.state, 1, day.mob_id as i32, &mut out);
    let pkts = packets_of(&out);
    let (_, _, damage, flags) = attack_packet(&pkts).expect("day Attack packet");
    assert_eq!(flags & l2_hot_combat_core::HITFLAG_MISS, 0, "day roll must land");
    assert!(damage > 0, "day hit deals damage");
    drop(guard);

    let mut at_night = make_world("night_penalty_night");
    let _guard = super::stat_sources::force_game_night_for_test(true);
    at_night.state.npc_world.rng = CombatRng::new(seed);
    let rt = test_runtime(&at_night);
    let mut out = Vec::new();
    rt.on_action(&mut at_night.state, 1, at_night.mob_id as i32, &mut out);
    let pkts = packets_of(&out);
    let (_, _, damage, flags) = attack_packet(&pkts).expect("night Attack packet");
    assert_eq!(flags & l2_hot_combat_core::HITFLAG_MISS, 0, "no global night penalty in C4");
    assert!(damage > 0, "night hit still deals damage without night-penalty skills");
}

// ---------------------------------------------------------------------------
// #331/#293: hot soulshot/spiritshot load, consume and damage multipliers
// ---------------------------------------------------------------------------

#[test]
fn hot_melee_soulshot_applies_on_hit_and_discharges_on_miss() {
    let hit_seed = seed_with_first_roll(|roll| roll < 0.5);

    // Control: same weapon/seed without an auto soulshot.
    let mut control = build_world(
        "shot_melee_hit_control",
        WorldSpec {
            equipped: &[(2, 7)], // Long Sword: no-grade, etc.soulshot=2
            carried: &[(1835, 10)],
            seed: hit_seed,
            ..base_spec()
        },
    );
    let (pkts, hit_at, swing_end) = start_melee_swing(&mut control);
    let (control_damage, control_flags) = attack_damage_and_flags(&pkts);
    assert_eq!(control_flags & 0x10, 0, "no HITFLAG_USESS without a loaded soulshot");
    assert_eq!(owned_amount(&control, 1835), 10, "control consumes no shots");
    assert_eq!(session_shots(&control).0, false);
    let mut out = Vec::new();
    tick_combat(&control.world_data, &control.store, &mut control.state, hit_at, &mut out);
    tick_combat(&control.world_data, &control.store, &mut control.state, swing_end, &mut out);
    assert_eq!(session_shots(&control).0, false);
    assert_eq!(owned_amount(&control, 1835), 10);

    // Shot: auto soulshot loads at swing start (8 left), hit doubles P.Atk.
    let mut shot = build_world(
        "shot_melee_hit",
        WorldSpec {
            equipped: &[(2, 7)],
            carried: &[(1835, 10)],
            seed: hit_seed,
            ..base_spec()
        },
    );
    set_auto_shots(&mut shot, &[1835]);
    let (pkts, hit_at, swing_end) = start_melee_swing(&mut shot);
    assert_eq!(owned_amount(&shot, 1835), 8, "auto swing charge uses weapon cost 2");
    assert!(session_shots(&shot).0, "soulshot loaded during the swing");
    assert!(
        pkts.iter().any(|p| p.first() == Some(&0x48)),
        "swing charge broadcasts the 0x48 shot animation"
    );
    let (damage, flags) = attack_damage_and_flags(&pkts);
    assert_eq!(flags & 0x10, 0x10, "landed soulshot hit sets HITFLAG_USESS");
    assert_eq!(flags & 0x0f, 0, "no-grade weapon carries grade bits 0");
    assert!(damage > 0 && control_damage > 0);
    assert!(
        (i64::from(damage) - 2 * i64::from(control_damage)).abs() <= 1,
        "soulshot doubles P.Atk: shot {damage} vs control {control_damage}"
    );
    let mut out = Vec::new();
    tick_combat(&shot.world_data, &shot.store, &mut shot.state, hit_at, &mut out);
    assert!(session_shots(&shot).0, "shot stays loaded until swing completion");
    tick_combat(&shot.world_data, &shot.store, &mut shot.state, swing_end, &mut out);
    assert!(!session_shots(&shot).0, "soulshot discharges at swing completion");
    assert_eq!(owned_amount(&shot, 1835), 8, "no second charge at swing end");

    // Miss: the already-charged shot still discharges at swing completion.
    let miss_seed = seed_with_first_roll(|roll| roll > 0.99);
    let mut miss = build_world(
        "shot_melee_miss",
        WorldSpec {
            equipped: &[(2, 7)],
            carried: &[(1835, 10)],
            seed: miss_seed,
            ..base_spec()
        },
    );
    set_auto_shots(&mut miss, &[1835]);
    let hp_before = miss.entity_hp(miss.mob_id);
    let (pkts, hit_at, swing_end) = start_melee_swing(&mut miss);
    assert_eq!(owned_amount(&miss, 1835), 8, "charge still consumed on a miss");
    assert!(session_shots(&miss).0);
    let (damage, flags) = attack_damage_and_flags(&pkts);
    assert_eq!(damage, 0);
    assert_eq!(flags, l2_hot_combat_core::HITFLAG_MISS, "miss never carries HITFLAG_USESS");
    let mut out = Vec::new();
    tick_combat(&miss.world_data, &miss.store, &mut miss.state, hit_at, &mut out);
    tick_combat(&miss.world_data, &miss.store, &mut miss.state, swing_end, &mut out);
    assert_eq!(miss.entity_hp(miss.mob_id), hp_before, "missed swing deals no damage");
    assert!(!session_shots(&miss).0, "missed swing still discharges the loaded soulshot");
    assert_eq!(owned_amount(&miss, 1835), 8, "miss does not consume a second charge");

    // Grade flag: D-grade Bastard Sword (69) accepts D-grade Soulshot 1463 and
    // reports HITFLAG_USESS | grade 1; no-grade 1835 cannot load on it.
    let mut d_grade = build_world(
        "shot_melee_d_grade",
        WorldSpec {
            equipped: &[(69, 7)],
            carried: &[(1463, 10)],
            seed: hit_seed,
            ..base_spec()
        },
    );
    set_auto_shots(&mut d_grade, &[1463]);
    let (pkts, _hit_at, _swing_end) = start_melee_swing(&mut d_grade);
    let (damage, flags) = attack_damage_and_flags(&pkts);
    assert!(damage > 0);
    assert_eq!(flags & 0x1f, 0x11, "HITFLAG_USESS (0x10) | D-grade flag 1");
    assert_eq!(owned_amount(&d_grade, 1463), 8, "Bastard Sword costs two shots");

    let mut mismatch = build_world(
        "shot_melee_grade_mismatch",
        WorldSpec {
            equipped: &[(69, 7)],
            carried: &[(1835, 10)],
            seed: hit_seed,
            ..base_spec()
        },
    );
    set_auto_shots(&mut mismatch, &[1835]);
    let (pkts, _hit_at, _swing_end) = start_melee_swing(&mut mismatch);
    let (damage, flags) = attack_damage_and_flags(&pkts);
    assert!(damage > 0);
    assert_eq!(flags & 0x10, 0, "no-grade 1835 must not load on a D-grade weapon");
    assert_eq!(owned_amount(&mismatch, 1835), 10, "incompatible shot is not consumed");
}

#[test]
fn hot_physical_skills_use_loaded_soulshot() {
    let land_seed = seed_with_first_roll(|roll| roll < 0.5);

    // Power Strike (3), Long Sword cost 2: soulshot reloads at cast start and
    // clears at landing; damage includes the doubled P.Atk term.
    let mut control = build_world(
        "shot_power_strike_control",
        WorldSpec {
            equipped: &[(2, 7)],
            carried: &[(1835, 10)],
            skills: &[(3, 6)],
            seed: land_seed,
            ..base_spec()
        },
    );
    let control_hp_before = control.entity_hp(control.mob_id);
    let control_pkts = request_skill(&mut control, 3);
    let control_hit = skill_started_time_for(&control_pkts, 3);
    let _ = land_skill(&mut control, control_hit);
    let control_damage = control_hp_before - control.entity_hp(control.mob_id);

    let mut shot = build_world(
        "shot_power_strike",
        WorldSpec {
            equipped: &[(2, 7)],
            carried: &[(1835, 10)],
            skills: &[(3, 6)],
            seed: land_seed,
            ..base_spec()
        },
    );
    set_auto_shots(&mut shot, &[1835]);
    let hp_before = shot.entity_hp(shot.mob_id);
    let pkts = request_skill(&mut shot, 3);
    let hit_ms = skill_started_time_for(&pkts, 3);
    assert_eq!(owned_amount(&shot, 1835), 8, "physical skill reloads weapon cost 2");
    assert!(session_shots(&shot).0, "soulshot loaded during physical cast");
    let _ = land_skill(&mut shot, hit_ms);
    let shot_damage = hp_before - shot.entity_hp(shot.mob_id);
    assert!(shot_damage > 0.0 && control_damage > 0.0);
    assert!(
        shot_damage > control_damage,
        "soulshot doubles the P.Atk term: shot {shot_damage} vs control {control_damage}"
    );
    assert_eq!(session_shots(&shot).0, false, "physical cast clears soulshot at landing");
    assert_eq!(owned_amount(&shot, 1835), 8, "no extra charge at landing");

    // Mortal Blow (16), Dagger cost 1: blow damage uses the doubled P.Atk term.
    let mut control_blow = build_world(
        "shot_mortal_control",
        WorldSpec {
            equipped: &[(10, 7)],
            carried: &[(1835, 10)],
            skills: &[(16, 6)],
            seed: land_seed,
            ..base_spec()
        },
    );
    let control_blow_hp_before = control_blow.entity_hp(control_blow.mob_id);
    let control_blow_pkts = request_skill(&mut control_blow, 16);
    let control_blow_hit = skill_started_time_for(&control_blow_pkts, 16);
    let _ = land_skill(&mut control_blow, control_blow_hit);
    let control_blow_damage = control_blow_hp_before - control_blow.entity_hp(control_blow.mob_id);

    let mut shot_blow = build_world(
        "shot_mortal_blow",
        WorldSpec {
            equipped: &[(10, 7)],
            carried: &[(1835, 10)],
            skills: &[(16, 6)],
            seed: land_seed,
            ..base_spec()
        },
    );
    set_auto_shots(&mut shot_blow, &[1835]);
    let hp_before = shot_blow.entity_hp(shot_blow.mob_id);
    let pkts = request_skill(&mut shot_blow, 16);
    let hit_ms = skill_started_time_for(&pkts, 16);
    assert_eq!(owned_amount(&shot_blow, 1835), 9, "dagger costs one soulshot");
    assert!(session_shots(&shot_blow).0);
    let _ = land_skill(&mut shot_blow, hit_ms);
    let shot_blow_damage = hp_before - shot_blow.entity_hp(shot_blow.mob_id);
    assert!(shot_blow_damage > control_blow_damage);
    assert_eq!(shot_blow.session().soulshot_state, 2, "first fatal blow retains soulshot state == 2");
    assert_eq!(session_shots(&shot_blow).0, true, "retained state == 2 keeps soulshot active for next blow");
    assert_eq!(
        session_shots(&shot_blow).0,
        shot_blow.session().soulshot_state != 0,
        "soulshot_loaded must mirror soulshot_state != 0"
    );
    assert_eq!(owned_amount(&shot_blow, 1835), 9);

    let reset_blow_round = |w: &mut CombatWorld, skill_id: u32, seed: u64| {
        {
            let sess = w.state.sessions.get_mut(&1).expect("session");
            sess.auto_soulshots.clear();
            sess.skill_reuse_until.remove(&skill_id);
            sess.combat.active_cast = None;
            sess.combat.swing_end_ms = 0;
        }
        if let Some(m) = w.state.hot_world.get_entity(w.mob_id) {
            let _ = w.state.hot_world.set_vitals(w.mob_id, m.max_hp, m.max_hp, m.mp, m.max_mp, 0.0, 0.0);
            let _ = w.state.hot_world.set_flags(w.mob_id, m.flags | l2_hot_world_core::FLAG_ALIVE);
        }
        if let Some(npc) = w.state.npc_world.npcs.get_mut(&w.mob_id) {
            npc.dead = false;
        }
        if let Some(p) = w.state.hot_world.get_entity(w.player_id) {
            let _ = w.state.hot_world.set_vitals(w.player_id, p.max_hp, p.max_hp, p.max_mp, p.max_mp, p.cp, p.max_cp);
        }
        w.state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
    };

    // (a) Mortal Blow -> Mortal Blow: discharges retained state == 2 -> 0 (NO manual loaded reset!).
    reset_blow_round(&mut shot_blow, 16, land_seed);
    let hp_before2 = shot_blow.entity_hp(shot_blow.mob_id);
    let pkts2 = request_skill(&mut shot_blow, 16);
    let hit_ms2 = skill_started_time_for(&pkts2, 16);
    assert_eq!(shot_blow.session().soulshot_state, 2);
    assert_eq!(session_shots(&shot_blow).0, true);
    let _ = land_skill(&mut shot_blow, hit_ms2);
    let shot_blow_damage2 = hp_before2 - shot_blow.entity_hp(shot_blow.mob_id);
    assert!(shot_blow_damage2 > control_blow_damage, "second mortal blow consumes retained state 2 bonus");
    assert_eq!(shot_blow.session().soulshot_state, 0, "second blow discharges retained state 2 -> 0");
    assert_eq!(session_shots(&shot_blow).0, false, "soulshot cleared after state 2 discharge");
    assert_eq!(owned_amount(&shot_blow, 1835), 9, "exactly 1 soulshot spent across 1 -> 2 -> 0 pair");

    // (b) Mortal Blow -> Backstab -> Backstab: Backstab discharges state 2 -> 0 (never sticks at 2).
    let mut backstab_control = build_world(
        "shot_backstab_control",
        WorldSpec {
            equipped: &[(10, 7)],
            carried: &[(1835, 10)],
            skills: &[(16, 6), (30, 1)],
            seed: land_seed,
            ..base_spec()
        },
    );
    let bc_hp = backstab_control.entity_hp(backstab_control.mob_id);
    let bc_pkts = request_skill(&mut backstab_control, 30);
    let _ = land_skill(&mut backstab_control, skill_started_time_for(&bc_pkts, 30));
    let bc_dmg = bc_hp - backstab_control.entity_hp(backstab_control.mob_id);
    assert!(bc_dmg > 0.0, "Backstab control must land positive damage from behind");

    let mut blow_bs = build_world(
        "shot_mortal_then_backstab",
        WorldSpec {
            equipped: &[(10, 7)],
            carried: &[(1835, 10)],
            skills: &[(16, 6), (30, 1)],
            seed: land_seed,
            ..base_spec()
        },
    );
    set_auto_shots(&mut blow_bs, &[1835]);
    let pkts = request_skill(&mut blow_bs, 16);
    let _ = land_skill(&mut blow_bs, skill_started_time_for(&pkts, 16));
    assert_eq!(blow_bs.session().soulshot_state, 2);
    assert_eq!(session_shots(&blow_bs).0, true);
    assert_eq!(owned_amount(&blow_bs, 1835), 9);

    reset_blow_round(&mut blow_bs, 30, land_seed);
    let bs_pkts1 = request_skill(&mut blow_bs, 30);
    let _ = land_skill(&mut blow_bs, skill_started_time_for(&bs_pkts1, 30));
    assert_eq!(blow_bs.session().soulshot_state, 0, "Backstab must discharge retained state 2 -> 0");
    assert_eq!(session_shots(&blow_bs).0, false);
    assert_eq!(owned_amount(&blow_bs, 1835), 9);

    reset_blow_round(&mut blow_bs, 30, land_seed);
    let bs_hp2 = blow_bs.entity_hp(blow_bs.mob_id);
    let bs_pkts2 = request_skill(&mut blow_bs, 30);
    let _ = land_skill(&mut blow_bs, skill_started_time_for(&bs_pkts2, 30));
    let bs_dmg2 = bs_hp2 - blow_bs.entity_hp(blow_bs.mob_id);
    assert_eq!(bs_dmg2, bc_dmg, "second Backstab without reload must not receive free soulshot boost");
    assert_eq!(blow_bs.session().soulshot_state, 0);
    assert_eq!(session_shots(&blow_bs).0, false);

    // (c) Mortal Blow -> non-blow physical skill (Power Strike 3): must clear state 2 -> 0.
    let mut blow_ps = build_world(
        "shot_mortal_then_powerstrike",
        WorldSpec {
            equipped: &[(10, 7)],
            carried: &[(1835, 10)],
            skills: &[(16, 6), (3, 6)],
            seed: land_seed,
            ..base_spec()
        },
    );
    set_auto_shots(&mut blow_ps, &[1835]);
    let pkts = request_skill(&mut blow_ps, 16);
    let _ = land_skill(&mut blow_ps, skill_started_time_for(&pkts, 16));
    assert_eq!(blow_ps.session().soulshot_state, 2);
    assert_eq!(session_shots(&blow_ps).0, true);

    reset_blow_round(&mut blow_ps, 3, land_seed);
    if let Some(a) = blow_ps.state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
        a.paperdoll[7].self_id = 2; // Long Sword for non-blow Power Strike (3)
        a.combat.weapon_kind = l2_hot_combat_core::WeaponKind::Sword;
    }
    let ps_pkts = request_skill(&mut blow_ps, 3);
    let _ = land_skill(&mut blow_ps, skill_started_time_for(&ps_pkts, 3));
    assert_eq!(blow_ps.session().soulshot_state, 0, "non-blow physical skill must clear state 2 -> 0");
    assert_eq!(session_shots(&blow_ps).0, false);
    assert_eq!(owned_amount(&blow_ps, 1835), 9);

    // (d) Mortal Blow -> perfect-blocked blow (against a shielded player): must clear state 2 -> 0.
    // Note: NPCs have `shield_rate = 0.0`, so test shield block against a second player entity.
    let block_seed = seed_with_rolls(3, |r| r[0] < 0.5 && r[1] < 0.99 && r[2] < 0.01);
    let mut blow_blk = build_world(
        "shot_mortal_then_blocked_blow",
        WorldSpec {
            equipped: &[(10, 7)],
            carried: &[(1835, 10)],
            skills: &[(16, 6)],
            seed: land_seed,
            ..base_spec()
        },
    );
    set_auto_shots(&mut blow_blk, &[1835]);
    let pkts = request_skill(&mut blow_blk, 16);
    let _ = land_skill(&mut blow_blk, skill_started_time_for(&pkts, 16));
    assert_eq!(blow_blk.session().soulshot_state, 2);

    let shield_pid = blow_blk.player_id + 100;
    let p_snap = blow_blk.state.hot_world.get_entity(blow_blk.player_id).unwrap();
    let px = 0.0f32;
    let py = 0.0f32;
    let pz = 0.0f32;
    let _ = blow_blk.state.hot_world.set_position(blow_blk.player_id, px, py, pz);
    blow_blk.state.aoi_grid.upsert(blow_blk.player_id, f64::from(px), f64::from(py));
    let mut target_sess = ConnSession::new([0u8; 8]);
    target_sess.phase = ConnPhase::InWorld;
    let mut target_actor = blow_blk.session().actor.clone().expect("actor");
    target_actor.char_id = i64::from(shield_pid);
    target_actor.name = "HeadlessShieldTarget".to_string();
    target_actor.combat.shield_rate = 100.0;
    target_actor.combat.shield_def_angle = 360.0;
    target_actor.combat.shield_p_def = 100.0;
    target_sess.actor = Some(target_actor);
    blow_blk.state.sessions.insert(2, target_sess);
    blow_blk.state.char_to_conn.insert(i64::from(shield_pid), 2);
    let _ = blow_blk.state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
        entity_id: shield_pid,
        flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_REAL_PLAYER,
        hp: 10_000.0,
        max_hp: 10_000.0,
        mp: 100.0,
        max_mp: 100.0,
        cp: 0.0,
        max_cp: 0.0,
        hp_regen: 0.0,
        mp_regen: 0.0,
        cp_regen: 0.0,
        x: px + 25.0,
        y: py,
        z: pz,
        move_speed: p_snap.move_speed,
        aggro_radius: 0.0,
        aggro_eligible_at_ms: 0,
        lod_tier: p_snap.lod_tier,
    });
    blow_blk.state.aoi_grid.upsert(shield_pid, f64::from(px + 25.0), f64::from(py));
    reset_blow_round(&mut blow_blk, 16, block_seed);
    if let Some(sess) = blow_blk.state.sessions.get_mut(&1) {
        sess.known_actors.insert(i64::from(shield_pid));
        sess.target_id = Some(shield_pid as i32);
    }
    let hp_blk_before = blow_blk.entity_hp(shield_pid);
    let mut blk_out = Vec::new();
    handle_skill_use_request(&blow_blk.world_data, &blow_blk.store, &mut blow_blk.state, 1, 16, true, &mut blk_out);
    let blk_pkts = packets_of(&blk_out);
    assert!(
        blk_pkts.iter().any(|p| p.first() == Some(&0x48)),
        "expected SkillStarted (0x48) for shielded player target, got ops={:?} captions={:?}",
        opcodes(&blk_pkts),
        console_captions(&blk_pkts)
    );
    let _ = land_skill(&mut blow_blk, skill_started_time_for(&blk_pkts, 16));
    assert_eq!(
        hp_blk_before - blow_blk.entity_hp(shield_pid),
        1.0,
        "positive control: second blow actually hit SHIELD_DEFENSE_PERFECT_BLOCK"
    );
    assert_eq!(blow_blk.session().soulshot_state, 0, "blocked blow must clear state 2 -> 0");
    assert_eq!(session_shots(&blow_blk).0, false);
}

#[test]
fn hot_magic_spiritshot_scales_cast_time_and_damage_and_resisted_cast_clears() {
    let land_seed = seed_with_first_roll(|roll| roll < 0.5);
    let mut control = build_world(
        "shot_wind_control",
        WorldSpec {
            equipped: &[(6, 7)], // Apprentice's Wand: etc.spiritshot=1
            carried: &[(2509, 10)],
            skills: &[(1177, 5)],
            seed: land_seed,
            ..base_spec()
        },
    );
    let cast_spd = f64::from(control.session().actor.as_ref().expect("actor").cast_spd);
    let expected_control_hit = l2_c4_protocol::wire::js_num_to_wire_i32(
        l2_hot_combat_core::calc_skill_hit_time(4000.0, cast_spd, true, false, false),
    );
    let expected_shot_hit = l2_c4_protocol::wire::js_num_to_wire_i32(
        l2_hot_combat_core::calc_skill_hit_time(4000.0, cast_spd, true, true, false),
    );
    let control_hp_before = control.entity_hp(control.mob_id);
    let control_pkts = request_skill(&mut control, 1177);
    let control_hit = skill_started_time_for(&control_pkts, 1177);
    assert_eq!(control_hit, expected_control_hit, "no-shot cast time");
    let _ = land_skill(&mut control, control_hit);
    let control_damage = control_hp_before - control.entity_hp(control.mob_id);
    assert_eq!(owned_amount(&control, 2509), 10);
    assert_eq!(session_shots(&control), (false, false, false));

    let mut shot = build_world(
        "shot_wind_spiritshot",
        WorldSpec {
            equipped: &[(6, 7)],
            carried: &[(2509, 10)],
            skills: &[(1177, 5)],
            seed: land_seed,
            ..base_spec()
        },
    );
    set_auto_shots(&mut shot, &[2509]);
    let hp_before = shot.entity_hp(shot.mob_id);
    let pkts = request_skill(&mut shot, 1177);
    let shot_hit = skill_started_time_for(&pkts, 1177);
    assert_eq!(owned_amount(&shot, 2509), 9, "magic cast reloads weapon cost 1");
    assert_eq!(session_shots(&shot), (false, true, false), "spiritshot loaded during cast");
    assert_eq!(shot_hit, expected_shot_hit, "spiritshot cast time is floor(x*0.70)");
    assert!(shot_hit < control_hit);
    let _ = land_skill(&mut shot, shot_hit);
    let shot_damage = hp_before - shot.entity_hp(shot.mob_id);
    assert!(shot_damage > 0.0 && control_damage > 0.0);
    assert!(
        shot_damage > control_damage,
        "spiritshot doubles M.Atk before sqrt: shot {shot_damage} vs control {control_damage}"
    );
    let ratio = shot_damage / control_damage;
    assert!((1.2..=1.6).contains(&ratio), "magic shot damage ratio {ratio} near sqrt(2)");
    assert_eq!(session_shots(&shot), (false, false, false), "magic cast clears spiritshot at landing");
    assert_eq!(owned_amount(&shot, 2509), 9, "no extra charge at landing");

    // Resisted Poison (129): high roll resists the debuff, but the cast still
    // clears the charged spiritshot at landing.
    let resist_seed = seed_with_first_roll(|roll| roll > 0.995);
    let mut resisted = build_world(
        "shot_poison_resisted",
        WorldSpec {
            equipped: &[(6, 7)],
            carried: &[(2509, 10)],
            skills: &[(129, 1)],
            seed: resist_seed,
            ..base_spec()
        },
    );
    set_auto_shots(&mut resisted, &[2509]);
    let hp_before = resisted.entity_hp(resisted.mob_id);
    let pkts = request_skill(&mut resisted, 129);
    let hit_ms = skill_started_time_for(&pkts, 129);
    assert_eq!(owned_amount(&resisted, 2509), 9);
    assert_eq!(session_shots(&resisted), (false, true, false));
    let _ = land_skill(&mut resisted, hit_ms);
    assert_eq!(resisted.entity_hp(resisted.mob_id), hp_before);
    let applied = resisted
        .state
        .npc_world
        .npc_effects
        .get(&resisted.mob_id)
        .is_some_and(|effects| effects.iter().any(|effect| effect.id == 129));
    assert!(!applied, "resisted Poison must not land its debuff");
    assert_eq!(
        session_shots(&resisted),
        (false, false, false),
        "resisted cast still clears loaded spiritshot at landing"
    );
    assert_eq!(owned_amount(&resisted, 2509), 9, "charge consumed once at cast start");
}

#[test]
fn hot_charge_spender_uses_loaded_soulshot_and_charge_failure_keeps_it() {
    let seed = seed_with_first_roll(|roll| roll < 0.5);

    // Control: Focus Sonic (8) grants one charge; Sonic Blaster (6) spends it
    // without a loaded soulshot.
    let mut control = build_world(
        "shot_charge_control",
        WorldSpec {
            equipped: &[(2, 7)], // Long Sword: etc.soulshot=2
            carried: &[(1835, 10)],
            skills: &[(6, 1), (8, 1)],
            seed,
            ..base_spec()
        },
    );
    let pkts = request_skill(&mut control, 8);
    let hit = skill_started_time_for(&pkts, 8);
    let _ = land_skill(&mut control, hit);
    let hp_before = control.entity_hp(control.mob_id);
    let pkts = request_skill(&mut control, 6);
    let hit = skill_started_time_for(&pkts, 6);
    let _ = land_skill(&mut control, hit);
    let control_damage = hp_before - control.entity_hp(control.mob_id);
    assert!(control_damage > 0.0, "control Sonic Blaster deals damage");
    assert_eq!(owned_amount(&control, 1835), 10);

    // Shot: Sonic Blaster reloads the auto soulshot at cast start and uses the
    // doubled P.Atk term in the charge-spender formula; landing clears it.
    let mut shot = build_world(
        "shot_charge_loaded",
        WorldSpec {
            equipped: &[(2, 7)],
            carried: &[(1835, 10)],
            skills: &[(6, 1), (8, 1)],
            seed,
            ..base_spec()
        },
    );
    set_auto_shots(&mut shot, &[1835]);
    let pkts = request_skill(&mut shot, 8);
    let hit = skill_started_time_for(&pkts, 8);
    let _ = land_skill(&mut shot, hit);
    assert_eq!(
        owned_amount(&shot, 1835),
        10,
        "Focus Sonic has ssBoost 0, so it does not consume a soulshot"
    );
    let hp_before = shot.entity_hp(shot.mob_id);
    let pkts = request_skill(&mut shot, 6);
    let hit = skill_started_time_for(&pkts, 6);
    assert_eq!(owned_amount(&shot, 1835), 8, "Sonic Blaster reloads weapon cost 2");
    assert!(session_shots(&shot).0, "soulshot loaded during the charge-spender cast");
    let _ = land_skill(&mut shot, hit);
    let shot_damage = hp_before - shot.entity_hp(shot.mob_id);
    assert!(
        shot_damage > control_damage,
        "soulshot doubles the P.Atk term: shot {shot_damage} vs control {control_damage}"
    );
    assert!(!session_shots(&shot).0, "charge-spender landing clears soulshot");
    assert_eq!(owned_amount(&shot, 1835), 8, "no extra charge at landing");

    // Charge failure at landing: JS consumes required charges before damage/
    // clear and returns, leaving the already-loaded shot set. Simulate charges
    // disappearing after the cast began (e.g. expiry).
    let mut failed = build_world(
        "shot_charge_failure",
        WorldSpec {
            equipped: &[(2, 7)],
            carried: &[(1835, 10)],
            skills: &[(6, 1), (8, 1)],
            seed,
            ..base_spec()
        },
    );
    set_auto_shots(&mut failed, &[1835]);
    let pkts = request_skill(&mut failed, 8);
    let hit = skill_started_time_for(&pkts, 8);
    let _ = land_skill(&mut failed, hit);
    let hp_before = failed.entity_hp(failed.mob_id);
    let pkts = request_skill(&mut failed, 6);
    let hit = skill_started_time_for(&pkts, 6);
    assert_eq!(owned_amount(&failed, 1835), 8);
    assert!(session_shots(&failed).0);
    failed.state.sessions.get_mut(&1).unwrap().charges = 0;
    let land_pkts = land_skill(&mut failed, hit);
    assert!(
        opcodes(&land_pkts).contains(&0x25),
        "missing landing charges sends ActionFailed: {:?}",
        opcodes(&land_pkts)
    );
    assert_eq!(
        failed.entity_hp(failed.mob_id),
        hp_before,
        "charge failure deals no damage"
    );
    assert!(
        session_shots(&failed).0,
        "charge failure leaves the loaded soulshot set like JS"
    );
    assert_eq!(owned_amount(&failed, 1835), 8);
    assert!(
        failed.session().combat.active_cast.is_none(),
        "charge failure ends the cast without recovery"
    );
}

#[test]
fn hot_effect_land_distinguishes_loaded_spiritshot_modifier() {
    // Level 1 keeps Poison's land chance below the 99% clamp so the 150
    // spiritshot effect-land modifier is observable: choose a roll between the
    // unshot and spiritshot chances and assert the effect applies only with it.
    let probe = build_world(
        "shot_effect_land_probe",
        WorldSpec {
            equipped: &[(6, 7)], // Apprentice's Wand: etc.spiritshot=1
            carried: &[(2509, 10)],
            skills: &[(129, 1)],
            level: 1,
            seed: 1,
            ..base_spec()
        },
    );
    let (actor_level, actor_m_atk) = {
        let actor = probe.session().actor.as_ref().expect("actor");
        (f64::from(actor.level.max(1)), actor.combat.m_atk)
    };
    let def = probe.world_data.skill_def(129).expect("Poison");
    let level_def = def.resolve_level_def(1).expect("Poison level 1");
    let semantic = resolve_rule(
        129,
        1,
        &def.name,
        level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    let magic = semantic.is_magic.unwrap_or(def.spell);
    let effect = semantic.effect.as_deref().unwrap_or("");
    let effect_trait = semantic
        .effect_trait
        .as_deref()
        .filter(|s| !s.trim().is_empty());
    let trait_name = semantic.trait_name.as_str();
    let effective_trait = effect_trait.unwrap_or(trait_name);
    let effect_depend = resolve_effect_level_depend(
        semantic.level_depend,
        effect,
        effective_trait,
        trait_name,
    );
    let resist_stat = debuff_resist_stat_code(effective_trait, effect);
    assert_eq!(resist_stat, STAT_MEN, "Poison resists on MEN");
    let chance = |spiritshot: bool| {
        calc_skill_effect_success_rate(
            semantic.base_land_rate.unwrap_or(100.0),
            magic,
            actor_m_atk,
            32.0, // Gremlin m_def
            false,
            spiritshot,
            false,
            actor_level,
            1.0, // Gremlin level
            semantic.magic_level.unwrap_or(0.0),
            effect_depend,
            1.0, // no trait resist modifiers on the test Gremlin
            resist_stat,
            10, // Gremlin base_men
        )
    };
    let plain_chance = chance(false);
    let shot_chance = chance(true);
    assert!(
        shot_chance > plain_chance + 1.0,
        "150 modifier must lift Poison chance: plain={plain_chance} shot={shot_chance}"
    );
    assert!(plain_chance < 99.0 && shot_chance <= 99.0);
    let seed = seed_with_first_roll(|roll| {
        let pct = roll * 100.0;
        pct > plain_chance && pct <= shot_chance
    });

    // Control: same roll resists without a loaded spiritshot.
    let mut control = build_world(
        "shot_effect_land_control",
        WorldSpec {
            equipped: &[(6, 7)],
            carried: &[(2509, 10)],
            skills: &[(129, 1)],
            level: 1,
            seed,
            ..base_spec()
        },
    );
    let hp_before = control.entity_hp(control.mob_id);
    let pkts = request_skill(&mut control, 129);
    let hit = skill_started_time_for(&pkts, 129);
    let _ = land_skill(&mut control, hit);
    let control_applied = control
        .state
        .npc_world
        .npc_effects
        .get(&control.mob_id)
        .is_some_and(|effects| effects.iter().any(|effect| effect.id == 129));
    assert!(
        !control_applied,
        "plain chance {plain_chance} must resist roll seed {seed}"
    );
    assert_eq!(control.entity_hp(control.mob_id), hp_before);
    assert_eq!(owned_amount(&control, 2509), 10);
    assert_eq!(session_shots(&control), (false, false, false));

    // Shot: auto spiritshot raises the same roll over the 150-modified chance.
    let mut shot = build_world(
        "shot_effect_land_shot",
        WorldSpec {
            equipped: &[(6, 7)],
            carried: &[(2509, 10)],
            skills: &[(129, 1)],
            level: 1,
            seed,
            ..base_spec()
        },
    );
    set_auto_shots(&mut shot, &[2509]);
    let hp_before = shot.entity_hp(shot.mob_id);
    let pkts = request_skill(&mut shot, 129);
    let hit = skill_started_time_for(&pkts, 129);
    assert_eq!(owned_amount(&shot, 2509), 9);
    assert_eq!(session_shots(&shot), (false, true, false));
    let _ = land_skill(&mut shot, hit);
    let shot_applied = shot
        .state
        .npc_world
        .npc_effects
        .get(&shot.mob_id)
        .is_some_and(|effects| effects.iter().any(|effect| effect.id == 129));
    assert!(
        shot_applied,
        "150 shot chance {shot_chance} must land roll seed {seed}"
    );
    assert_eq!(
        session_shots(&shot),
        (false, false, false),
        "landing clears the loaded shot after effect resolution"
    );
    assert_eq!(shot.entity_hp(shot.mob_id), hp_before, "Poison is effect-only");
    assert_eq!(owned_amount(&shot, 2509), 9);
}

// ---------------------------------------------------------------------------
// D3a target/PvP/race/undead damage modifiers (#330 / #293)
// ---------------------------------------------------------------------------

fn expected_target_melee_damage(
    stats: &PlayerCombatStats,
    spread: f64,
    p_def: f64,
    modifier: f64,
) -> i32 {
    js_round(calc_melee_damage(
        stats.p_atk,
        stats.p_atk_rnd,
        p_def,
        false,
        false,
        0.0,
        1.0,
        0.0,
        spread,
    ) * modifier) as i32
}

/// Runs one normal melee swing with a fixed RNG seed. The melee roll order is
/// hit, perfect block, block, crit, spread; the seed predicate keeps the hit
/// landing and non-critical so the expected non-crit formula is exact.
fn melee_swing(
    w: &mut CombatWorld,
    seed_pred: impl Fn(&[f64], f64) -> bool,
) -> (i32, u8, PlayerCombatStats, f64) {
    let stats = w.session().actor.as_ref().unwrap().combat;
    let seed = seed_with_rolls(5, |r| seed_pred(r, stats.crit_rate));
    w.state.npc_world.rng = CombatRng::new(seed);
    let rt = test_runtime(w);
    let mut out = Vec::new();
    rt.on_action(&mut w.state, 1, w.mob_id as i32, &mut out);
    let pkts = packets_of(&out);
    let (src, dst, damage, flags) =
        attack_packet(&pkts).unwrap_or_else(|| panic!("melee Attack (0x05) expected, got {:?}", opcodes(&pkts)));
    assert_eq!((src, dst), (w.player_id as i32, w.mob_id as i32));
    let mut rng = CombatRng::new(seed);
    let _hit = rng.next_f64();
    let _perfect = rng.next_f64();
    let _block = rng.next_f64();
    let _crit = rng.next_f64();
    let spread = rng.next_f64();
    (damage, flags, stats, spread)
}

/// Starts and lands one offensive cast with a fixed RNG seed.
fn cast_landed_damage(
    w: &mut CombatWorld,
    skill_id: i32,
    seed: u64,
) -> (i32, PlayerCombatStats, PlayerActiveCast) {
    let pkts = request_skill(w, skill_id);
    assert!(
        opcodes(&pkts).contains(&0x48),
        "skill {skill_id} must start casting: {:?}",
        opcodes(&pkts)
    );
    let hit_ms = skill_started_hit_time(&pkts);
    let cast = w.session().combat.active_cast.expect("active cast before landing");
    let stats = w.session().actor.as_ref().unwrap().combat;
    w.state.npc_world.rng = CombatRng::new(seed);
    let pkts = land_skill(w, hit_ms);
    let damage = actor_hit_damage(&pkts)
        .unwrap_or_else(|| panic!("actor hit ConsoleText expected, got {:?}", opcodes(&pkts)));
    (damage, stats, cast)
}

/// Holy Blade 196 toggle adds pAtkUndeadMul 1.3; only undead targets take the
/// bonus in hot melee (`Attack.hitModifier` -> `HitRules.targetModifier`).
#[test]
fn melee_applies_undead_bonus_from_holy_blade_toggle() {
    let build = |tag: &str, undead: bool, race: &str| {
        build_world(
            tag,
            WorldSpec {
                equipped: &[(SWORD_ID, 7)],
                skills: &[(196, 1)],
                mob_undead: undead,
                mob_race: race,
                ..base_spec()
            },
        )
    };
    let non_crit_hit = |r: &[f64], crit_rate: f64| r[0] < 0.97 && r[3] * 1000.0 >= crit_rate;

    // Undead target: toggling Holy Blade raises the recorded snapshot to 1.3.
    let mut undead = build("tm_undead", true, "undead");
    let pkts = request_skill(&mut undead, 196);
    assert!(has_toggle_effect(&undead, 196), "Holy Blade active: {:?}", opcodes(&pkts));
    let stats = undead.session().actor.as_ref().unwrap().combat;
    assert!(
        (stats.damage_modifiers.p_atk_undead_mul - 1.3).abs() < 1e-9,
        "full snapshot pAtkUndeadMul: {}",
        stats.damage_modifiers.p_atk_undead_mul
    );
    assert!((mods_now(&undead).p_atk_undead_mul - 1.3).abs() < 1e-9);
    let (damage, _flags, stats, spread) = melee_swing(&mut undead, non_crit_hit);
    let expected = expected_target_melee_damage(&stats, spread, 39.0, 1.3);
    assert_eq!(damage, expected, "undead target takes the 1.3x Holy Blade bonus");

    // Positive control without the toggle: same seed path, modifier 1.0.
    let mut baseline = build("tm_undead_baseline", true, "undead");
    let (base_damage, _flags, base_stats, base_spread) = melee_swing(&mut baseline, non_crit_hit);
    let base_expected = expected_target_melee_damage(&base_stats, base_spread, 39.0, 1.0);
    assert_eq!(base_damage, base_expected, "no toggle means no undead bonus");
    assert!(damage > base_damage, "Holy Blade raises melee damage on undead");

    // Negative target: the same active toggle does not boost a living target.
    let mut living = build("tm_living_with_toggle", false, "humanoid");
    let pkts = request_skill(&mut living, 196);
    assert!(has_toggle_effect(&living, 196), "Holy Blade active: {:?}", opcodes(&pkts));
    let (living_damage, _flags, living_stats, living_spread) =
        melee_swing(&mut living, non_crit_hit);
    let living_expected = expected_target_melee_damage(&living_stats, living_spread, 39.0, 1.0);
    assert_eq!(living_damage, living_expected, "living target ignores pAtkUndeadMul");
}

/// Eye of Hunter 359 buff adds pAtk-animals/plants/insects 1.5; the matching
/// target race multiplies hot melee damage and an unmapped race does not.
#[test]
fn melee_applies_race_bonus_from_eye_of_hunter_buff() {
    let build = |tag: &str, race: &str| {
        build_world(
            tag,
            WorldSpec {
                equipped: &[(SWORD_ID, 7)],
                skills: &[(359, 1)],
                mob_race: race,
                ..base_spec()
            },
        )
    };
    let non_crit_hit = |r: &[f64], crit_rate: f64| r[0] < 0.97 && r[3] * 1000.0 >= crit_rate;
    let cast_buff = |w: &mut CombatWorld| {
        let pkts = request_skill(w, 359);
        assert!(
            opcodes(&pkts).contains(&0x48),
            "Eye of Hunter cast must start: {:?}",
            opcodes(&pkts)
        );
        let hit_ms = skill_started_hit_time(&pkts);
        let _ = land_skill(w, hit_ms);
        let mods = mods_now(w);
        assert!((mods.p_atk_animals_mul - 1.5).abs() < 1e-9, "Eye of Hunter animals: {}", mods.p_atk_animals_mul);
        assert!((mods.p_atk_plants_mul - 1.5).abs() < 1e-9);
        assert!((mods.p_atk_insects_mul - 1.5).abs() < 1e-9);
    };

    let mut animal = build("tm_animal", "animal");
    cast_buff(&mut animal);
    let stats = animal.session().actor.as_ref().unwrap().combat;
    assert!((stats.damage_modifiers.attacker_bonus_mul("pAtk-animals") - 1.5).abs() < 1e-9);
    let (damage, _flags, stats, spread) = melee_swing(&mut animal, non_crit_hit);
    let expected = expected_target_melee_damage(&stats, spread, 39.0, 1.5);
    assert_eq!(damage, expected, "animal target takes the 1.5x race bonus");

    // Unmapped target race (humanoid) with the same buff stays at 1.0.
    let mut humanoid = build("tm_humanoid", "humanoid");
    cast_buff(&mut humanoid);
    let (humanoid_damage, _flags, humanoid_stats, humanoid_spread) =
        melee_swing(&mut humanoid, non_crit_hit);
    let humanoid_expected = expected_target_melee_damage(&humanoid_stats, humanoid_spread, 39.0, 1.0);
    assert_eq!(humanoid_damage, humanoid_expected, "unmapped race ignores race bonuses");
    assert!(damage > humanoid_damage, "race bonus raises melee damage on a matching race");
}

/// Bow auto-attacks read the target's bowWpnVuln passive (e.g. NPC 4071 0.5)
/// while a sword swing against the same target does not.
#[test]
fn melee_bow_weapon_vulnerability_scales_hot_damage() {
    let passive = DamageModifierStats {
        bow_wpn_vuln_mul: 0.5,
        ..DamageModifierStats::default()
    };
    let non_crit_hit = |r: &[f64], crit_rate: f64| r[0] < 0.97 && r[3] * 1000.0 >= crit_rate;

    let mut bow = build_world(
        "tm_bow_vuln",
        WorldSpec {
            equipped: &[(13, 14)],
            carried: &[(17, 10)],
            mob_passive_modifiers: passive,
            ..base_spec()
        },
    );
    let (bow_damage, _flags, bow_stats, bow_spread) = melee_swing(&mut bow, non_crit_hit);
    assert_eq!(
        bow_stats.weapon_kind,
        l2_hot_combat_core::WeaponKind::Bow,
        "Short Bow 13 equips as a bow"
    );
    let bow_expected = expected_target_melee_damage(&bow_stats, bow_spread, 39.0, 0.5);
    assert_eq!(bow_damage, bow_expected, "bow melee reads target bowWpnVuln 0.5");

    let mut sword = build_world(
        "tm_sword_no_vuln",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            mob_passive_modifiers: passive,
            ..base_spec()
        },
    );
    let (sword_damage, _flags, sword_stats, sword_spread) = melee_swing(&mut sword, non_crit_hit);
    let sword_expected = expected_target_melee_damage(&sword_stats, sword_spread, 39.0, 1.0);
    assert_eq!(sword_damage, sword_expected, "sword melee ignores bowWpnVuln");
}

/// Dagger blow skills read the target's daggerWpnVuln passive (NPC 4273 0.7)
/// and apply hitModifier * pvpMultiplier ('skill') before rounding.
#[test]
fn blow_applies_target_dagger_vulnerability() {
    // Mortal Blow 16 lands from behind/side; r[0] is the blow land roll and
    // r[1] the weapon spread roll.
    let seed = seed_with_rolls(2, |r| r[0] < 0.5);
    let build = |tag: &str, dagger_vuln: f64| {
        build_world(
            tag,
            WorldSpec {
                equipped: &[(DAGGER_ID, 7)],
                skills: &[(16, 1)],
                mob_passive_modifiers: DamageModifierStats {
                    dagger_wpn_vuln_mul: dagger_vuln,
                    ..DamageModifierStats::default()
                },
                ..base_spec()
            },
        )
    };
    let run = |w: &mut CombatWorld| {
        let (damage, stats, cast) = cast_landed_damage(w, 16, seed);
        let mut rng = CombatRng::new(seed);
        let _land = rng.next_f64();
        let spread = rng.next_f64();
        (damage, stats, cast, spread)
    };

    let mut vulnerable = build("tm_blow_dagger_vuln", 0.7);
    let (vuln_damage, vuln_stats, vuln_cast, vuln_spread) = run(&mut vulnerable);
    let spread_mul = 1.0 + (2.0 * vuln_spread.clamp(0.0, 1.0) - 1.0) * (vuln_stats.p_atk_rnd.max(0.0) / 100.0);
    let raw = l2_hot_combat_core::c4_blow_raw_damage(
        vuln_stats.p_atk,
        vuln_cast.power,
        1.0,
        spread_mul,
        1.0,
        1.0,
        0.0,
        0.0,
        1.0,
        1.0,
        1.0,
        0.0,
        39.0,
        false,
        false,
    );
    assert_eq!(
        vuln_damage,
        (raw * 0.7).trunc() as i32,
        "Mortal Blow applies target daggerWpnVuln 0.7"
    );

    let mut plain = build("tm_blow_plain", 1.0);
    let (plain_damage, plain_stats, plain_cast, plain_spread) = run(&mut plain);
    let plain_spread_mul = 1.0 + (2.0 * plain_spread.clamp(0.0, 1.0) - 1.0) * (plain_stats.p_atk_rnd.max(0.0) / 100.0);
    let plain_raw = l2_hot_combat_core::c4_blow_raw_damage(
        plain_stats.p_atk,
        plain_cast.power,
        1.0,
        plain_spread_mul,
        1.0,
        1.0,
        0.0,
        0.0,
        1.0,
        1.0,
        1.0,
        0.0,
        39.0,
        false,
        false,
    );
    assert_eq!(plain_damage, plain_raw.trunc() as i32);
    assert!(plain_damage > vuln_damage, "dagger vulnerability lowers blow damage");
}

/// Fire elemental weakness (NPC 4279/4102 fireVuln 1.15-1.3) multiplies magic
/// skill damage; a non-matching element does not.
#[test]
fn magic_skill_applies_elemental_vulnerability() {
    // Magic roll order for Flame Strike: r[0]/r[1] magic-level resist rolls,
    // r[2] magic crit. r[0] < 0.9 lands full (chance 99), r[2] misses the 8
    // per-mille unarmed mage crit rate.
    let seed = seed_with_rolls(3, |r| r[0] < 0.9 && r[2] * 1000.0 >= 8.0);
    let build = |tag: &str, fire_vuln: f64| {
        build_world(
            tag,
            WorldSpec {
                skills: &[(1181, 1)],
                mob_passive_modifiers: DamageModifierStats {
                    fire_vuln_mul: fire_vuln,
                    ..DamageModifierStats::default()
                },
                ..base_spec()
            },
        )
    };

    let mut vulnerable = build("tm_magic_fire_vuln", 1.2);
    let (damage, stats, cast) = cast_landed_damage(&mut vulnerable, 1181, seed);
    assert!(cast.magic_skill, "Flame Strike 1181 is a magic skill");
    assert!(
        (stats.damage_modifiers.fire_vuln_mul - 1.0).abs() < 1e-12,
        "attacker's own fireVuln snapshot is independent of the target"
    );
    let raw = calc_magic_damage(stats.m_atk, cast.power, 32.0, false, false, false);
    assert_eq!(
        damage,
        js_round(raw * 1.2) as i32,
        "Flame Strike applies target fireVuln 1.2"
    );

    let mut plain = build("tm_magic_plain", 1.0);
    let (plain_damage, plain_stats, plain_cast) = cast_landed_damage(&mut plain, 1181, seed);
    let plain_raw = calc_magic_damage(plain_stats.m_atk, plain_cast.power, 32.0, false, false, false);
    assert_eq!(plain_damage, js_round(plain_raw) as i32);
    assert!(damage > plain_damage, "fireVuln raises fire skill damage");

    // Negative control: a wind skill on a fire-vulnerable target reads windVuln
    // (1.0), not fireVuln. Wind Strike 1177 is also a magic damage skill.
    let mut wrong_element = build_world(
        "tm_magic_wrong_element",
        WorldSpec {
            skills: &[(1177, 1)],
            mob_passive_modifiers: DamageModifierStats {
                fire_vuln_mul: 1.2,
                ..DamageModifierStats::default()
            },
            ..base_spec()
        },
    );
    let (wind_damage, wind_stats, wind_cast) =
        cast_landed_damage(&mut wrong_element, 1177, seed);
    let wind_raw = calc_magic_damage(
        wind_stats.m_atk,
        wind_cast.power,
        32.0,
        false,
        false,
        false,
    );
    assert_eq!(
        wind_damage,
        js_round(wind_raw) as i32,
        "Wind Strike ignores target fireVuln"
    );
}

/// Grand-boss passive vulnerabilities loaded from
/// `data/RaidBoss/c4_grand_bosses.json#skillRows` reach hot magic damage:
/// Queen Ant 12001 (4021 fireVuln 1.5) and Orfen 12169 (4062 fireVuln 2.0)
/// take extra fire damage, while race-only undead Death Knight 12054 and Death
/// Wraith 12055 (4275 lvl 3 holyVuln 1.2) take extra Holy Strike 49 damage.
#[test]
fn grand_boss_passive_vulnerabilities_affect_hot_damage() {
    let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let real = LoadedWorldData::load_from_dir(&data_dir).expect("real C4 data");
    let boss = |id: u32| {
        real.npc_templates
            .get(&id)
            .unwrap_or_else(|| panic!("NPC {id} template"))
            .as_ref()
    };
    // Loader audit: all four grand bosses bind their vulnerability passives
    // through c4_grand_bosses.json#skillRows rather than regular NPC rows.
    for (id, name, race, undead, fire, bow, holy) in [
        (12001, "Queen Ant", "insect", false, 1.5, 0.2, 1.0),
        (12169, "Orfen", "spirit", false, 2.0, 0.2, 1.0),
        (12054, "Death Knight", "undead", true, 1.0, 1.0, 1.2),
        (12055, "Death Wraith", "undead", true, 1.0, 1.0, 1.2),
    ] {
        let template = boss(id);
        assert_eq!(template.name, name);
        assert_eq!(template.race, race);
        assert_eq!(template.undead, undead, "{name} {id} undead");
        assert!(
            (template.passive_damage_modifiers.fire_vuln_mul - fire).abs() < 1e-12,
            "{name} {id} fireVuln"
        );
        assert!(
            (template.passive_damage_modifiers.bow_wpn_vuln_mul - bow).abs() < 1e-12,
            "{name} {id} bowWpnVuln"
        );
        assert!(
            (template.passive_damage_modifiers.holy_vuln_mul - holy).abs() < 1e-12,
            "{name} {id} holyVuln"
        );
    }

    // 1181 Flame Strike and 49 Holy Strike use the same magic roll order:
    // r[0]/r[1] resist rolls (r[0] < 0.9 lands full) and r[2] magic crit
    // (8 per-mille unarmed mage rate).
    let magic_seed = seed_with_rolls(3, |r| r[0] < 0.9 && r[2] * 1000.0 >= 8.0);
    let fire_weakness = |tag: &str, id: u32, expected_mul: f64| {
        let template = boss(id);
        let mut w = build_world(
            tag,
            WorldSpec {
                skills: &[(1181, 1)],
                mob_race: template.race.as_str(),
                mob_undead: template.undead,
                mob_passive_modifiers: template.passive_damage_modifiers,
                ..base_spec()
            },
        );
        let (damage, stats, cast) = cast_landed_damage(&mut w, 1181, magic_seed);
        let raw = calc_magic_damage(stats.m_atk, cast.power, 32.0, false, false, false);
        assert_eq!(
            damage,
            js_round(raw * expected_mul) as i32,
            "{tag}: Flame Strike applies the grand-boss fireVuln {expected_mul}"
        );
    };
    fire_weakness("tm_boss_12001_fire", 12001, 1.5);
    fire_weakness("tm_boss_12169_fire", 12169, 2.0);

    for (tag, id) in [
        ("tm_boss_12054_holy", 12054),
        ("tm_boss_12055_holy", 12055),
    ] {
        let template = boss(id);
        let mut w = build_world(
            tag,
            WorldSpec {
                skills: &[(49, 1)],
                mob_race: template.race.as_str(),
                mob_undead: template.undead,
                mob_passive_modifiers: template.passive_damage_modifiers,
                ..base_spec()
            },
        );
        let (damage, stats, cast) = cast_landed_damage(&mut w, 49, magic_seed);
        assert!(
            cast.magic_skill,
            "{tag}: Holy Strike 49 is a magic skill against a race-only undead boss"
        );
        let raw = calc_magic_damage(stats.m_atk, cast.power, 32.0, false, false, false);
        assert_eq!(
            damage,
            js_round(raw * 1.2) as i32,
            "{tag}: Holy Strike applies the grand-boss holyVuln 1.2"
        );
    }
}

/// A player carrying a PvP SA weapon (6602 Demon Splinter - Focus: pvp* 1.05)
/// does not gain the bonus against a non-playable NPC target.
#[test]
fn pvp_multiplier_is_not_applied_to_npc_targets() {
    let non_crit_hit = |r: &[f64], crit_rate: f64| r[0] < 0.97 && r[3] * 1000.0 >= crit_rate;
    let mut w = build_world(
        "tm_pvp_npc",
        WorldSpec {
            equipped: &[(6602, 7)],
            ..base_spec()
        },
    );
    let stats = w.session().actor.as_ref().unwrap().combat;
    assert!(
        (stats.damage_modifiers.pvp_phys_dmg_mul - 1.05).abs() < 1e-9,
        "Focus SA pvpPhysDmg snapshot: {}",
        stats.damage_modifiers.pvp_phys_dmg_mul
    );
    let (damage, _flags, mut stats, spread) = melee_swing(&mut w, non_crit_hit);
    if stats.weapon_kind.is_dual_hit() {
        stats.p_atk *= 0.5;
    }
    let expected = expected_target_melee_damage(&stats, spread, 39.0, 1.0);
    assert_eq!(
        damage,
        expected,
        "NPC target must not receive the 1.05 PvP melee multiplier (per-hit half P.Atk on dual/dualfist)"
    );
    let with_pvp = expected_target_melee_damage(&stats, spread, 39.0, 1.05);
    assert_ne!(damage, with_pvp, "1.05 PvP bonus would have changed the damage");
}

/// Generic physical skills and charge-spender skills apply the same
/// hitModifier x pvpMultiplier term before their rounding/charge scaling.
#[test]
fn physical_skill_and_charge_spender_apply_target_modifiers() {
    let mut w = build_world(
        "tm_physical_skill_race",
        WorldSpec {
            equipped: &[(SWORD_ID, 7)],
            skills: &[(359, 1), (3, 1), (8, 1), (6, 1)],
            mob_race: "animal",
            ..base_spec()
        },
    );
    // Eye of Hunter 359: pAtk-animals 1.5 for the animal target.
    let pkts = request_skill(&mut w, 359);
    let hit_ms = skill_started_hit_time(&pkts);
    let _ = land_skill(&mut w, hit_ms);
    assert!((mods_now(&w).p_atk_animals_mul - 1.5).abs() < 1e-9);

    // Power Strike 3: one spread roll; damage = round(formula * 1.5).
    let seed = seed_with_rolls(1, |r| r[0] < 0.9);
    let (damage, stats, cast) = cast_landed_damage(&mut w, 3, seed);
    let spread = CombatRng::new(seed).next_f64();
    let raw = calc_melee_damage(
        stats.p_atk,
        stats.p_atk_rnd,
        39.0,
        false,
        false,
        cast.power,
        1.0,
        0.0,
        spread,
    );
    assert_eq!(
        damage,
        js_round(raw * 1.5) as i32,
        "Power Strike applies the 1.5x animal race bonus"
    );
    // Power Strike 3 carries a 720 ms next-action cool window; tick past it so
    // the following self-buff cast is not rejected as mid-cast.
    let now = w.state.wall_clock.now_ms();
    let mut out = Vec::new();
    super::combat::tick_combat(
        &w.world_data,
        &w.store,
        &mut w.state,
        now + 2_000,
        &mut out,
    );
    assert!(
        w.session().combat.active_cast.is_none(),
        "Power Strike next-action cool window must finish"
    );

    // Focus Sonic 8 grants one charge, then Sonic Blaster 6 consumes it:
    // prepareSkillDamage rounds formula x 1.5, then the charge multiplier runs.
    let pkts = request_skill(&mut w, 8);
    assert!(
        opcodes(&pkts).contains(&0x48),
        "Focus Sonic 8 must start: opcodes {:?} text {:?}",
        opcodes(&pkts),
        speak_text(&pkts)
    );
    let hit_ms = skill_started_hit_time(&pkts);
    let _ = land_skill(&mut w, hit_ms);
    assert_eq!(w.session().charges, 1, "Focus Sonic grants a charge");
    let seed = seed_with_rolls(1, |r| r[0] < 0.9);
    let (damage, stats, cast) = cast_landed_damage(&mut w, 6, seed);
    let spread = CombatRng::new(seed).next_f64();
    let raw = l2_hot_combat_core::c4_calc_melee_damage(
        stats.p_atk,
        stats.p_atk_rnd,
        39.0,
        false,
        false,
        cast.power,
        1.0,
        0.0,
        spread,
    );
    let base = (raw * 1.5).trunc() as i32;
    let charge_mult = super::skill_requirements::charge_damage_multiplier(1);
    let expected = js_round(f64::from(base) * charge_mult) as i32;
    assert_eq!(
        damage, expected,
        "Sonic Blaster applies the target modifier before the charge multiplier"
    );
    assert!(
        damage > raw.trunc() as i32,
        "the animal race bonus raises Sonic Blaster damage"
    );
    assert_eq!(w.session().charges, 0, "Sonic Blaster consumes the charge");
}

#[test]
fn melee_absorb_dam_heals_hp_and_skips_bow() {
    let hit_seed = seed_with_first_roll(|roll| roll < 0.5);

    // Melee positive control: 50% absorbDam heals floor(0.5 * dealt), capped at max_hp.
    let mut melee = build_world(
        "absorb_dam_melee",
        WorldSpec {
            equipped: &[(2, 7)],
            seed: hit_seed,
            ..base_spec()
        },
    );
    let max_hp = melee.state.hot_world.get_entity(melee.player_id).unwrap().max_hp;
    let start_hp = (max_hp - 100.0).max(1.0);
    set_hp(&mut melee, start_hp);
    melee.state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().combat.absorb_dam = 50.0;
    let (pkts, hit_at, _swing_end) = start_melee_swing(&mut melee);
    let (dmg, _) = attack_damage_and_flags(&pkts);
    assert!(dmg > 1, "melee swing must deal positive damage");
    let mut out = Vec::new();
    tick_combat(&melee.world_data, &melee.store, &mut melee.state, hit_at, &mut out);
    let after_melee = melee.state.hot_world.get_entity(melee.player_id).unwrap().hp;
    let expected_heal = l2_cold_world_core::hit_rules::absorbed_hp(
        50.0,
        f64::from(dmg),
        f64::from(start_hp),
        f64::from(max_hp),
    );
    assert!(expected_heal > 0.0, "expected positive heal for dmg={dmg}");
    assert!(
        (f64::from(after_melee) - (f64::from(start_hp) + expected_heal)).abs() < 1e-3,
        "melee absorbDam: start={start_hp}, dmg={dmg}, expected_heal={expected_heal}, got={after_melee}"
    );
    assert!(
        packets_of(&out).iter().any(|p| p.first() == Some(&0x0e)),
        "melee absorbDam heal must emit StatusUpdate (0x0e)"
    );

    // Cap check: near full HP stays capped at max_hp.
    let mut capped = build_world(
        "absorb_dam_cap",
        WorldSpec {
            equipped: &[(2, 7)],
            seed: hit_seed,
            ..base_spec()
        },
    );
    let cap_max = capped.state.hot_world.get_entity(capped.player_id).unwrap().max_hp;
    set_hp(&mut capped, (cap_max - 1.0).max(1.0));
    capped.state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().combat.absorb_dam = 100.0;
    let (_cap_pkts, cap_hit_at, _cap_swing_end) = start_melee_swing(&mut capped);
    let mut out_cap = Vec::new();
    tick_combat(&capped.world_data, &capped.store, &mut capped.state, cap_hit_at, &mut out_cap);
    assert_eq!(capped.state.hot_world.get_entity(capped.player_id).unwrap().hp, cap_max);

    // Bow negative control: absorbDam never heals on bow swings that deal positive damage.
    let mut bow = build_world(
        "absorb_dam_bow",
        WorldSpec {
            equipped: &[(2, 7)],
            carried: &[(17, 10)],
            seed: hit_seed,
            ..base_spec()
        },
    );
    let bow_max = bow.state.hot_world.get_entity(bow.player_id).unwrap().max_hp;
    let bow_start = (bow_max - 100.0).max(1.0);
    set_hp(&mut bow, bow_start);
    {
        let combat = &mut bow.state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().combat;
        combat.absorb_dam = 50.0;
        combat.weapon_kind = l2_hot_combat_core::WeaponKind::Bow;
    }
    let (bow_pkts, bow_hit_at, _bow_swing_end) = start_melee_swing(&mut bow);
    let (bow_dmg, _) = attack_damage_and_flags(&bow_pkts);
    assert!(bow_dmg > 1, "bow control swing must deal positive damage");
    let mut out_bow = Vec::new();
    tick_combat(&bow.world_data, &bow.store, &mut bow.state, bow_hit_at, &mut out_bow);
    let after_bow = bow.state.hot_world.get_entity(bow.player_id).unwrap().hp;
    assert_eq!(after_bow, bow_start, "bow hit must not trigger absorbDam heal");
}

fn flat_test_geodata_region(z: i16) -> (Vec<i32>, Vec<u8>) {
    let index = vec![0i32; 256 * 256];
    let zb = z.to_le_bytes();
    (index, vec![0u8, zb[0], zb[1]])
}

fn setup_gauges(pkts: &[Vec<u8>]) -> Vec<(i32, i32, i32)> {
    pkts.iter()
        .filter(|p| p.first() == Some(&0x6d))
        .map(|p| {
            let mut r = PacketReader::new(p);
            assert_eq!(r.opcode(), Some(0x6d));
            let color = r.read_d().unwrap();
            let cur = r.read_d().unwrap();
            let max = r.read_d().unwrap();
            (color, cur, max)
        })
        .collect()
}

fn console_int_messages(pkts: &[Vec<u8>]) -> Vec<(i32, Vec<i32>)> {
    pkts.iter()
        .filter(|p| p.first() == Some(&0x64))
        .map(|p| {
            let mut r = PacketReader::new(p);
            assert_eq!(r.opcode(), Some(0x64));
            let caption = r.read_d().unwrap();
            let count = r.read_d().unwrap();
            let mut vals = Vec::new();
            for _ in 0..count {
                let kind = r.read_d().unwrap();
                assert_eq!(kind, 1, "expected integer param");
                vals.push(r.read_d().unwrap());
            }
            (caption, vals)
        })
        .collect()
}

fn validate_locations(pkts: &[Vec<u8>]) -> Vec<(i32, i32, i32, i32)> {
    pkts.iter()
        .filter(|p| p.first() == Some(&0x61))
        .map(|p| {
            let mut r = PacketReader::new(p);
            assert_eq!(r.opcode(), Some(0x61));
            let _id = r.read_d().unwrap();
            (
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
            )
        })
        .collect()
}

fn world_with_water_zone() -> (CombatWorld, GameRuntime) {
    let mut w = build_world("water_drowning", base_spec());
    Arc::get_mut(&mut w.world_data)
        .expect("unique world_data Arc in test")
        .water_zones = vec![l2_world_data::zones::WaterZone {
        id: 1,
        shape: l2_world_data::zones::WaterZoneShape::Cuboid,
        min_x: 0,
        max_x: 2_000,
        min_y: 0,
        max_y: 2_000,
        min_z: -1_000,
        max_z: 0,
    }];
    let rt = test_runtime(&w);
    (w, rt)
}

#[test]
fn water_zone_submerge_breath_drown_kill_surface_and_despawn() {
    let (mut w, rt) = world_with_water_zone();
    let max_hp = 1000.0_f32;
    let _ = w.state.hot_world.set_vitals(w.player_id, max_hp, max_hp, 100.0, 100.0, 500.0, 500.0);
    let _ = w.state.hot_world.set_position(w.player_id, 500.0, 500.0, 100.0);

    // Dry control: no gauge emitted.
    let mut out = Vec::new();
    movement::sync_water_state(&w.world_data, &mut w.state, 1, 500, 500, 100, 1_000, &mut out);
    assert!(setup_gauges(&packets_of(&out)).is_empty());
    assert!(!w.state.sessions[&1].in_water);

    // Submerge with breathAdd = 5000 ms => gauge duration = 65_000 ms.
    w.state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().combat.breath_add = 5_000.0;
    let mut out = Vec::new();
    movement::sync_water_state(&w.world_data, &mut w.state, 1, 500, 500, -500, 1_000, &mut out);
    assert_eq!(setup_gauges(&packets_of(&out)), vec![(2, 65_000, 65_000)]);
    assert!(w.state.sessions[&1].in_water);
    assert_eq!(w.state.sessions[&1].drown_at_ms, Some(66_000));
    assert_eq!(w.state.sessions[&1].next_drown_tick_ms, Some(66_000));

    // Repeated sync while already submerged emits no duplicate gauge and preserves deadline.
    let mut out = Vec::new();
    movement::sync_water_state(&w.world_data, &mut w.state, 1, 500, 500, -500, 10_000, &mut out);
    assert!(setup_gauges(&packets_of(&out)).is_empty());
    assert_eq!(w.state.sessions[&1].drown_at_ms, Some(66_000));
    assert_eq!(w.state.sessions[&1].next_drown_tick_ms, Some(66_000));

    // Before breath deadline: no drowning damage.
    let mut out = Vec::new();
    movement::tick_drowning(&w.world_data, &w.store, &mut w.state, 65_999, &mut out);
    assert!(out.is_empty());
    assert_eq!(w.state.hot_world.get_entity(w.player_id).unwrap().hp, max_hp);

    // At breath deadline: 10 HP damage (1% of 1000), CP untouched, ConsoleText 297 [10].
    let mut out = Vec::new();
    movement::tick_drowning(&w.world_data, &w.store, &mut w.state, 66_000, &mut out);
    let pkts = packets_of(&out);
    assert_eq!(console_int_messages(&pkts), vec![(297, vec![10])]);
    let snap = w.state.hot_world.get_entity(w.player_id).unwrap();
    assert_eq!(snap.hp, 990.0);
    assert_eq!(snap.cp, 500.0, "drowning bypasses CP");
    assert_eq!(w.state.sessions[&1].next_drown_tick_ms, Some(67_000));

    // Surfacing clears state and cancels gauge with 0.
    let mut out = Vec::new();
    movement::sync_water_state(&w.world_data, &mut w.state, 1, 500, 500, 100, 67_000, &mut out);
    assert_eq!(setup_gauges(&packets_of(&out)), vec![(2, 0, 0)]);
    assert!(!w.state.sessions[&1].in_water);
    assert_eq!(w.state.sessions[&1].drown_at_ms, None);
    assert_eq!(w.state.sessions[&1].next_drown_tick_ms, None);

    // Lethal drowning tick kills player, broadcasts Die (0x06), and clears gauge.
    w.state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().combat.breath_add = 0.0;
    let _ = w.state.hot_world.set_vitals(w.player_id, 5.0, max_hp, 100.0, 100.0, 0.0, 0.0);
    let mut out = Vec::new();
    movement::sync_water_state(&w.world_data, &mut w.state, 1, 500, 500, -500, 70_000, &mut out);
    assert_eq!(setup_gauges(&packets_of(&out)), vec![(2, 60_000, 60_000)]);
    let mut out = Vec::new();
    movement::tick_drowning(&w.world_data, &w.store, &mut w.state, 130_000, &mut out);
    let pkts = packets_of(&out);
    assert!(pkts.iter().any(|p| p.first() == Some(&0x06)), "expected Die packet");
    assert_eq!(setup_gauges(&pkts), vec![(2, 0, 0)]);
    assert_eq!(console_int_messages(&pkts), vec![(297, vec![10])]);
    assert!(!w.state.sessions[&1].in_water);
    assert_eq!(w.state.hot_world.get_entity(w.player_id).unwrap().flags & FLAG_ALIVE, 0);

    // Re-enter alive and verify despawn clears water state (restart/logout/disconnect).
    let _ = w.state.hot_world.set_flags(w.player_id, FLAG_ALIVE);
    let _ = w.state.hot_world.set_vitals(w.player_id, max_hp, max_hp, 100.0, 100.0, 0.0, 0.0);
    let _ = rt;
    let mut out = Vec::new();
    movement::sync_water_state(&w.world_data, &mut w.state, 1, 500, 500, -500, 140_000, &mut out);
    assert!(w.state.sessions[&1].in_water);
    despawn_session_actor(&mut w.state, &w.store, 1, &mut out);
    assert!(!w.state.sessions[&1].in_water);
    assert_eq!(w.state.sessions[&1].drown_at_ms, None);
    assert_eq!(w.state.sessions[&1].next_drown_tick_ms, None);
}

#[test]
fn validate_position_running_reports_are_silent_until_a_real_correction() {
    let (mut w, rt) = world_with_water_zone();
    let _ = w.state.hot_world.set_position(w.player_id, 5000., 5000., -200.);
    for x in (5100..=6000).step_by(100) {
        let pkts = validate_at(&mut w, &rt, x, 5000, -200);
        assert!(validate_locations(&pkts).is_empty());
        assert_eq!(player_position(&w), (x, 5000, -200));
    }
    let pkts = validate_at(&mut w, &rt, 11000, 5000, -200);
    assert_eq!(validate_locations(&pkts), vec![(6000, 5000, -200, 77)]);
    assert_eq!(player_position(&w), (6000, 5000, -200));
}

#[test]
fn validate_position_underground_snap_and_guards() {
    let (mut w, rt) = world_with_water_zone();
    // Place actor in region (20, 18) with flat floor at z = -200.
    let (idx, bytes) = flat_test_geodata_region(-200);
    w.state.geodata.register_test_region(20, 18, idx, bytes).unwrap();
    let _ = w.state.hot_world.set_position(w.player_id, 5000.0, 5000.0, -150.0);

    // Positive control: floor(-200) - target(-301) = 101 > 100 => snaps to -200.
    let pkts = validate_at(&mut w, &rt, 5000, 5000, -301);
    assert_eq!(validate_locations(&pkts), vec![(5000, 5000, -200, 77)]);
    assert_eq!(player_position(&w).2, -200);

    // Boundary negative control: floor(-200) - target(-300) = 100 <= 100 => no snap.
    let _ = w.state.hot_world.set_position(w.player_id, 5000.0, 5000.0, -150.0);
    let pkts = validate_at(&mut w, &rt, 5000, 5000, -300);
    assert!(validate_locations(&pkts).is_empty());
    assert_eq!(player_position(&w).2, -300);

    // Vehicle guard: vehicle_id > 0 skips underground snap.
    let _ = w.state.hot_world.set_position(w.player_id, 5000.0, 5000.0, -150.0);
    let mut out = Vec::new();
    rt.on_validate_position(&mut w.state, 1, 5000, 5000, -350, 77, 42, &mut out);
    assert!(validate_locations(&packets_of(&out)).is_empty());
    assert_eq!(player_position(&w).2, -350);

    // Water-zone guard: submerged coordinate inside water zone skips underground snap.
    let _ = w.state.hot_world.set_position(w.player_id, 500.0, 500.0, -150.0);
    let pkts = validate_at(&mut w, &rt, 500, 500, -350);
    assert!(validate_locations(&pkts).is_empty());
    assert_eq!(player_position(&w).2, -350);

    // Missing geodata region guard: region (21, 18) is absent so snap is skipped.
    let _ = w.state.hot_world.set_position(w.player_id, 35_000.0, 5000.0, -150.0);
    let pkts = validate_at(&mut w, &rt, 35_000, 5000, -350);
    assert!(validate_locations(&pkts).is_empty());
    assert_eq!(player_position(&w).2, -350);
}

#[test]
fn validate_position_fall_damage_and_modifiers() {
    let mut w = build_world("fall_damage", base_spec());
    // Flat floor at z = -400 in region (20, 18) so falling from z = 0 to -334 is not snapped up.
    let (idx, bytes) = flat_test_geodata_region(-400);
    w.state.geodata.register_test_region(20, 18, idx, bytes).unwrap();
    let rt = test_runtime(&w);
    let max_hp = 1000.0_f32;

    // Negative control: 333-unit drop deals 0 damage and sets no cooldown.
    let _ = w.state.hot_world.set_vitals(w.player_id, max_hp, max_hp, 100.0, 100.0, 0.0, 0.0);
    let _ = w.state.hot_world.set_position(w.player_id, 5000.0, 5000.0, 0.0);
    let pkts = validate_at(&mut w, &rt, 5000, 5000, -333);
    assert!(console_int_messages(&pkts).is_empty());
    assert_eq!(w.state.hot_world.get_entity(w.player_id).unwrap().hp, max_hp);
    assert_eq!(w.state.sessions[&1].falling_until_ms, 0);

    // Positive control: 334-unit drop deals 334 damage, emits StatusUpdate (0x0e) + ConsoleText 296, sets 10s cooldown.
    let _ = w.state.hot_world.set_position(w.player_id, 5000.0, 5000.0, 0.0);
    let before_ms = w.state.wall_clock.now_ms();
    let pkts = validate_at(&mut w, &rt, 5000, 5000, -334);
    assert!(pkts.iter().any(|p| p.first() == Some(&0x0e)), "expected StatusUpdate (0x0e) on fall damage");
    assert_eq!(console_int_messages(&pkts), vec![(296, vec![334])]);
    assert_eq!(w.state.hot_world.get_entity(w.player_id).unwrap().hp, 666.0);
    assert!(w.state.sessions[&1].falling_until_ms >= before_ms + 10_000);

    // Low-HP clamp: C4 fall damage never kills; HP floors at 1.0 and ConsoleText 296 still fires.
    w.state.sessions.get_mut(&1).unwrap().falling_until_ms = 0;
    let _ = w.state.hot_world.set_vitals(w.player_id, 100.0, max_hp, 100.0, 100.0, 0.0, 0.0);
    let _ = w.state.hot_world.set_position(w.player_id, 5000.0, 5000.0, 0.0);
    let pkts = validate_at(&mut w, &rt, 5000, 5000, -400);
    assert_eq!(console_int_messages(&pkts), vec![(296, vec![400])]);
    assert_eq!(w.state.hot_world.get_entity(w.player_id).unwrap().hp, 1.0);

    // fallAdd negation: -500 negates 334 base damage => 0 dmg, no msg 296, cooldown still set.
    w.state.sessions.get_mut(&1).unwrap().falling_until_ms = 0;
    let _ = w.state.hot_world.set_vitals(w.player_id, max_hp, max_hp, 100.0, 100.0, 0.0, 0.0);
    let _ = w.state.hot_world.set_position(w.player_id, 5000.0, 5000.0, 0.0);
    w.state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().combat.fall_add = -500.0;
    let pkts = validate_at(&mut w, &rt, 5000, 5000, -334);
    assert!(console_int_messages(&pkts).is_empty());
    assert_eq!(w.state.hot_world.get_entity(w.player_id).unwrap().hp, max_hp);
    assert!(w.state.sessions[&1].falling_until_ms > 0);

    // Missing geodata negative control: region (21, 18) has no geodata => no fall damage.
    w.state.sessions.get_mut(&1).unwrap().falling_until_ms = 0;
    w.state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().combat.fall_add = 0.0;
    let _ = w.state.hot_world.set_position(w.player_id, 35_000.0, 5000.0, 0.0);
    let pkts = validate_at(&mut w, &rt, 35_000, 5000, -400);
    assert!(console_int_messages(&pkts).is_empty());
    assert_eq!(w.state.hot_world.get_entity(w.player_id).unwrap().hp, max_hp);
    assert_eq!(w.state.sessions[&1].falling_until_ms, 0);
}

fn two_layer_test_geodata_region(lower_z: i16, upper_z: i16) -> (Vec<i32>, Vec<u8>) {
    let enc_cell = |z: i16, nswe: u8| -> [u8; 2] {
        ((((z << 1) as u16) & 0xFFF0) | u16::from(nswe)).to_le_bytes()
    };
    let mut bytes = Vec::with_capacity(1 + 64 * 5);
    bytes.push(2u8); // multilayer block
    for _ in 0..64 {
        bytes.push(2u8);
        bytes.extend_from_slice(&enc_cell(lower_z, 15));
        bytes.extend_from_slice(&enc_cell(upper_z, 15));
    }
    (vec![0i32; 256 * 256], bytes)
}

#[test]
fn teleport_pending_blocks_stale_packets_and_unblocks_safely() {
    let mut w = build_world("teleport_pending_race", base_spec());
    let (idx, bytes) = two_layer_test_geodata_region(-400, 0);
    w.state.geodata.register_test_region(20, 18, idx, bytes).unwrap();
    assert_eq!(w.state.geodata.floor_z(5000, 5000, -400), Some(-400));
    assert_eq!(w.state.geodata.floor_z(5000, 5000, 0), Some(0));
    let rt = test_runtime(&w);
    let max_hp = 1000.0_f32;
    let reset_vitals = |w: &mut CombatWorld| {
        let _ = w.state.hot_world.set_vitals(w.player_id, max_hp, max_hp, 100.0, 100.0, 0.0, 0.0);
        w.state.sessions.get_mut(&1).unwrap().falling_until_ms = 0;
    };
    let tp_to = |w: &mut CombatWorld, x: i32, y: i32, z: i32| {
        let before = w.state.wall_clock.now_ms();
        let mut out = Vec::new();
        assert!(teleport::teleport_to_with_deps(
            &w.world_data,
            &w.store,
            &mut w.state,
            1,
            x,
            y,
            z,
            0,
            false,
            2000.0,
            false,
            &mut out,
        ));
        assert!(
            w.state.sessions[&1].teleport_pending_until_ms
                >= before + teleport::TELEPORT_PENDING_TIMEOUT_MS,
            "teleport must arm teleport_pending_until_ms"
        );
        out
    };
    let appear = |w: &mut CombatWorld| {
        let mut out = Vec::new();
        rt.on_appeared(&mut w.state, 1, &mut out);
        assert_eq!(w.state.sessions[&1].teleport_pending_until_ms, 0);
    };

    // (a) Stale upward ValidatePosition race: (5000, 5000, -400) -> (5000, 5000, 0).
    reset_vitals(&mut w);
    let _ = w.state.hot_world.set_position(w.player_id, 5000.0, 5000.0, -400.0);
    tp_to(&mut w, 5000, 5000, 0);
    let hp_before = w.state.hot_world.get_entity(w.player_id).unwrap().hp;
    let pkts = validate_at(&mut w, &rt, 5000, 5000, -400);
    assert!(pkts.is_empty(), "stale upward ValidatePosition must be ignored while pending");
    assert!(console_int_messages(&pkts).is_empty());
    assert_eq!(w.state.hot_world.get_entity(w.player_id).unwrap().hp, hp_before);
    assert_eq!(w.state.sessions[&1].falling_until_ms, 0);
    assert_eq!(player_position(&w).2, 0);

    // (b) Stale downward ValidatePosition race: (5000, 5000, 0) -> (5000, 5000, -400).
    reset_vitals(&mut w);
    let _ = w.state.hot_world.set_position(w.player_id, 5000.0, 5000.0, 0.0);
    tp_to(&mut w, 5000, 5000, -400);
    let pkts = validate_at(&mut w, &rt, 5000, 5000, 0);
    assert!(pkts.is_empty(), "stale downward ValidatePosition must be ignored while pending");
    assert_eq!(player_position(&w).2, -400);
    appear(&mut w);
    let hp_before = w.state.hot_world.get_entity(w.player_id).unwrap().hp;
    let pkts = validate_at(&mut w, &rt, 5000, 5000, -400);
    assert!(validate_locations(&pkts).is_empty(), "accepted coordinates must not cause a camera correction");
    assert_eq!(player_position(&w).2, -400);
    assert!(console_int_messages(&pkts).is_empty());
    assert_eq!(w.state.hot_world.get_entity(w.player_id).unwrap().hp, hp_before);
    assert_eq!(w.state.sessions[&1].falling_until_ms, 0);

    // (c) Stale downward StopMove race: (5000, 5000, 0) -> (5000, 5000, -400).
    reset_vitals(&mut w);
    let _ = w.state.hot_world.set_position(w.player_id, 5000.0, 5000.0, 0.0);
    tp_to(&mut w, 5000, 5000, -400);
    let mut stop_out = Vec::new();
    rt.on_stop_move(&mut w.state, 1, 5000, 5000, 0, 77, &mut stop_out);
    assert!(stop_out.is_empty(), "stale StopMove must be ignored while pending");
    assert_eq!(player_position(&w).2, -400);
    appear(&mut w);
    let hp_before = w.state.hot_world.get_entity(w.player_id).unwrap().hp;
    let pkts = validate_at(&mut w, &rt, 5000, 5000, -400);
    assert!(console_int_messages(&pkts).is_empty());
    assert_eq!(w.state.hot_world.get_entity(w.player_id).unwrap().hp, hp_before);
    assert_eq!(w.state.sessions[&1].falling_until_ms, 0);

    // (d) Non-deadlock: (i) Appeared clears gate immediately within 1000ms.
    tp_to(&mut w, 5000, 5000, -400);
    appear(&mut w);
    let pkts = validate_at(&mut w, &rt, 5040, 5000, -400);
    assert!(validate_locations(&pkts).is_empty(), "accepted coordinates must not cause a camera correction");
    assert_eq!(player_position(&w).2, -400);
    assert_eq!(player_position(&w).0, 5040);

    // (d) Non-deadlock: (ii) expired fallback deadline flushes arrival & clears gate even without Appeared.
    tp_to(&mut w, 5000, 5000, -400);
    let now_after_tp = w.state.wall_clock.now_ms();
    // Stale packets remain blocked even after teleport_pending_until_ms expires if pending_appear is still active (slow load).
    w.state.sessions.get_mut(&1).unwrap().teleport_pending_until_ms = now_after_tp;
    assert!(validate_at(&mut w, &rt, 5000, 5000, 0).is_empty(), "slow-load pending_appear must still block stale 0x48");
    let mut move_out = Vec::new();
    rt.on_move_to_location(&mut w.state, 1, 5040, 5000, -400, &mut move_out);
    assert!(move_out.is_empty(), "stale 0x01 MoveToLocation must be ignored while pending_appear is active");
    let mut flush_out = Vec::new();
    let fallback_window_ms = teleport::scaled_teleport_timeout_ms(
        teleport::TELEPORT_APPEAR_FALLBACK_TIMEOUT_MS,
        w.state.wall_clock.scale(),
    );
    assert_eq!(
        teleport::flush_expired_pending_teleports(
            &w.world_data,
            &w.store,
            &mut w.state,
            now_after_tp + fallback_window_ms,
            2000.0,
            false,
            &mut flush_out,
        ),
        1
    );
    let pkts = validate_at(&mut w, &rt, 5080, 5000, -400);
    assert!(validate_locations(&pkts).is_empty(), "accepted coordinates must not cause a camera correction");
    assert_eq!(player_position(&w).2, -400);
    assert_eq!(player_position(&w).0, 5080);
    assert_eq!(w.state.sessions[&1].teleport_pending_until_ms, 0);
    assert!(w.state.sessions[&1].pending_appear.is_none());

    // (e) Positive control: real 334u cliff fall after Appeared deals floor(334 * maxHp / 1000).
    let (idx, bytes) = flat_test_geodata_region(-400);
    w.state.geodata.register_test_region(20, 18, idx, bytes).unwrap();
    reset_vitals(&mut w);
    tp_to(&mut w, 5000, 5000, -66);
    appear(&mut w);
    let snap = w.state.hot_world.get_entity(w.player_id).unwrap();
    let expected_dmg = (334.0 * f64::from(snap.max_hp) / 1000.0).floor() as i32;
    let before_ms = w.state.wall_clock.now_ms();
    let pkts = validate_at(&mut w, &rt, 5000, 5000, -400);
    assert_eq!(console_int_messages(&pkts), vec![(296, vec![expected_dmg])]);
    assert_eq!(
        w.state.hot_world.get_entity(w.player_id).unwrap().hp,
        (f64::from(snap.hp) - f64::from(expected_dmg)).max(1.0) as f32
    );
    assert!(w.state.sessions[&1].falling_until_ms >= before_ms + 10_000);

    // 333u drop after Appeared deals 0 damage.
    reset_vitals(&mut w);
    tp_to(&mut w, 5000, 5000, -67);
    appear(&mut w);
    let hp_before = w.state.hot_world.get_entity(w.player_id).unwrap().hp;
    let pkts = validate_at(&mut w, &rt, 5000, 5000, -400);
    assert!(console_int_messages(&pkts).is_empty());
    assert_eq!(w.state.hot_world.get_entity(w.player_id).unwrap().hp, hp_before);
    assert_eq!(w.state.sessions[&1].falling_until_ms, 0);

    // Real 334u cliff fall after expired fallback timeout (no Appeared) still fires.
    reset_vitals(&mut w);
    tp_to(&mut w, 5000, 5000, -66);
    let fallback_now = w.state.wall_clock.now_ms()
        + teleport::scaled_teleport_timeout_ms(
            teleport::TELEPORT_APPEAR_FALLBACK_TIMEOUT_MS,
            w.state.wall_clock.scale(),
        );
    let mut flush_out2 = Vec::new();
    assert_eq!(
        teleport::flush_expired_pending_teleports(
            &w.world_data,
            &w.store,
            &mut w.state,
            fallback_now,
            2000.0,
            false,
            &mut flush_out2,
        ),
        1
    );
    let snap = w.state.hot_world.get_entity(w.player_id).unwrap();
    let expected_dmg = (334.0 * f64::from(snap.max_hp) / 1000.0).floor() as i32;
    let pkts = validate_at(&mut w, &rt, 5000, 5000, -400);
    assert_eq!(console_int_messages(&pkts), vec![(296, vec![expected_dmg])]);
    assert_eq!(
        w.state.hot_world.get_entity(w.player_id).unwrap().hp,
        (f64::from(snap.hp) - f64::from(expected_dmg)).max(1.0) as f32
    );
    assert_eq!(w.state.sessions[&1].teleport_pending_until_ms, 0);

    // (f) Bypass emitter coverage: RestartPoint arms teleport_pending_until_ms without resetting falling_until_ms.
    let flags = w.state.hot_world.get_entity(w.player_id).unwrap().flags;
    let _ = w.state.hot_world.set_flags(w.player_id, flags & !FLAG_ALIVE);
    let falling_before = w.state.wall_clock.now_ms() + 42_000;
    w.state.sessions.get_mut(&1).unwrap().falling_until_ms = falling_before;
    w.state.sessions.get_mut(&1).unwrap().teleport_pending_until_ms = 0;
    let before_restart = w.state.wall_clock.now_ms();
    let mut restart_out = Vec::new();
    rt.on_restart_point(&mut w.state, 1, 0, &mut restart_out);
    assert!(
        w.state.sessions[&1].teleport_pending_until_ms
            >= before_restart + teleport::TELEPORT_PENDING_TIMEOUT_MS,
        "RestartPoint bypass emitter must arm teleport_pending_until_ms"
    );
    assert_eq!(
        w.state.sessions[&1].falling_until_ms, falling_before,
        "RestartPoint must not reset falling_until_ms"
    );
}

#[test]
fn teleport_pending_scales_with_wall_clock_and_resets_on_restart() {
    let mut w = build_world("teleport_pending_scale_restart", base_spec());
    let rt = test_runtime(&w);

    // Scaled wall clock (10x): 1,000 real ms requires >= 10,000 scaled ms.
    w.state.wall_clock = l2_sim_clock::WallClock::with_scale(10.0);
    let before_10x = w.state.wall_clock.now_ms();
    let mut out = Vec::new();
    assert!(teleport::teleport_to_with_deps(
        &w.world_data,
        &w.store,
        &mut w.state,
        1,
        5000,
        5000,
        -100,
        0,
        false,
        2000.0,
        false,
        &mut out,
    ));
    let after_10x = w.state.wall_clock.now_ms();
    let armed_10x = w.state.sessions[&1].teleport_pending_until_ms;
    assert!(
        armed_10x >= before_10x.saturating_add(10_000)
            && armed_10x <= after_10x.saturating_add(10_000),
        "10x wall clock must arm 10,000 scaled ms (1,000 real ms): before={before_10x} after={after_10x} armed={armed_10x}"
    );

    // Fractional scale (1.0004x): ceil rounds 1,000.4 ms up to 1,001 ms instead of truncating.
    w.state.wall_clock = l2_sim_clock::WallClock::with_scale(1.0004);
    let before_frac = w.state.wall_clock.now_ms();
    teleport::mark_teleport_pending(&mut w.state, 1, before_frac);
    assert_eq!(
        w.state.sessions[&1].teleport_pending_until_ms,
        before_frac.saturating_add(1_001),
        "fractional wall clock scale must round up via ceil()"
    );

    // on_restart clears teleport_pending_until_ms while preserving falling_until_ms.
    let falling_before = w.state.wall_clock.now_ms() + 42_000;
    let pending_before = w.state.wall_clock.now_ms() + 50_000;
    {
        let session = w.state.sessions.get_mut(&1).unwrap();
        session.falling_until_ms = falling_before;
        session.teleport_pending_until_ms = pending_before;
    }
    out.clear();
    rt.on_restart(&mut w.state, 1, &mut out);
    assert_eq!(w.state.sessions[&1].phase, ConnPhase::Lobby);
    assert_eq!(
        w.state.sessions[&1].teleport_pending_until_ms, 0,
        "on_restart must clear teleport_pending_until_ms"
    );
    assert_eq!(
        w.state.sessions[&1].falling_until_ms, falling_before,
        "on_restart must preserve falling_until_ms"
    );

    // Reusing the same ConnSession in on_enter_world also clears teleport_pending_until_ms
    // while preserving falling_until_ms.
    {
        let session = w.state.sessions.get_mut(&1).unwrap();
        session.selected_char_id = Some(i64::from(w.player_id));
        session.teleport_pending_until_ms = pending_before;
    }
    out.clear();
    rt.on_enter_world(&mut w.state, 1, &mut out);
    assert_eq!(w.state.sessions[&1].phase, ConnPhase::InWorld);
    assert_eq!(
        w.state.sessions[&1].teleport_pending_until_ms, 0,
        "on_enter_world must clear teleport_pending_until_ms"
    );
    assert_eq!(
        w.state.sessions[&1].falling_until_ms, falling_before,
        "on_enter_world must preserve falling_until_ms"
    );
}

#[test]
fn boost_breath_and_doom_sets_grant_millisecond_breath_add() {
    let lv1 = resolve_rule(195, 1, "Boost Breath", 0.0, 0.0, false, 0.0);
    let lv2 = resolve_rule(195, 2, "Boost Breath", 0.0, 0.0, false, 0.0);
    let breath_of = |sem: &l2_skills_core::skill_rules::SkillSemantic| {
        sem.stats.iter().find_map(|(k, v)| match (k.as_str(), v) {
            ("breathAdd", l2_skills_core::skill_rules::StatValue::Num(n)) => Some(*n),
            _ => None,
        })
    };
    assert_eq!(breath_of(&lv1), Some(180_000.0));
    assert_eq!(breath_of(&lv2), Some(300_000.0));
    for set_skill_id in [3525i32, 3527, 3529] {
        let def = l2_items_core::armor_sets::resolve_skill(set_skill_id)
            .expect("Doom armor set skill def");
        let val = def
            .stats
            .iter()
            .find(|kv| kv.key == "breathAdd")
            .map(|kv| kv.val);
        assert_eq!(val, Some(200_000.0), "Doom set skill {set_skill_id}");
    }
    let params = l2_world_data::zones::compute_drowning_params(1000.0, 1.0, 180_000.0);
    assert_eq!(params.duration_ms, 240_000);
}
