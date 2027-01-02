#![forbid(unsafe_code)]
//! Pure-safe Lineage 2 Chronicle 4 GameServer over `l2-net-tokio`, `l2-c4-protocol`,
//! `l2-hot-world-core`, `l2-spatial-core`, `l2-sim-clock`, and `WorldStore`.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use l2_c4_protocol::economy_responses::{encode_items_list, ITEM_LIST_F64_STRIDE};
use l2_c4_protocol::entity_responses::{
    encode_char_info, encode_char_select_info, encode_char_selected, encode_npc_info,
    encode_user_info, CHAR_INFO_F64S_LEN, CHAR_INFO_INTS_LEN, CHAR_SELECT_F64_STRIDE,
    CHAR_SELECT_INT_STRIDE, CHAR_SELECTED_INTS_LEN, NPC_INFO_F64S_LEN, NPC_INFO_INTS_LEN,
    USER_INFO_F64S_LEN, USER_INFO_INTS_LEN,
};
use l2_c4_protocol::game_requests::{decode_game_request, GameRequest, RequestDecodeError};
use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_char_create_fail, encode_char_create_success,
    encode_char_templates, encode_char_templates_list, CharTemplateWire,
    encode_cipher_init, encode_delete_ob, encode_dest_deselected, encode_dest_selected,
    encode_die, encode_logout_success, encode_move_to_location, encode_restart, encode_revive,
    encode_skill_cool_time, encode_social_action, encode_speak, encode_status_update, encode_stop_move,
    encode_target_selected, encode_validate_location,
};
use l2_c4_protocol::social_responses::{
    encode_etc_status_update, encode_relation_changed, encode_shortcut_init,
};
use l2_c4_protocol::{frame_packet, unframe_body, C4XorCipher};
use l2_hot_world_core::{
    EntitySpec, HotWorldEngine, MultiRateClock, BASE_DT_SEC, BASE_HZ, DEFAULT_SPATIAL_CELL_SIZE,
    FLAG_ALIVE, FLAG_COMBAT, FLAG_MOVING, FLAG_REAL_PLAYER, FLAG_SEATED, FLAG_SUMMON,
};
use l2_net_tokio::{NetEvent, TcpServerHandle};
use l2_sim_clock::{SimClock, WallClock};
use l2_spatial_core::SpatialGrid2D;

use crate::auth_server::SessionAdmissionBook;
use crate::data_loader::LoadedWorldData;
use crate::persistence::{
    CharacterQuestRecord, CharacterRecord, CreateCharError, NewCharacterSpec, NewItemSpec,
    NewShortcutSpec, NewSkillSpec, WorldStore,
};
use crate::rsa_raw::is_valid_account_name;

mod admin;
mod aoi;
mod arena;
mod client_requests;
pub(crate) mod bots;
mod blow_skills;
mod alliance;
mod clan;
mod clan_hall;
mod combat;
mod craft;
mod crystal_station;
mod giran_mammon;
mod damage_modifiers;
mod death;
mod dice;
mod effects;
mod enchant;
mod enter_world;
mod fishing;
mod geodata;
mod ground_items;
pub(super) mod henna;
mod interaction;
mod items;
mod kill_rewards;
mod lobby;
mod starter;
mod macros;
mod manor;
mod multisell;
mod movement;
mod npc_dialog;
mod npc_world;
mod observer_bridge;
mod olympiad;
mod party;
mod party_rewards;
mod actor_stats;
mod packets;
pub mod perf;
mod wal_worker;
mod private_store;
mod progression;
mod pvp;
mod quest_adapters;
mod quests;
pub use clan_hall::{
    probe_castle_recovery_runtime_scope, probe_clan_hall_regen_zone, CastleRecoveryScopeProbe,
};
pub use combat::{probe_weapon_sa_proc_catalog, SaProcBindingProbe, SaProcCatalogProbe, SaProcSkillProbe};
pub use effects::{
    probe_effect_restore_before_userinfo, probe_effect_restore_roundtrip, EffectRestoreOrderProbe,
    EffectRestoreProbe,
};
pub use items::probe_castle_regalia_use_item;
pub use kill_rewards::probe_drop_scatter_and_instances;
pub use npc_world::probe_npc_and_quest_regen;
pub use quest_adapters::{probe_quest_family_context_fields, resolve_quest_action_item_give};
pub use quests::{registered_handles_npc_for_quest, registered_has_quest, registered_npc_ids_for_quest, registered_quest_summary, RegisteredQuestSummary};
pub use siege::{probe_castle_function_auto_renew, CastleAutoRenewProbe};
pub use summon::{probe_summon_action_dispatch, SummonActionDispatchProbe};
mod monrace;
mod rift;
mod sepulchers;
mod session;
mod seven_signs;
mod siege;
mod trade;
mod shop;
mod shots;
mod shortcuts;
mod simulation;
mod skill_enchant;
mod skill_requirements;
mod skills;
mod skills_list;
mod spoil_sweep;
mod stat_sources;
mod subclass;
mod summon;
mod teleport;
mod timefmt;
mod toggle_skills;
mod vehicles;
mod warehouse;
mod world_time;

use aoi::*;
use combat::*;
use effects::*;
use ground_items::*;
use multisell::*;
use npc_dialog::*;
use npc_world::*;
use packets::*;
pub use perf::{PerfCollector, SharedPerfCollector};
use private_store::*;
use session::*;
use shop::*;
pub use simulation::SimulationConfig;
use simulation::*;
use skills::*;
use skills_list::*;
use summon::*;
use warehouse::*;


const DEFAULT_PROTOCOL: i32 = 656;
const DEFAULT_AOI_RADIUS: f64 = 3200.0;
const MAX_WORLD_BOUND: i32 = 1_000_000;
const DURABLE_MOVE_STEP_SQ: f64 = 16.0 * 16.0;
const MAX_SPEAK_CHARS: usize = 256;
const MAX_CHAR_NAME_LEN: usize = 16;
const PAPERDOLL_SLOTS: usize = 17;
const MAX_GAME_CONNECTIONS: usize = 4096;

const CHAT_ALL: i32 = 0;
const CHAT_SHOUT: i32 = 1;
const CHAT_TELL: i32 = 2;
const CHAT_CLAN: i32 = 4;
const CHAT_TRADE: i32 = 8;
const CHAT_ALLY: i32 = 9;
const CHAT_HERO_VOICE: i32 = 17;

const CHAR_CREATE_FAIL_GENERAL: i32 = 0;
const CHAR_CREATE_FAIL_TOO_MANY: i32 = 1;
const CHAR_CREATE_FAIL_NAME_EXISTS: i32 = 2;
const CHAR_CREATE_FAIL_LEN_16: i32 = 3;
const CHAR_CREATE_FAIL_BAD_NAME: i32 = 4;

const DEFAULT_START_HP: f64 = 50.0;
const DEFAULT_START_MP: f64 = 25.0;
const STARTER_SHOT_AMOUNT: i64 = 1000;

/// Starting class shot item (`1835` Soulshot: No Grade vs `2509` Spiritshot: No Grade),
/// mirroring `ShotStock.planFor({ classId, rank: 'none' })`.
fn starter_shot_item_id(class_id: u32) -> u32 {
    if matches!(class_id, 10 | 25 | 38 | 49) {
        2509
    } else {
        1835
    }
}

/// Configuration options for [`GameServer`].
#[derive(Clone, Debug)]
pub struct GameServerOptions {
    pub hostname: String,
    pub port: u16,
    pub protocol: i32,
    pub xor_key: [u8; 8],
    pub auto_create: bool,
    pub allow_direct_zero_auth: bool,
    pub tick_hz: u32,
    pub aoi_radius: f64,
    pub checkpoint_interval_ms: u64,
    pub show_monster_level: bool,
}

impl Default for GameServerOptions {
    fn default() -> Self {
        Self {
            hostname: "127.0.0.1".to_string(),
            port: 7777,
            protocol: DEFAULT_PROTOCOL,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: false,
            tick_hz: BASE_HZ,
            aoi_radius: DEFAULT_AOI_RADIUS,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        }
    }
}

/// Snapshot of runtime counters reported by [`GameServer::stats`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GameServerStats {
    pub tick_count: u64,
    pub online_players: usize,
    pub connections: usize,
    pub hot_entities: usize,
}

/// Per-subsystem microsecond breakdown returned by [`GameServer::step_tick_manual`].
#[derive(Clone, Copy, Debug, Default)]
pub struct TickPhaseTimings {
    pub total_us: u64,
    pub hot_world_us: u64,
    pub env_and_pickups_us: u64,
    pub combat_skills_effects_us: u64,
    pub bots_combat_us: u64,
    pub world_misc_us: u64,
    pub npc_day_night_spawns_us: u64,
    pub npc_lifecycle_us: u64,
    pub npc_wander_us: u64,
    pub bots_living_world_us: u64,
    pub bots_sync_visible_us: u64,
    pub siege_manor_festival_us: u64,
    pub aoi_refresh_us: u64,
    pub clan_siege_structs_us: u64,
    pub sqlite_writes_us: u64,
    pub was_base_due: bool,
    pub bots_total: usize,
    pub hot_bots: usize,
    pub tracked_bots: usize,
    pub geo_regions_loaded: usize,
    pub players_online: usize,
    pub npc_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConnPhase {
    AwaitingProtocol,
    AwaitingAuth,
    Lobby,
    InWorld,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PaperdollSlot {
    id: i32,
    self_id: i32,
    enchant: i16,
}

#[derive(Clone, Debug)]
struct PlayerActorView {
    char_id: i64,
    exp: i64,
    inventory_value: crate::persistence::item_value::InventoryValue,
    name: String,
    title: String,
    class_id: i32,
    race: i32,
    sex: i32,
    level: i32,
    karma: i32,
    eval_score: i32,
    /// Active C4 PvP flag (0 or 1) for UserInfo/CharInfo/RelationChanged.
    pvp_flag: i32,
    hair: i32,
    hair_color: i32,
    face: i32,
    head: i32,
    /// Computed collective run/walk speeds (used for movement and server state).
    run_speed: i32,
    walk_speed: i32,
    /// Base template run/walk speeds carried in C4 UserInfo/CharInfo packets.
    base_run_speed: i32,
    base_walk_speed: i32,
    /// Movement multiplier for the active gait (collective/base) and shared
    /// attack-speed multiplier, mirroring C4 CharacterMovementInfo.
    move_mult: f64,
    atk_spd_mult: f64,
    /// C4 walk/run mode toggled through ActionUse / WalkAndRun.
    walking: bool,
    /// Hot-world moving state the current view was built for; movement-conditioned
    /// stat refresh compares this with the live FLAG_MOVING state each tick.
    moving: bool,
    swim_speed: i32,
    cast_spd: i32,
    atk_spd: i32,
    radius: f64,
    size: f64,
    cur_load: f64,
    max_load: f64,
    expand_inventory_level: i32,
    clan_id: i64,
    clan_privileges: i32,
    /// Clan crest/ally display fields resolved from the loaded clan row.
    clan_crest_id: i32,
    clan_large_crest_id: i32,
    clan_ally_id: i64,
    clan_ally_crest_id: i32,
    private_store_type: u8,
    seated: bool,
    abnormal_mask: u32,
    paperdoll: [PaperdollSlot; PAPERDOLL_SLOTS],
    #[cfg(feature = "bots")]
    pvp_potions: u32,
    combat: l2_hot_combat_core::PlayerCombatStats,
    /// HP-percent thresholds (`hp <= maxHp * t / 100`) that can change this
    /// actor's conditional stats; a combat/regen HP change crossing one of
    /// these rebuilds the view (JS `CalculateStats.refresh`).
    hp_condition_thresholds: Vec<f64>,
    /// Per-second base HP/MP/CP regeneration before the hot-world posture state
    /// multiplier (seated 1.5 / moving 0.7 / idle 1.1).
    hp_regen_per_s: f64,
    mp_regen_per_s: f64,
    cp_regen_per_s: f64,
    /// True when a passive or active-effect stat block depends on moving/walking,
    /// so a hot-world movement transition must rebuild this actor's stats/regen.
    has_movement_conditioned_stats: bool,
    /// C4 Weight Penalty (skill 4270) grade 0..4; reported via EtcStatusUpdate
    /// and enforced by the movement/attack/skill guards.
    weight_penalty: i32,
    /// Gear/armor-set/SA/passive multipliers not already read from `session.effects`.
    gear_stats: stat_sources::GearCombatMultipliers,
    /// C4 Noblesse and active Hero aura flags for UserInfo/CharInfo.
    is_noble: bool,
    is_hero: bool,
    /// Active mount NPC template id (0 = unmounted, 12526..=12528 = Strider, 12621 = Wyvern).
    mount_npc_id: i32,
    /// Active summoned cubic type ids (1..=8) serialized in UserInfo/CharInfo.
    cubics: Vec<i16>,
}

impl PlayerActorView {
    /// Equipped weapon self id (`Backpack.fetchEquippedWeapon`): right hand,
    /// falling back to the two-handed slot (`build_char_info_packet` layout).
    pub(super) fn equipped_weapon_self_id(&self) -> u32 {
        let id = if self.paperdoll[7].self_id != 0 {
            self.paperdoll[7].self_id
        } else {
            self.paperdoll[14].self_id
        };
        u32::try_from(id).unwrap_or(0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingClanInvite {
    requestor_conn: u64,
    requestor_char_id: i64,
    invited_char_id: i64,
    clan_id: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingAllyInvite {
    ally_id: i64,
    ally_name: String,
    inviter_clan_id: i64,
    expires_at_ms: i64,
}

struct PendingFriendInvite {
    requestor_char_id: i64,
    requestor_name: String,
    expires_ms: u64,
}

struct ConnSession {
    phase: ConnPhase,
    username: Option<String>,
    selected_char_id: Option<i64>,
    target_id: Option<i32>,
    active_npc_talk: Option<ActiveNpcTalk>,
    crystal_offer: Option<Box<crystal_station::Offer>>,
    active_skill_trainer: Option<u32>,
    active_admin_panel: bool,
    /// Whether this session is currently marked on-duty as a visible GM for `0x81` / petitions.
    gm_duty: bool,
    /// Active summoned cubics (C4 cap: up to 3 via Cubic Mastery skill 143).
    cubics: Vec<summon::ActiveCubic>,
    active_npc_shop: Option<ActiveNpcShop>,
    active_npc_sell_shop: Option<ActiveNpcSellShop>,
    active_warehouse: Option<ActiveWarehouse>,
    active_multisell: Option<ActiveMultiSell>,
    active_seed_id: Option<i32>,
    private_store: Option<PlayerPrivateStore>,
    /// Monotonic revision sequence across store mode switches, close/reopen, and fills.
    private_store_revision: u64,
    manufacture_shop: Option<craft::PlayerManufactureShop>,
    viewed_manufacture_crafter: Option<i64>,
    active_merchant_trade: Option<ActiveMerchantTrade>,
    pending_clan_invite: Option<PendingClanInvite>,
    pending_ally_invite: Option<PendingAllyInvite>,
    pending_cc_invite: Option<party::PendingCcInvite>,
    pending_friend_invite: Option<PendingFriendInvite>,
    /// Cached bidirectional friends (`character_friends`) for login/logout status notices.
    friend_ids: HashSet<i64>,
    /// Cached blocked character IDs (`character_blocks`) for O(1) spam guards.
    blocked_ids: HashSet<i64>,
    /// Persisted `all_block` (`EtcStatusUpdate.msg_refusal`) toggle.
    all_block: bool,
    /// Wall-clock timestamps (ms) of recent non-command player chat messages (flood guard).
    recent_chat_ms: Vec<u64>,
    /// Earliest wall-clock timestamp (ms) when Hero Voice (`Say2` type 17) may be sent again.
    hero_voice_next_ms: u64,
    /// Wall-clock timestamp (ms) of the last rolling dice broadcast (`0xd4`, chat or item).
    last_dice_roll_ms: Option<u64>,
    /// Active party id while the character is in a player party.
    party_id: Option<u64>,
    /// Incoming party invitation (this session is the invite target).
    pending_party_invite: Option<party::PendingPartyInvite>,
    /// Outgoing party invitation (this session is the requestor).
    outgoing_party_invite: Option<party::PendingPartyInvite>,
    /// Incoming player trade request (this session is the target).
    pending_trade_request: Option<trade::PendingTradeRequest>,
    /// Outgoing player trade request (this session is the requestor).
    outgoing_trade_request: Option<trade::PendingTradeRequest>,
    /// Open player-to-player trade escrow for this session.
    active_trade: Option<trade::ActiveTrade>,
    #[cfg(feature = "bots")]
    buff_offer: Option<Box<bots::buff_service::Quote>>,
    #[cfg(feature = "bots")]
    companion_offer: Option<Box<trade::companion::Offer>>,
    #[cfg(feature = "bots")]
    party_hub: party::command::panel::Session,
    #[cfg(feature = "bots")]
    bot_dialogue: bots::companions::dialogue::Session,
    next_purchase_list_id: u32,
    next_shop_item_id: i32,
    quest_states: Vec<CharacterQuestRecord>,
    quest_states_loaded: bool,
    login_max_item_id: i64,
    cipher: C4XorCipher,
    known_actors: HashSet<i64>,
    /// Visible hot living-world bots this player currently knows in AoI.
    known_bots: HashSet<i64>,
    known_npcs: HashSet<u32>,
    known_doors: HashSet<u32>,
    known_ch_doors: HashSet<u32>,
    known_goe_doors: HashSet<u32>,
    known_ground_items: HashSet<u32>,
    known_skills: HashMap<i32, (i32, bool)>,
    /// Last `MacroList` revision sent on this connection (increments per send).
    macro_revision: i32,
    /// C4 auto-shot item ids toggled on by the client for the current actor.
    auto_soulshots: HashSet<i32>,
    /// C4 loaded shot flags (`soulshotLoaded`, `spiritshotLoaded`,
    /// `blessedSpiritshotLoaded`); session state, cleared on relogin.
    soulshot_loaded: bool,
    /// C4 soulshot sub-state for blow skills (`0` = empty, `1` = charged, `2` = retained post-blow).
    soulshot_state: u8,
    spiritshot_loaded: bool,
    blessed_spiritshot_loaded: bool,
    /// Last monotonic timestamp (ms) when a discrete C4 3-second player regen
    /// tick ran for this session (`None` before initialization on enter-world).
    last_regen_broadcast_ms: Option<u64>,
    /// Last ring/earring paperdoll slot equipped in this session so equipping a 3rd
    /// paired accessory alternates slots instead of always replacing the canonical one.
    last_ring_slot: Option<i32>,
    last_earring_slot: Option<i32>,
    /// C4 walk/run movement mode toggled through `ActionUse` / `WalkAndRun`.
    walking: bool,
    /// Mounted NPC template id (`0` = unmounted, `12526..=12528` = Strider, `12621` = Wyvern).
    mount_npc_id: i32,
    /// Control item id of the currently mounted pet (cleared on dismount/death/logout).
    mounted_pet_control_item_id: Option<i64>,
    dwarven_recipes: Vec<i32>,
    common_recipes: Vec<i32>,
    player_approach: Option<PlayerApproachState>,
    skill_approach: Option<PlayerSkillApproach>,
    pickup_approach: Option<u32>,
    active_enchant_item: Option<enchant::ActiveEnchantItem>,
    skill_reuse_until: HashMap<u32, u64>,
    /// Original reuse duration (ms) per skill id, for `SkillCoolTime` UI duration.
    skill_reuse_duration_ms: HashMap<u32, u64>,
    /// Cooldown row level metadata preserved across persistence (JS SkillReuse row level).
    skill_reuse_level: HashMap<u32, i32>,
    /// Last reported Expertise penalty grade (`C4GradePenalty.penalty`); used to
    /// emit `EtcStatusUpdate` only when the grade changes.
    expertise_penalty: i32,
    /// Wall-clock deadline of the 15 s C4 PvP flag (0 = unflagged).
    pvp_flag_started_ms: u64,
    pvp_flag_until_ms: u64,
    pvp_flag_wire: i32,
    /// Last reported C4 Weight Penalty grade (`C4WeightPenalty.penalty`); used to
    /// emit `EtcStatusUpdate` only when the grade changes.
    weight_penalty: i32,
    /// `ValidatePosition` fall cooldown deadline (`actor.fallingUntil`). Like JS
    /// `actor.fallingUntil` it is not reset by restart.
    falling_until_ms: u64,
    /// Deadline (ms) while a post-teleport `Appeared` (`0x30`) is awaited;
    /// suppresses stale pre-teleport `ValidatePosition` / `StopMove` packets.
    teleport_pending_until_ms: u64,
    /// Deferred destination arrival state cleared on `Appearing` (`0x30`) or
    /// after `TELEPORT_APPEAR_FALLBACK_TIMEOUT_MS`.
    pending_appear: Option<teleport::PendingTeleportArrival>,
    /// True once `EnterWorld` finishes until the client sends its initial `Appearing` (`0x30`).
    awaiting_initial_appear: bool,
    /// Whether the player is currently submerged inside a C4 water zone.
    in_water: bool,
    /// Wall-clock deadline when the current underwater breath gauge expires.
    drown_at_ms: Option<u64>,
    /// Wall-clock deadline for the next 1 Hz drowning damage tick.
    next_drown_tick_ms: Option<u64>,
    /// Active C4 swamp zone movement multiplier (`1.0` outside swamps).
    env_swamp_move_mul: f64,
    /// Active C4 Mother Tree / healing sanctuary zone `(zone_id, hp_bonus, mp_bonus, leave_msg_id)`.
    env_mother_tree: Option<(u32, f64, f64, i32)>,
    /// Next tick deadline (`now_ms`) per active C4 damage zone ID.
    env_damage_next_ms: HashMap<u32, u64>,
    /// Next trigger deadline (`now_ms`) per active C4 poison/effect zone ID.
    env_poison_next_ms: HashMap<u32, u64>,
    /// Next trigger deadline (`now_ms`) per active C4 instant-skill zone ID.
    env_instant_skill_next_ms: HashMap<u32, u64>,
    effects: Vec<ActiveEffect>,
    next_effect_expiry_ms: Option<u64>,
    pending_death_effect_recompute: bool,
    /// C4 sonic/force charges (`ChargeLifecycle`), ten-minute stack deadline.
    charges: i32,
    charges_expire_at_ms: u64,
    /// Active elemental seeds (`(element, expires_at_ms)`) for 1285-1289.
    elemental_seeds: Vec<(String, u64)>,
    /// Active toggle skills (drains, Relax/stealth/Fake Death state).
    toggle_states: Vec<toggle_skills::ToggleState>,
    /// Pending resurrection confirmation dialog offer (`ConfirmDlg 0xed`).
    pending_resurrect: Option<l2_c4_rules_core::skills_buffs::PendingResurrectOffer>,
    #[cfg(feature = "bots")]
    rescue_window: bots::revival::OfferWindow,
    /// Equipped Henna symbol IDs loaded from `character_hennas` (ordered by slot).
    henna_symbols: Vec<i32>,
    /// Active fishing minigame state (`fishing.rs`).
    fishing: Option<fishing::ActiveFishingSession>,
    /// Whether a fishing shot is currently charged for the next cast/action.
    fishing_shot_charged: bool,
    /// Equipped fishing lure item ID (fallback for lures without template rows).
    equipped_lure_item_id: Option<i32>,
    /// Whether this player is currently inside a Dimensional Rift room.
    in_rift: bool,
    combat: PlayerCombatState,
    actor: Option<PlayerActorView>,
}

impl ConnSession {
    fn new(xor_key: [u8; 8]) -> Self {
        Self {
            phase: ConnPhase::AwaitingProtocol,
            username: None,
            selected_char_id: None,
            target_id: None,
            active_npc_talk: None,
            crystal_offer: None,
            active_skill_trainer: None,
            active_admin_panel: false,
            gm_duty: false,
            cubics: Vec::new(),
            active_npc_shop: None,
            active_npc_sell_shop: None,
            active_warehouse: None,
            active_multisell: None,
            active_seed_id: None,
            private_store: None,
            private_store_revision: 0,
            manufacture_shop: None,
            viewed_manufacture_crafter: None,
            active_merchant_trade: None,
            pending_clan_invite: None,
            pending_ally_invite: None,
            pending_cc_invite: None,
            pending_friend_invite: None,
            friend_ids: HashSet::new(),
            blocked_ids: HashSet::new(),
            all_block: false,
            recent_chat_ms: Vec::new(),
            hero_voice_next_ms: 0,
            last_dice_roll_ms: None,
            party_id: None,
            pending_party_invite: None,
            outgoing_party_invite: None,
            pending_trade_request: None,
            outgoing_trade_request: None,
            active_trade: None,
            #[cfg(feature = "bots")]
            buff_offer: None,
            #[cfg(feature = "bots")]
            companion_offer: None,
            #[cfg(feature = "bots")]
            party_hub: Default::default(),
            #[cfg(feature = "bots")]
            bot_dialogue: Default::default(),
            next_purchase_list_id: 0,
            next_shop_item_id: 10_000_000,
            quest_states: Vec::new(),
            quest_states_loaded: false,
            login_max_item_id: 0,
            cipher: C4XorCipher::new(xor_key),
            known_actors: HashSet::new(),
            known_bots: HashSet::new(),
            known_npcs: HashSet::new(),
            known_doors: HashSet::new(),
            known_ch_doors: HashSet::new(),
            known_goe_doors: HashSet::new(),
            known_ground_items: HashSet::new(),
            known_skills: HashMap::new(),
            macro_revision: 0,
            auto_soulshots: HashSet::new(),
            soulshot_loaded: false,
            soulshot_state: 0,
            spiritshot_loaded: false,
            blessed_spiritshot_loaded: false,
            last_regen_broadcast_ms: None,
            last_ring_slot: None,
            last_earring_slot: None,
            walking: false,
            mount_npc_id: 0,
            mounted_pet_control_item_id: None,
            dwarven_recipes: Vec::new(),
            common_recipes: Vec::new(),
            player_approach: None,
            skill_approach: None,
            pickup_approach: None,
            active_enchant_item: None,
            skill_reuse_until: HashMap::new(),
            skill_reuse_duration_ms: HashMap::new(),
            skill_reuse_level: HashMap::new(),
            expertise_penalty: 0,
            pvp_flag_started_ms: 0,
            pvp_flag_until_ms: 0,
            pvp_flag_wire: 0,
            weight_penalty: 0,
            falling_until_ms: 0,
            teleport_pending_until_ms: 0,
            pending_appear: None,
            awaiting_initial_appear: false,
            in_water: false,
            drown_at_ms: None,
            next_drown_tick_ms: None,
            env_swamp_move_mul: 1.0,
            env_mother_tree: None,
            env_damage_next_ms: HashMap::new(),
            env_poison_next_ms: HashMap::new(),
            env_instant_skill_next_ms: HashMap::new(),
            effects: Vec::new(),
            next_effect_expiry_ms: None,
            pending_death_effect_recompute: false,
            charges: 0,
            charges_expire_at_ms: 0,
            elemental_seeds: Vec::new(),
            toggle_states: Vec::new(),
            pending_resurrect: None,
            #[cfg(feature = "bots")]
            rescue_window: Default::default(),
            henna_symbols: Vec::new(),
            fishing: None,
            fishing_shot_charged: false,
            equipped_lure_item_id: None,
            in_rift: false,
            combat: PlayerCombatState::default(),
            actor: None,
        }
    }

    fn frame_outbound(&mut self, payload: &[u8]) -> Option<Vec<u8>> {
        if self.cipher.is_enabled() {
            let mut encrypted = payload.to_vec();
            self.cipher.encrypt_in_place(&mut encrypted);
            frame_packet(&encrypted)
        } else {
            frame_packet(payload)
        }
    }
}

enum OutboundCmd {
    Send(u64, Vec<u8>),
    End(u64, Option<Vec<u8>>),
    Close(u64),
}

struct WorldState {
    sessions: HashMap<u64, ConnSession>,
    char_to_conn: HashMap<i64, u64>,
    hot_world: HotWorldEngine,
    aoi_grid: SpatialGrid2D,
    npc_world: NpcWorld,
    ground_items: GroundItemWorld,
    geodata: geodata::NativeGeodata,
    pub(super) arena_duel: Option<arena::ActiveArenaDuel>,
    clock: MultiRateClock,
    wall_clock: WallClock,
    tick_count: u64,
    sim: WorldSim,
    last_committed_pos: HashMap<i64, (i32, i32, i32)>,
    last_checkpoint_ms: u64,
    closing: bool,
    scratch_combat_conns: Vec<u64>,
    aoi_online_scratch: Vec<(u64, i64, f64, f64, f64)>,
    aoi_scratch_ids: Vec<u32>,
    aoi_desired_actors: HashSet<i64>,
    aoi_desired_npcs: HashSet<u32>,
    aoi_desired_ground_items: HashSet<u32>,
    aoi_arrived_actors: Vec<i64>,
    aoi_departed_actors: Vec<i64>,
    aoi_arrived_npcs: Vec<u32>,
    aoi_departed_npcs: Vec<u32>,
    aoi_arrived_ground_items: Vec<u32>,
    aoi_departed_ground_items: Vec<u32>,
}

impl WorldState {
    /// Active monotonic simulation milliseconds (honors manual benchmark clock override).
    #[inline(always)]
    pub(super) fn now_ms(&self) -> u64 {
        self.sim
            .manual_now_ms
            .unwrap_or_else(|| self.wall_clock.now_ms())
    }

    /// Wall-clock epoch milliseconds: the simulation's monotonic `WallClock`
    /// offset by the epoch at startup, for persisted/scheduled/observer timestamps.
    fn epoch_now_ms(&self) -> i64 {
        self.sim
            .epoch_origin_ms
            .saturating_add(self.now_ms() as i64)
    }
}

/// Publish the launcher's population counters through an atomic status file, so
/// the desktop wrapper does not depend on the WorldObserver HTTP server.
fn write_launcher_status_file(
    path: &std::path::Path,
    bots: usize,
    players: usize,
    capacity: usize,
    now_ms: u64,
) {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(format!(".tmp.{}", std::process::id()));
    let tmp_path = std::path::PathBuf::from(tmp);
    let payload = format!(
        "{{\"bots\":{},\"players\":{},\"capacity\":{},\"updatedAt\":{}}}\n",
        bots, players, capacity, now_ms
    );
    if std::fs::write(&tmp_path, payload.as_bytes()).is_ok() {
        if std::fs::rename(&tmp_path, path).is_err() {
            let _ = std::fs::remove_file(&tmp_path);
        }
    }
}

struct GameRuntime {
    opts: GameServerOptions,
    world_data: Arc<LoadedWorldData>,
    store: Arc<Mutex<WorldStore>>,
    admissions: SessionAdmissionBook,
    state: Mutex<WorldState>,
    tcp: Mutex<Option<TcpServerHandle>>,
    tick_stop: (Mutex<bool>, Condvar),
    perf: SharedPerfCollector,
}

struct TempProbeDir(std::path::PathBuf);

impl TempProbeDir {
    fn new(tag: &str) -> Result<Self, String> {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "l2solo-runtime-probe-{tag}-{}-{id}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("failed to create probe dir {}: {e}", dir.display()))?;
        Ok(Self(dir))
    }

    fn db_path(&self) -> std::path::PathBuf {
        self.0.join("world.sqlite")
    }
}

impl Drop for TempProbeDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_isolated_probe_runtime(
    world_data: Arc<LoadedWorldData>,
    tag: &str,
) -> Result<(TempProbeDir, GameRuntime), String> {
    let dir = TempProbeDir::new(tag)?;
    let (mut store, _) = WorldStore::open(&dir.db_path())
        .map_err(|e| format!("WorldStore::open failed: {e}"))?;
    store.set_world_data(Arc::clone(&world_data));
    let store = Arc::new(Mutex::new(store));
    let wall_clock = WallClock::new();
    let start_ms = wall_clock.now_ms();
    let state = WorldState {
        sessions: HashMap::new(),
        char_to_conn: HashMap::new(),
        hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE)
            .map_err(|e| format!("HotWorldEngine::new failed: {e:?}"))?,
        aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE)
            .map_err(|e| format!("SpatialGrid2D::new failed: {e:?}"))?,
        npc_world: NpcWorld::new(start_ms),
        ground_items: GroundItemWorld::new(),
        geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
        arena_duel: None,
        clock: MultiRateClock::new(start_ms),
        wall_clock,
        tick_count: 0,
        sim: WorldSim::default(),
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
    let runtime = GameRuntime {
        opts: GameServerOptions::default(),
        world_data,
        store,
        admissions: SessionAdmissionBook::new(),
        state: Mutex::new(state),
        tcp: Mutex::new(None),
        tick_stop: (Mutex::new(false), Condvar::new()),
        perf: Default::default(),
    };
    Ok((dir, runtime))
}

fn attach_probe_player(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
) -> Result<(), String> {
    let ch = runtime
        .store
        .lock()
        .map_err(|_| "store lock poisoned".to_string())?
        .character_by_id(char_id)
        .ok_or_else(|| format!("character {char_id} missing"))?;
    let mut session = ConnSession::new([0u8; 8]);
    session.phase = ConnPhase::InWorld;
    session.username = Some(ch.username.clone());
    session.selected_char_id = Some(ch.id);
    let mods = l2_hot_combat_core::EffectStatModifiers::default();
    let (_, view, max_hp, max_mp, max_cp) = build_user_info_and_view_with_effects(
        &ch,
        &runtime.world_data,
        0,
        true,
        0,
        false,
        &mods,
        0,
        false,
    );
    session.actor = Some(view);
    state.sessions.insert(conn_id, session);
    state.char_to_conn.insert(ch.id, conn_id);
    state
        .hot_world
        .upsert_entity(EntitySpec {
            entity_id: ch.id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: max_hp as f32,
            max_hp: max_hp as f32,
            mp: max_mp as f32,
            max_mp: max_mp as f32,
            cp: max_cp as f32,
            max_cp: max_cp as f32,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: ch.loc_x as f32,
            y: ch.loc_y as f32,
            z: ch.loc_z as f32,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        })
        .map_err(|e| format!("hot_world upsert_entity failed: {e:?}"))?;
    state
        .aoi_grid
        .upsert(ch.id as u32, f64::from(ch.loc_x), f64::from(ch.loc_y));
    Ok(())
}

fn f64_to_i32(val: f64) -> i32 {
    if !val.is_finite() {
        return 0;
    }
    val.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

fn bounded_i64_to_i32(val: i64) -> i32 {
    val.clamp(0, i64::from(i32::MAX)) as i32
}

/// Emits `EtcStatusUpdate` (0xf3) when the Expertise penalty grade or the C4
/// Weight Penalty grade changed from the last reported values (matching
/// `C4GradePenalty.sync` + `C4WeightPenalty.sync`). The wire Expertise flag is
/// `min(grade, 1)`; Weight Penalty carries the grade 0..4 in field 2.
fn sync_etc_status_grades(
    state: &mut WorldState,
    conn_id: u64,
    expertise_grade: i32,
    weight_penalty: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return;
    };
    if session.expertise_penalty == expertise_grade && session.weight_penalty == weight_penalty {
        return;
    }
    session.expertise_penalty = expertise_grade;
    session.weight_penalty = weight_penalty;
    let msg_refusal = i32::from(session.all_block);
    let charges = session.charges.max(0);
    let pkt = encode_etc_status_update(
        charges,
        weight_penalty,
        msg_refusal,
        0,
        i32::from(expertise_grade > 0),
    );
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

/// Recomputes the actor's Expertise penalty grade and compares the reported
/// Weight Penalty grade, emitting `EtcStatusUpdate` on a change.
fn sync_etc_status_flags(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    ch: &CharacterRecord,
    weight_penalty: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let expertise_grade = stat_sources::expertise_penalty_grade(world_data, ch);
    sync_etc_status_grades(state, conn_id, expertise_grade, weight_penalty, outbound);
}

fn coords_within_world_bounds(x: i32, y: i32, z: i32) -> bool {
    (-MAX_WORLD_BOUND..=MAX_WORLD_BOUND).contains(&x)
        && (-MAX_WORLD_BOUND..=MAX_WORLD_BOUND).contains(&y)
        && (-MAX_WORLD_BOUND..=MAX_WORLD_BOUND).contains(&z)
}

fn compute_l2_heading(dx: f64, dy: f64, fallback: i32) -> i32 {
    l2_world_data::movement::compute_l2_heading(dx, dy, fallback)
}

fn is_valid_char_create_appearance(race: i32, sex: i32, class_id: i32, hair: i32, hair_color: i32, face: i32) -> bool {
    if !LoadedWorldData::is_starting_class(class_id, race) {
        return false;
    }
    if sex != 0 && sex != 1 {
        return false;
    }
    let max_hair = if sex == 0 { 4 } else { 6 };
    (0..=max_hair).contains(&hair) && (0..=3).contains(&hair_color) && (0..=2).contains(&face)
}


impl GameRuntime {
    fn dispatch_outbound(&self, cmds: Vec<OutboundCmd>) {
        if cmds.is_empty() {
            return;
        }
        let Ok(guard) = self.tcp.lock() else {
            return;
        };
        let Some(handle) = guard.as_ref() else {
            return;
        };
        for cmd in cmds {
            match cmd {
                OutboundCmd::Send(conn_id, frame) => {
                    let _ = handle.send(conn_id, frame);
                }
                OutboundCmd::End(conn_id, opt_frame) => {
                    let _ = handle.end_connection(conn_id, opt_frame);
                }
                OutboundCmd::Close(conn_id) => {
                    let _ = handle.close_connection(conn_id);
                }
            }
        }
    }

    fn handle_event(&self, event: NetEvent) {
        let mut outbound = Vec::new();
        let wait_start = Instant::now();
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        let wait_us = perf::elapsed_us(wait_start);
        if state.closing && !matches!(event, NetEvent::Close { .. }) {
            return;
        }
        let is_packet_event = matches!(&event, NetEvent::Packet { .. });
        let online_before = state.char_to_conn.len();
        match event {
            NetEvent::Open { conn_id, .. } => {
                if state.sessions.len() >= MAX_GAME_CONNECTIONS {
                    outbound.push(OutboundCmd::Close(conn_id));
                } else {
                    state
                        .sessions
                        .insert(conn_id, ConnSession::new(self.opts.xor_key));
                }
            }
            NetEvent::Packet { conn_id, frame } => {
                self.handle_packet(&mut state, conn_id, &frame, &mut outbound, wait_us);
            }
            NetEvent::PeerEof { conn_id } => {
                despawn_session_actor(&mut state, &self.store, conn_id, &mut outbound);
                state.sessions.remove(&conn_id);
                outbound.push(OutboundCmd::End(conn_id, None));
            }
            NetEvent::InvalidFrame { conn_id, .. } | NetEvent::Error { conn_id, .. } => {
                despawn_session_actor(&mut state, &self.store, conn_id, &mut outbound);
                state.sessions.remove(&conn_id);
                outbound.push(OutboundCmd::Close(conn_id));
            }
            NetEvent::Close { conn_id } => {
                despawn_session_actor(&mut state, &self.store, conn_id, &mut outbound);
                state.sessions.remove(&conn_id);
            }
        }
        // Refresh the observer player projection only when an observer client is
        // active and the online set changed (enter-world / logout / connection loss);
        // ordinary packets and idle servers must not allocate JSON on the hot path.
        let mut observer_us: Option<u64> = None;
        if !is_packet_event || online_before != state.char_to_conn.len() {
            if let Some(observer) = state.sim.config.observer.as_ref() {
                if observer.is_live_active() {
                    let t_obs = Instant::now();
                    let players = observer_bridge::build_players(
                        &state,
                        &self.world_data,
                        state.epoch_now_ms() as u64,
                    );
                    observer.update_players(players);
                    observer_us = Some(perf::elapsed_us(t_obs));
                }
            }
        }
        // Dispatch while holding `state` (global lock order `state -> tcp`) so concurrent
        // threads cannot reorder rolling XOR-encrypted frames onto the wire.
        self.dispatch_outbound(outbound);
        drop(state);
        if let Some(us) = observer_us {
            self.perf.record_observer_us(us);
        }
    }

    fn handle_packet(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        frame: &[u8],
        outbound: &mut Vec<OutboundCmd>,
        wait_us: u64,
    ) {
        let t_pkt = Instant::now();
        let opcode_label = self.handle_packet_inner(state, conn_id, frame, outbound);
        self.perf.record_packet_timing(opcode_label, perf::elapsed_us(t_pkt), Some(wait_us));
    }

    fn handle_packet_inner(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        frame: &[u8],
        outbound: &mut Vec<OutboundCmd>,
    ) -> &'static str {
        let Ok(raw_body) = unframe_body(frame) else {
            despawn_session_actor(state, &self.store, conn_id, outbound);
            state.sessions.remove(&conn_id);
            outbound.push(OutboundCmd::Close(conn_id));
            return "InvalidFrame";
        };
        let mut decrypted = raw_body.to_vec();
        let phase = {
            let Some(session) = state.sessions.get_mut(&conn_id) else {
                return "MissingSession";
            };
            if session.cipher.is_enabled() {
                session.cipher.decrypt_in_place(&mut decrypted);
            }
            session.phase
        };

        let req = match decode_game_request(&decrypted) {
            Ok(req) => req,
            Err(RequestDecodeError::UnknownOpcode(_)) => return "Unknown",
            Err(_) => {
                if phase == ConnPhase::AwaitingProtocol || phase == ConnPhase::AwaitingAuth {
                    state.sessions.remove(&conn_id);
                    outbound.push(OutboundCmd::End(conn_id, None));
                }
                return "DecodeError";
            }
        };

        let opcode_label = req.perf_label();
        match req {
            GameRequest::ProtocolVersion { protocol } => {
                self.on_protocol_version(state, conn_id, protocol, outbound);
            }
            GameRequest::AuthLogin {
                username,
                key2,
                key1,
                ..
            } => {
                self.on_auth_login(state, conn_id, &username, key1, key2, outbound);
            }
            GameRequest::Logout => {
                self.on_logout(state, conn_id, outbound);
            }
            GameRequest::EnterCharCreation => {
                if phase == ConnPhase::Lobby {
                    const STARTER_ARCHETYPES: [(i32, u32); 9] = [
                        (0, 0),
                        (0, 10),
                        (1, 18),
                        (1, 25),
                        (2, 31),
                        (2, 38),
                        (3, 44),
                        (3, 49),
                        (4, 53),
                    ];
                    let rows: Option<Vec<CharTemplateWire>> = STARTER_ARCHETYPES
                        .iter()
                        .map(|&(race, class_id)| {
                            let tpl = self.world_data.static_world.get_class_template(class_id)?;
                            Some(CharTemplateWire {
                                race,
                                class_id: class_id as i32,
                                base_str: tpl.base_str.round() as i32,
                                base_dex: tpl.base_dex.round() as i32,
                                base_con: tpl.base_con.round() as i32,
                                base_int: tpl.base_int.round() as i32,
                                base_wit: tpl.base_wit.round() as i32,
                                base_men: tpl.base_men.round() as i32,
                            })
                        })
                        .collect();
                    let pkt = match rows {
                        Some(ref list) => encode_char_templates_list(list),
                        None => encode_char_templates(),
                    };
                    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                }
            }
            GameRequest::CreateNewChar {
                name,
                race,
                sex,
                class_id,
                hair,
                hair_color,
                face,
            } => {
                self.on_create_new_char(
                    state,
                    conn_id,
                    name,
                    race,
                    sex,
                    class_id,
                    hair,
                    hair_color,
                    face,
                    outbound,
                );
            }
            GameRequest::CharDelete { slot } => {
                self.on_char_delete(state, conn_id, slot, outbound);
            }
            GameRequest::CharSelected { slot } => {
                self.on_char_selected(state, conn_id, slot, outbound);
            }
            GameRequest::EnterWorld => {
                self.on_enter_world(state, conn_id, outbound);
            }
            GameRequest::MoveToLocation {
                dst_x,
                dst_y,
                dst_z,
                ..
            } => {
                self.on_move_to_location(state, conn_id, dst_x, dst_y, dst_z, outbound);
            }
            GameRequest::Say { text } => {
                if !dice::try_handle_dice_chat(state, conn_id, &text, outbound) {
                    self.on_speak(state, conn_id, 0, text, None, outbound);
                }
            }
            GameRequest::MoveBackwardToLocation {
                dst_x,
                dst_y,
                dst_z,
                ..
            } => {
                self.on_move_to_location(state, conn_id, dst_x, dst_y, dst_z, outbound);
            }
            GameRequest::StopMove {
                loc_x,
                loc_y,
                loc_z,
                head,
            } => {
                self.on_stop_move(state, conn_id, loc_x, loc_y, loc_z, head, outbound);
            }
            GameRequest::ValidatePosition {
                loc_x,
                loc_y,
                loc_z,
                head,
                vehicle_id,
            } => {
                self.on_validate_position(
                    state, conn_id, loc_x, loc_y, loc_z, head, vehicle_id, outbound,
                );
            }
            GameRequest::Speak(speak_req) => {
                if speak_req.kind == 0
                    && dice::try_handle_dice_chat(state, conn_id, &speak_req.text, outbound)
                {
                    // Handled by rolling dice broadcast (0xd4).
                } else {
                    self.on_speak(
                        state,
                        conn_id,
                        speak_req.kind,
                        speak_req.text,
                        speak_req.target,
                        outbound,
                    );
                }
            }
            GameRequest::Action { id, .. } => {
                self.on_action(state, conn_id, id, outbound);
            }
            GameRequest::HtmlLink { link } => {
                self.on_html_link(state, conn_id, &link, outbound);
            }
            GameRequest::Purchase(req) => {
                self.on_purchase(state, conn_id, req, outbound);
            }
            GameRequest::Sell { items_flat } => {
                self.on_sell(state, conn_id, items_flat, outbound);
            }
            GameRequest::WarehouseDeposit { pairs_flat } => {
                self.on_warehouse_deposit(state, conn_id, pairs_flat, outbound);
            }
            GameRequest::WarehouseWithdraw { pairs_flat } => {
                self.on_warehouse_withdraw(state, conn_id, pairs_flat, outbound);
            }
            GameRequest::RequestPackageSendableItemList { object_id } => {
                self.on_request_package_sendable_item_list(state, conn_id, object_id, outbound);
            }
            GameRequest::RequestPackageSend { parsed } => {
                self.on_request_package_send(state, conn_id, parsed, outbound);
            }
            GameRequest::QuestList => {
                self.on_quest_list(state, conn_id, outbound);
            }
            GameRequest::QuestAbort { quest_id } => {
                self.on_quest_abort(state, conn_id, quest_id, outbound);
            }
            GameRequest::Attack { id, action_id, .. } => {
                self.on_attack_request(state, conn_id, id, action_id == 1, outbound);
            }
            GameRequest::SkillUse { skill_id, ctrl, .. } => {
                handle_skill_use_request(
                    &self.world_data,
                    &self.store,
                    state,
                    conn_id,
                    skill_id,
                    ctrl != 0,
                    outbound,
                );
            }
            GameRequest::ActionUse { action_id, ctrl, .. } => {
                self.on_action_use_request(state, conn_id, action_id, ctrl != 0, outbound);
            }
            GameRequest::DestCancel { .. } => {
                self.on_dest_cancel(state, conn_id, outbound);
            }
            GameRequest::ItemsList => {
                self.on_items_list(state, conn_id, outbound);
            }
            GameRequest::UnequipItem { slot } => {
                self.on_unequip_item(state, conn_id, slot, outbound);
            }
            GameRequest::DropItem {
                id,
                count,
                loc_x,
                loc_y,
                loc_z,
            } => {
                self.on_drop_item(state, conn_id, id, count, loc_x, loc_y, loc_z, outbound);
            }
            GameRequest::UseItem { id, .. } => {
                if !dice::try_handle_dice_use_item(&self.store, state, conn_id, id, outbound) {
                    self.on_use_item(state, conn_id, id, outbound);
                }
            }
            GameRequest::EnchantItem { object_id } => {
                self.on_enchant_item(state, conn_id, object_id, outbound);
            }
            GameRequest::RecipeBookOpen { book_type } => {
                self.on_recipe_book_open(state, conn_id, book_type == 0, outbound);
            }
            GameRequest::RecipeItemMakeInfo { recipe_id } => {
                self.on_recipe_item_make_info(state, conn_id, recipe_id, outbound);
            }
            GameRequest::RecipeItemMakeSelf { recipe_id } => {
                self.on_recipe_item_make_self(state, conn_id, recipe_id, outbound);
            }
            GameRequest::PrivateStoreManageSell => {
                self.on_private_store_manage_sell(state, conn_id, outbound);
            }
            GameRequest::PrivateStoreTitle { store_type, title } => {
                self.on_private_store_title(state, conn_id, store_type, title, outbound);
            }
            GameRequest::PrivateStoreListSell { parsed } => {
                self.on_private_store_list_sell(state, conn_id, parsed, outbound);
            }
            GameRequest::PrivateStoreQuitSell => {
                self.on_private_store_quit_sell(state, conn_id, outbound);
            }
            GameRequest::PrivateStoreBuy { parsed } => {
                self.on_private_store_buy(state, conn_id, parsed, outbound);
            }
            GameRequest::PetitionSubmit { content, kind } => {
                self.on_petition_submit(state, conn_id, &content, kind, outbound);
            }
            GameRequest::PetitionCancel => {
                self.on_petition_cancel(state, conn_id, outbound);
            }
            GameRequest::GmList => {
                self.on_gm_list(state, conn_id, outbound);
            }
            GameRequest::RequestJoinAlly { target_id } => {
                self.on_request_join_ally(state, conn_id, target_id, outbound);
            }
            GameRequest::RequestAnswerJoinAlly { answer } => {
                self.on_request_answer_join_ally(state, conn_id, answer, outbound);
            }
            GameRequest::RequestWithdrawalAlly => {
                self.on_request_withdrawal_ally(state, conn_id, outbound);
            }
            GameRequest::RequestOustAlly { name } => {
                self.on_request_oust_ally(state, conn_id, name, outbound);
            }
            GameRequest::RequestDismissAlly => {
                self.on_request_dismiss_ally(state, conn_id, outbound);
            }
            GameRequest::RequestSetAllyCrest(outcome) => {
                self.on_request_set_ally_crest(state, conn_id, outcome, outbound);
            }
            GameRequest::RequestAllyCrest { crest_id } => {
                self.on_request_ally_crest(state, conn_id, crest_id, outbound);
            }
            GameRequest::RequestAllyInfo => {
                self.on_request_ally_info(state, conn_id, outbound);
            }
            GameRequest::Restart => {
                self.on_restart(state, conn_id, outbound);
            }
            GameRequest::RestartPoint { location } => {
                self.on_restart_point(state, conn_id, location, outbound);
            }
            GameRequest::TradeRequest { target_id } => {
                self.on_trade_request(state, conn_id, target_id, outbound);
            }
            GameRequest::TradeDone { response } => {
                self.on_trade_done(state, conn_id, response, outbound);
            }
            GameRequest::AnswerTradeRequest { response } => {
                self.on_answer_trade_request(state, conn_id, response, outbound);
            }
            GameRequest::AskForTeamUp { name, distribution } => {
                self.on_ask_for_team_up(state, conn_id, &name, distribution, outbound);
            }
            GameRequest::AnswerForTeamUp { answer } => {
                self.on_answer_for_team_up(state, conn_id, answer, outbound);
            }
            GameRequest::RequestJoinPledge { target_id } => {
                self.on_request_join_pledge(state, conn_id, target_id, outbound);
            }
            GameRequest::RequestAnswerJoinPledge { answer } => {
                self.on_request_answer_join_pledge(state, conn_id, answer, outbound);
            }
            GameRequest::RequestPledgeMemberList => {
                self.on_request_pledge_member_list(state, conn_id, outbound);
            }
            GameRequest::RequestWithdrawalPledge => {
                self.on_request_withdrawal_pledge(state, conn_id, outbound);
            }
            GameRequest::RequestSsqStatus { page } => {
                self.on_request_ssq_status(state, conn_id, page, outbound);
            }
            GameRequest::AddTradeItem {
                trade_id,
                object_id,
                count,
            } => {
                self.on_add_trade_item(
                    state, conn_id, trade_id, object_id, count, outbound,
                );
            }
            GameRequest::SocialAction { action_id } => {
                self.on_social_action(state, conn_id, action_id, outbound);
            }
            GameRequest::ChangeWaitType { wait_type } => {
                self.on_change_wait_type(state, conn_id, wait_type, outbound);
            }
            GameRequest::RequestOustPledgeMember { name } => {
                self.on_request_oust_pledge_member(state, conn_id, name, outbound);
            }
            GameRequest::DismissParty => {
                self.on_dismiss_party(state, conn_id, outbound);
            }
            GameRequest::OustPartyMember { name } => {
                self.on_oust_party_member(state, conn_id, &name, outbound);
            }
            GameRequest::RequestDismissParty => {
                self.on_request_dismiss_party(state, conn_id, outbound);
            }
            GameRequest::ChangePartyLeader { name } => {
                self.on_change_party_leader(state, conn_id, &name, outbound);
            }
            GameRequest::Appeared => {
                self.on_appeared(state, conn_id, outbound);
            }
            GameRequest::AddShortcut {
                kind,
                slot,
                id,
                unknown,
            } => {
                self.on_add_shortcut(state, conn_id, kind, slot, id, unknown, outbound);
            }
            GameRequest::RemoveShortcut { slot } => {
                self.on_remove_shortcut(state, conn_id, slot, outbound);
            }
            GameRequest::SkillsList | GameRequest::MagicList => {
                self.on_skills_list(state, conn_id, outbound);
            }
            GameRequest::RequestAcquireSkillInfo {
                id,
                level,
                skill_type,
            } => {
                self.on_request_acquire_skill_info(state, conn_id, id, level, skill_type, outbound);
            }
            GameRequest::RequestAcquireSkill {
                id,
                level,
                skill_type,
            } => {
                self.on_request_acquire_skill(state, conn_id, id, level, skill_type, outbound);
            }
            GameRequest::StartRotating => {
                self.on_start_rotating();
            }
            GameRequest::FinishRotating => {
                self.on_finish_rotating();
            }
            GameRequest::ClanWarDeclare { name } => {
                self.on_clan_war_declare(state, conn_id, name.as_deref(), outbound);
            }
            GameRequest::ClanWarWithdraw { name } => {
                self.on_clan_war_withdraw(state, conn_id, name.as_deref(), outbound);
            }
            GameRequest::RequestSetPledgeCrest(outcome) => {
                self.on_request_set_pledge_crest(state, conn_id, outcome, outbound);
            }
            GameRequest::RequestGiveNickName { name, title } => {
                self.on_request_give_nick_name(state, conn_id, name, title, outbound);
            }
            GameRequest::ShowBoard => {
                self.on_show_board(state, conn_id, outbound);
            }
            GameRequest::TrashItem { id, count } => {
                self.on_trash_item(state, conn_id, id, count, outbound);
            }
            GameRequest::GetOnVehicle {
                vehicle_id,
                loc_x,
                loc_y,
                loc_z,
            } => {
                self.on_get_on_vehicle(state, conn_id, vehicle_id, loc_x, loc_y, loc_z, outbound);
            }
            GameRequest::MoveToLocationInVehicle {
                vehicle_id,
                dst_x,
                dst_y,
                dst_z,
                orig_x,
                orig_y,
                orig_z,
            } => {
                self.on_move_to_location_in_vehicle(
                    state, conn_id, vehicle_id, dst_x, dst_y, dst_z, orig_x, orig_y, orig_z,
                    outbound,
                );
            }
            GameRequest::GetOffVehicle {
                vehicle_id,
                loc_x,
                loc_y,
                loc_z,
            } => {
                self.on_get_off_vehicle(state, conn_id, vehicle_id, loc_x, loc_y, loc_z, outbound);
            }
            GameRequest::CannotMoveAnymoreInVehicle {
                vehicle_id,
                loc_x,
                loc_y,
                loc_z,
                head,
            } => {
                self.on_cannot_move_anymore_in_vehicle(
                    state, conn_id, vehicle_id, loc_x, loc_y, loc_z, head, outbound,
                );
            }
            GameRequest::FriendInvite { name } => {
                self.on_friend_invite(state, conn_id, &name, outbound);
            }
            GameRequest::AnswerFriendInvite { response } => {
                self.on_answer_friend_invite(state, conn_id, response, outbound);
            }
            GameRequest::FriendList | GameRequest::ReplyL2FriendList => {
                self.on_friend_list(state, conn_id, outbound);
            }
            GameRequest::FriendDel { name } => {
                self.on_friend_del(state, conn_id, &name, outbound);
            }
            GameRequest::RequestBlock { action } => {
                self.on_request_block(state, conn_id, action, outbound);
            }
            GameRequest::RequestPledgeInfo { clan_id } => {
                self.on_request_pledge_info(state, conn_id, clan_id, outbound);
            }
            GameRequest::RequestPledgeCrest { crest_id, clan_id } => {
                self.on_request_pledge_crest(state, conn_id, crest_id, clan_id, outbound);
            }
            GameRequest::CrystallizeItem { object_id, count } => {
                self.on_crystallize_item(state, conn_id, object_id, count, outbound);
            }
            GameRequest::PetRename { name } => {
                self.on_pet_rename(state, conn_id, &name, outbound);
            }
            GameRequest::PetUseItem { object_id } => {
                self.on_pet_use_item(state, conn_id, object_id, outbound);
            }
            GameRequest::PetDepositItem { object_id, amount } => {
                self.on_pet_deposit_item(state, conn_id, object_id, amount, outbound);
            }
            GameRequest::PetWithdrawItem {
                object_id,
                amount,
                ..
            } => {
                self.on_pet_withdraw_item(state, conn_id, object_id, amount, outbound);
            }
            GameRequest::PrivateStoreManageBuy => {
                self.on_private_store_manage_buy(state, conn_id, outbound);
            }
            GameRequest::PrivateStoreListBuy { rows_flat } => {
                self.on_private_store_list_buy(state, conn_id, rows_flat, outbound);
            }
            GameRequest::PrivateStoreQuitBuy => {
                self.on_private_store_quit_buy(state, conn_id, outbound);
            }
            GameRequest::PrivateStoreSell { parsed } => {
                self.on_private_store_sell(state, conn_id, parsed, outbound);
            }
            GameRequest::RequestSkillCoolTime => {
                self.on_request_skill_cool_time(state, conn_id, outbound);
            }
            GameRequest::UserCommand { command } => {
                self.on_user_command(state, conn_id, command, outbound);
            }
            GameRequest::MultiSellChoose {
                list_id,
                entry_id,
                amount,
            } => {
                self.on_multi_sell_choose(state, conn_id, list_id, entry_id, amount, outbound);
            }
            GameRequest::RecipeShopManageList => {
                self.on_recipe_shop_manage_list(state, conn_id, None, outbound);
            }
            GameRequest::RecipeShopMessageSet { title } => {
                self.on_recipe_shop_message_set(state, conn_id, &title, outbound);
            }
            GameRequest::RecipeShopListSet { pairs_flat } => {
                self.on_recipe_shop_list_set(state, conn_id, pairs_flat, outbound);
            }
            GameRequest::RecipeShopManageQuit => {
                self.on_recipe_shop_manage_quit(state, conn_id, outbound);
            }
            GameRequest::RecipeShopManageCancel => {
                self.on_recipe_shop_manage_cancel(state, conn_id, outbound);
            }
            GameRequest::RecipeShopMakeInfo {
                crafter_id,
                recipe_id,
            } => {
                self.on_recipe_shop_make_info(state, conn_id, crafter_id, recipe_id, outbound);
            }
            GameRequest::RecipeShopMakeItem {
                crafter_id,
                recipe_id,
                unknown,
            } => {
                self.on_recipe_shop_make_item(
                    state, conn_id, crafter_id, recipe_id, unknown, outbound,
                );
            }
            GameRequest::RecipeShopManagePrev { crafter_id } => {
                self.on_recipe_shop_manage_prev(state, conn_id, crafter_id, outbound);
            }
            GameRequest::Recommend { target_id } => {
                self.on_recommend(state, conn_id, target_id, outbound);
            }
            GameRequest::HennaList => {
                self.on_henna_list(state, conn_id, outbound);
            }
            GameRequest::HennaItemInfo { symbol_id } => {
                self.on_henna_item_info(state, conn_id, symbol_id, outbound);
            }
            GameRequest::HennaEquip { symbol_id } => {
                self.on_henna_equip(state, conn_id, symbol_id, outbound);
            }
            GameRequest::HennaRemoveList => {
                self.on_henna_remove_list(state, conn_id, outbound);
            }
            GameRequest::HennaItemRemoveInfo { symbol_id } => {
                self.on_henna_item_remove_info(state, conn_id, symbol_id, outbound);
            }
            GameRequest::HennaRemove { symbol_id } => {
                self.on_henna_remove(state, conn_id, symbol_id, outbound);
            }
            GameRequest::DlgAnswer {
                message_id,
                answer,
            } => {
                self.on_dlg_answer(state, conn_id, message_id, answer, 0, outbound);
            }
            GameRequest::RequestPledgePower { parsed } => {
                self.on_request_pledge_power(state, conn_id, parsed, outbound);
            }
            GameRequest::MacroMake(parsed) => {
                self.on_macro_make(state, conn_id, parsed, outbound);
            }
            GameRequest::MacroDelete { macro_id } => {
                self.on_macro_delete(state, conn_id, macro_id, outbound);
            }
            GameRequest::ShowMap => {
                self.on_show_map(state, conn_id, outbound);
            }
            GameRequest::ExtendedAutoSoulShot { item_id, enabled } => {
                self.on_auto_soul_shot(state, conn_id, item_id, enabled, outbound);
            }
            GameRequest::RequestExEnchantSkillInfo { skill_id, skill_level } => {
                skill_enchant::on_request_ex_enchant_skill_info(
                    &self.world_data,
                    &self.store,
                    state,
                    conn_id,
                    skill_id,
                    skill_level,
                    outbound,
                );
            }
            GameRequest::RequestExEnchantSkill { skill_id, skill_level } => {
                skill_enchant::on_request_ex_enchant_skill(
                    &self.world_data,
                    &self.store,
                    state,
                    conn_id,
                    skill_id,
                    skill_level,
                    outbound,
                );
            }
            GameRequest::ObserverEnd | GameRequest::ExOlympiadObserverEnd => {
                olympiad::handle_bypass_olympiad(
                    self,
                    state,
                    conn_id,
                    &["olympiad", "observe-end"],
                    outbound,
                );
            }
            GameRequest::ListPartyWaiting {
                page,
                min_level,
                max_level,
            } => {
                self.on_list_party_waiting(state, conn_id, page, min_level, max_level, outbound);
            }
            GameRequest::ManagePartyRoom {
                room_id,
                max_members,
                min_level,
                max_level,
                loot_distribution,
                title,
            } => {
                self.on_manage_party_room(
                    state,
                    conn_id,
                    room_id,
                    max_members,
                    min_level,
                    max_level,
                    loot_distribution,
                    title,
                    outbound,
                );
            }
            GameRequest::JoinPartyRoom { room_id, .. } => {
                self.on_join_party_room(state, conn_id, room_id, outbound);
            }
            GameRequest::ExOustFromPartyRoom { member_id } => {
                self.on_ex_oust_from_party_room(state, conn_id, member_id, outbound);
            }
            GameRequest::ExDismissPartyRoom => {
                self.on_ex_dismiss_party_room(state, conn_id, outbound);
            }
            GameRequest::ExWithdrawPartyRoom { room_id } => {
                self.on_ex_withdraw_party_room(state, conn_id, room_id, outbound);
            }
            GameRequest::ExRequestManorList => {
                self.on_ex_request_manor_list(state, conn_id, outbound);
            }
            GameRequest::RequestBuySeed(req) => {
                self.on_request_buy_seed(state, conn_id, req, outbound);
            }
            GameRequest::ExProcureCropList { entries } => {
                self.on_ex_procure_crop_list(state, conn_id, entries, outbound);
            }
            GameRequest::ExSetSeed { manor_id, entries } => {
                self.on_ex_set_seed(state, conn_id, manor_id, entries, outbound);
            }
            GameRequest::ExSetCrop { manor_id, entries } => {
                self.on_ex_set_crop(state, conn_id, manor_id, entries, outbound);
            }
            GameRequest::ExAskJoinMpcc { name } => {
                self.on_ex_ask_join_mpcc(state, conn_id, name, outbound);
            }
            GameRequest::ExAcceptJoinMpcc { answer } => {
                self.on_ex_accept_join_mpcc(state, conn_id, answer, outbound);
            }
            GameRequest::ExOustFromMpcc { name } => {
                self.on_ex_oust_from_mpcc(state, conn_id, name, outbound);
            }
            GameRequest::ExRequestPledgeEmblem { crest_id } => {
                self.on_request_pledge_emblem(state, conn_id, crest_id, outbound);
            }
            GameRequest::ExSetPledgeEmblem(outcome) => {
                self.on_request_set_pledge_emblem(state, conn_id, outcome, outbound);
            }
            GameRequest::RequestCastleSiegeInfo { castle_id } => {
                self.on_request_castle_siege_info(state, conn_id, castle_id, outbound);
            }
            GameRequest::RequestCastleSiegeAttackerList { castle_id } => {
                self.on_request_castle_siege_attacker_list(state, conn_id, castle_id, outbound);
            }
            GameRequest::RequestCastleSiegeDefenderList { castle_id } => {
                self.on_request_castle_siege_defender_list(state, conn_id, castle_id, outbound);
            }
            GameRequest::RequestJoinCastleSiege {
                castle_id,
                is_attacker,
                is_joining,
            } => {
                self.on_request_join_castle_siege(
                    state,
                    conn_id,
                    castle_id,
                    is_attacker,
                    is_joining,
                    outbound,
                );
            }
            GameRequest::RequestConfirmCastleSiegeWaitingList {
                castle_id,
                clan_id,
                ok,
            } => {
                self.on_request_confirm_castle_siege_waiting_list(
                    state, conn_id, castle_id, clan_id, ok, outbound,
                );
            }
            GameRequest::RequestSetCastleSiegeTime {
                castle_id,
                time_sec,
            } => {
                self.on_request_set_castle_siege_time(
                    state, conn_id, castle_id, time_sec, outbound,
                );
            }
            GameRequest::RequestLinkHtml { link } => {
                self.on_request_link_html(state, conn_id, &link, outbound);
            }
            GameRequest::RequestRecipeBookItemDelete { recipe_id } => {
                self.on_request_recipe_book_item_delete(state, conn_id, recipe_id, outbound);
            }
            GameRequest::L2FriendSay { message, target } => {
                self.on_l2_friend_say(state, conn_id, &message, &target, outbound);
            }
            GameRequest::ExWriteHeroWords { words } => {
                self.on_ex_write_hero_words(state, conn_id, &words, outbound);
            }
            GameRequest::ExOlympiadMatchList => {
                self.on_ex_olympiad_match_list(state, conn_id, outbound);
            }
            // Decoded C4 656 interactive requests whose server subsystem is not yet wired:
            // respond with ActionFailed while in-world so clients never hang waiting.
            // Note: EquipItem (0x10) must not route to on_use_item (which consumes items/unequips).
            GameRequest::PetGetItem { object_id } => {
                summon::on_pet_pickup_item(
                    &self.world_data,
                    Some(&self.store),
                    state,
                    conn_id,
                    (object_id > 0).then_some(object_id as u32),
                    outbound,
                );
            }
            GameRequest::EquipItem { .. }
            | GameRequest::GetItem { .. }
            | GameRequest::CreatePledge { .. }
            | GameRequest::DismissPledge
            | GameRequest::RestoreCharacter { .. }
            | GameRequest::RequestRide { .. }
            | GameRequest::TargetUserFromMenu { .. }
            | GameRequest::BuyPreview(_)
            | GameRequest::RequestPetitionVote(_) => {
                if state
                    .sessions
                    .get(&conn_id)
                    .is_some_and(|s| s.phase == ConnPhase::InWorld)
                {
                    queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                }
            }
            GameRequest::RequestNetPing { ping_id, .. } => {
                self.on_net_ping(state, conn_id, ping_id, outbound);
            }
            // Decoded C4 656 legacy no-op / notification / UI-toggle / GM-only requests.
            // Verified C4 656 server no-ops (superseded in C4 by instant 0x4d/0x4f clan war,
            // removed alliance war/personal surrender/pet-drop, and 0xa1..0xa3 siege info):
            // 0x47, 0x4e, 0x50..0x52, 0x69, 0x8d, 0x98..0x9c, 0xc9.
            GameRequest::ChangeMoveType { .. }
            | GameRequest::WriteHtml(_)
            | GameRequest::MagicSkillList { .. }
            | GameRequest::ShortCutUse
            | GameRequest::SetPartyMemberListOpen
            | GameRequest::SetPartyMemberListClose
            | GameRequest::ShowPledgeMemberListClose
            | GameRequest::ShowPledgeInfo
            | GameRequest::MoveWithDelta { .. }
            | GameRequest::RequestSiegeInfo
            | GameRequest::SekCostume
            | GameRequest::ReplyStartPledgeWar
            | GameRequest::ReplyStopPledgeWar
            | GameRequest::SurrenderPledgeWar
            | GameRequest::ReplySurrenderPledgeWar
            | GameRequest::TestPledgeCrest
            | GameRequest::TransferPledgePower
            | GameRequest::SysCmd2
            | GameRequest::DestroyQuest
            | GameRequest::PledgeExtendedInfo { .. }
            | GameRequest::SurrenderPersonally
            | GameRequest::RequestGmCommand { .. }
            | GameRequest::PrivateStoreManageCancel
            | GameRequest::PrivateStoreListReq
            | GameRequest::ReviveReply
            | GameRequest::TutorialLinkHtml { .. }
            | GameRequest::TutorialPassCmdToServer { .. }
            | GameRequest::TutorialQuestionMarkPressed { .. }
            | GameRequest::TutorialClientEvent { .. }
            | GameRequest::DropItemFromPet
            | GameRequest::PrivateStoreBuyManageCancel
            | GameRequest::PrivateStoreBuyListReq
            | GameRequest::TimeCheck
            | GameRequest::StartAllianceWar
            | GameRequest::ReplyStartAllianceWar
            | GameRequest::StopAllianceWar
            | GameRequest::ReplyStopAllianceWar
            | GameRequest::SurrenderAllianceWar
            | GameRequest::RequestRemainTime
            | GameRequest::SnoopQuit { .. }
            | GameRequest::RequestSellProcureDeprecated
            | GameRequest::RequestPledgeWarInfo
            | GameRequest::ReplyGameGuardInfo { .. }
            | GameRequest::MsnChatLog { .. }
            | GameRequest::Reload => {}
            GameRequest::ExtendedOther { sub_opcode: _ } => {
                self.on_extended_other();
            }
        }
        opcode_label
    }

}


impl GameRuntime {
    fn step_discrete_summon_regen(
        state: &mut WorldState,
        vitals_now_ms: u64,
        regen_tick_ms: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let due_summons: Vec<(u32, i64, f32)> = state
            .npc_world
            .summons
            .iter_mut()
            .filter_map(|(&npc_id, s)| {
                if s.pet_dead
                    || state.npc_world.npcs.get(&npc_id).is_none_or(|n| n.dead)
                    || state
                        .hot_world
                        .get_entity(npc_id)
                        .is_none_or(|snap| (snap.flags & FLAG_SUMMON) == 0)
                {
                    return None;
                }
                let last_ms = match s.last_regen_broadcast_ms {
                    Some(ts) => ts,
                    None => {
                        s.last_regen_broadcast_ms = Some(vitals_now_ms);
                        return None;
                    }
                };
                let elapsed_ms = vitals_now_ms.saturating_sub(last_ms);
                if elapsed_ms < regen_tick_ms {
                    return None;
                }
                s.last_regen_broadcast_ms = Some(vitals_now_ms);
                let step_sec = if elapsed_ms > regen_tick_ms.saturating_mul(2) {
                    l2_stat_core::REGEN_TICK_SECONDS as f32
                } else {
                    (elapsed_ms as f64 / 1000.0) as f32
                };
                Some((npc_id, s.owner_char_id, step_sec))
            })
            .collect();
        let mut summon_vitals_changed = Vec::new();
        for (npc_id, owner_char_id, step_sec) in due_summons {
            if state.hot_world.step_entity_vitals(npc_id, step_sec) {
                summon_vitals_changed.push((npc_id, owner_char_id));
            }
        }
        for (npc_id, owner_char_id) in summon_vitals_changed {
            if let Some(snap) = state.hot_world.get_entity(npc_id) {
                let status = build_vitals_status_update(
                    npc_id as i32,
                    f64::from(snap.hp),
                    f64::from(snap.max_hp),
                    f64::from(snap.mp),
                    f64::from(snap.max_mp),
                    0.0,
                    0.0,
                );
                let owner_pid = u32::try_from(owner_char_id).ok();
                broadcast_to_npc_viewers(state, npc_id, owner_pid, &status, outbound);
                if let Some(&owner_conn) = state.char_to_conn.get(&owner_char_id)
                    && let Some(pet_status) =
                        summon::build_pet_status_update_packet(state, npc_id, vitals_now_ms)
                {
                    queue_send(&mut state.sessions, owner_conn, &pet_status, outbound);
                }
            }
        }
    }

    fn tick_step(&self, dt_sec: f32) {
        let _ = self.tick_step_inner(dt_sec, false);
    }

    fn tick_step_inner(&self, dt_sec: f32, collect_timings: bool) -> Option<TickPhaseTimings> {
        let mut outbound = Vec::new();
        let Ok(mut state) = self.state.lock() else {
            return None;
        };
        if state.closing {
            return None;
        }
        let t_tick = Instant::now();
        let t_hot = Instant::now();
        let bots_enabled = cfg!(feature = "bots") && state.sim.config.bot_population.enabled;
        let mut combat_skills_effects_us = 0u64;
        let mut bots_us = 0u64;
        let mut bots_combat_us = 0u64;
        let mut bots_living_world_us = 0u64;
        let mut bots_sync_visible_us = 0u64;
        let (mut siege_us, mut manor_us, mut festival_us) = (0u64, 0u64, 0u64);
        let mut sqlite_writes_us = 0u64;
        let mut observer_us: Option<u64> = None;

        state.clock.advance_steps(1);
        state.tick_count = state.tick_count.saturating_add(1);
        let _ = state.hot_world.advance_tick();

        // Actors with movement-conditioned stat blocks (171/1297/225) rebuild
        // when the hot-world moving flag changes (move start / arrival / stop).
        let movement_tracked: Vec<(u64, i64, bool)> = state
            .sessions
            .iter()
            .filter_map(|(&conn_id, session)| {
                let actor = session.actor.as_ref()?;
                if !actor.has_movement_conditioned_stats {
                    return None;
                }
                Some((conn_id, actor.char_id, actor.moving))
            })
            .collect();
        // C4 Weight Penalty Lv4 (skill 4270 immobile): an actor who became
        // overloaded while moving stops immediately (EffectRestrictions.canMove).
        let overloaded_movers: Vec<(u64, i64, i32)> = state
            .sessions
            .iter()
            .filter_map(|(&conn_id, session)| {
                let actor = session.actor.as_ref()?;
                if !stat_sources::weight_penalty_blocks_move(actor.weight_penalty) {
                    return None;
                }
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                ((snap.flags & FLAG_MOVING) != 0).then_some((conn_id, actor.char_id, actor.head))
            })
            .collect();
        for (conn_id, char_id, head) in overloaded_movers {
            let Some(snap) = state.hot_world.get_entity(char_id as u32) else {
                continue;
            };
            let _ = state.hot_world.stop_movement(char_id as u32);
            let stop_pkt = encode_stop_move(
                char_id as i32,
                f64_to_i32(f64::from(snap.x)),
                f64_to_i32(f64::from(snap.y)),
                f64_to_i32(f64::from(snap.z)),
                head,
            );
            broadcast_to_player_and_viewers(&mut state, conn_id, &stop_pkt, &mut outbound);
        }
        let arrived = state.hot_world.step_movement(dt_sec, false);
        let arrived_set: HashSet<u32> = arrived.into_iter().collect();
        clan_hall::refresh_online_clan_hall_regen_from_cache(&mut state);
        let movement_changed: Vec<u64> = movement_tracked
            .iter()
            .filter_map(|&(conn_id, char_id, was_moving)| {
                let now_moving = state
                    .hot_world
                    .get_entity(char_id as u32)
                    .is_some_and(|snap| (snap.flags & FLAG_MOVING) != 0);
                (now_moving != was_moving).then_some(conn_id)
            })
            .collect();
        // HP-percent conditional stats (Rsk. Evasion, Final Frenzy, ...) must
        // follow regen ticks; only actors with tracked thresholds are checked.
        let regen_tracked: Vec<(u64, i64, f32)> = state
            .sessions
            .iter()
            .filter_map(|(&conn_id, session)| {
                if session.pending_appear.is_some() {
                    return None;
                }
                let actor = session.actor.as_ref()?;
                if actor.hp_condition_thresholds.is_empty() {
                    return None;
                }
                let hp = state.hot_world.get_entity(actor.char_id as u32)?.hp;
                Some((conn_id, actor.char_id, hp))
            })
            .collect();
        // Step non-player vitals continuously while real players and active
        // player summons/pets (`FLAG_SUMMON`) regenerate on C4's discrete
        // 3-second interval matching `StatusUpdate (0x0e)` and `PetStatusUpdate (0xb5)`
        // so passive regen never silently offsets DoT or Transfer Pain deltas between broadcasts.
        let _ = state.hot_world.step_non_player_vitals(dt_sec, false);
        let vitals_now_ms = state.now_ms();
        let regen_tick_ms = (l2_stat_core::REGEN_TICK_SECONDS * 1000.0).round() as u64;
        let due_players: Vec<(u64, u32, f32)> = state
            .sessions
            .iter_mut()
            .filter_map(|(&conn_id, s)| {
                if s.phase != ConnPhase::InWorld {
                    return None;
                }
                let actor = s.actor.as_ref()?;
                let last_ms = match s.last_regen_broadcast_ms {
                    Some(ts) => ts,
                    None => {
                        s.last_regen_broadcast_ms = Some(vitals_now_ms);
                        return None;
                    }
                };
                let elapsed_ms = vitals_now_ms.saturating_sub(last_ms);
                if elapsed_ms < regen_tick_ms {
                    return None;
                }
                s.last_regen_broadcast_ms = Some(vitals_now_ms);
                let step_sec = if elapsed_ms > regen_tick_ms.saturating_mul(2) {
                    l2_stat_core::REGEN_TICK_SECONDS as f32
                } else {
                    (elapsed_ms as f64 / 1000.0) as f32
                };
                Some((conn_id, actor.char_id as u32, step_sec))
            })
            .collect();
        let mut vitals_changed = Vec::new();
        for (conn_id, entity_id, step_sec) in due_players {
            if state.hot_world.step_entity_vitals(entity_id, step_sec) {
                vitals_changed.push((conn_id, entity_id));
            }
        }
        let _ = items::refresh_players_after_vitals_step(
            &self.world_data,
            &self.store,
            &mut state,
            &regen_tracked,
            &mut outbound,
        );
        // Broadcast StatusUpdate (0x0e) immediately on every discrete 3-second
        // regen tick that changed a player's HP/MP/CP (even when only MP or CP
        // regenerated or the player has no hp_condition_thresholds).
        for (conn_id, entity_id) in vitals_changed {
            if state
                .sessions
                .get(&conn_id)
                .is_some_and(|s| s.pending_appear.is_some())
            {
                continue;
            }
            if let Some(snap) = state.hot_world.get_entity(entity_id) {
                let status = build_vitals_status_update(
                    entity_id as i32,
                    f64::from(snap.hp),
                    f64::from(snap.max_hp),
                    f64::from(snap.mp),
                    f64::from(snap.max_mp),
                    f64::from(snap.cp),
                    f64::from(snap.max_cp),
                );
                queue_send(&mut state.sessions, conn_id, &status, &mut outbound);
            }
        }
        Self::step_discrete_summon_regen(&mut state, vitals_now_ms, regen_tick_ms, &mut outbound);
        for conn_id in movement_changed {
            if state
                .sessions
                .get(&conn_id)
                .is_some_and(|s| s.pending_appear.is_some())
            {
                continue;
            }
            let _ = items::refresh_actor_equipment_and_stats(
                &self.world_data,
                &self.store,
                &mut state,
                conn_id,
                true,
                true,
                false,
                &mut outbound,
            );
        }
        let _ = state
            .hot_world
            .update_lod_tiers(1500.0, 2000.0, 3500.0, 6000.0, 9000.0);

        let online_chars: Vec<(i64, i32)> = state
            .char_to_conn
            .iter()
            .filter_map(|(&char_id, &conn_id)| {
                let head = state.sessions.get(&conn_id)?.actor.as_ref()?.head;
                Some((char_id, head))
            })
            .collect();

        let mut any_moved = false;
        let mut to_commit: Vec<(i64, i32, i32, i32, i32)> = Vec::new();
        let mut arrived_water_sync: Vec<(u64, i32, i32, i32)> = Vec::new();
        for (char_id, head) in online_chars {
            // Never persist mid-ocean coordinates for passengers aboard a runtime-only boat.
            if state.sim.vehicles.boat_id_for_char(char_id) != 0 {
                continue;
            }
            let entity_id = char_id as u32;
            let Some(snap) = state.hot_world.get_entity(entity_id) else {
                continue;
            };
            let ix = f64_to_i32(f64::from(snap.x));
            let iy = f64_to_i32(f64::from(snap.y));
            let iz = f64_to_i32(f64::from(snap.z));
            state
                .aoi_grid
                .upsert(entity_id, f64::from(snap.x), f64::from(snap.y));

            if olympiad::is_spectator(&state, char_id) {
                continue;
            }

            let just_arrived = arrived_set.contains(&entity_id);
            if just_arrived {
                if let Some(&conn_id) = state.char_to_conn.get(&char_id) {
                    arrived_water_sync.push((conn_id, ix, iy, iz));
                }
            }
            let prev = state.last_committed_pos.get(&char_id).copied();
            let dist_sq = match prev {
                Some((px, py, pz)) => {
                    let dx = f64::from(ix) - f64::from(px);
                    let dy = f64::from(iy) - f64::from(py);
                    let dz = f64::from(iz) - f64::from(pz);
                    dx * dx + dy * dy + dz * dz
                }
                None => DURABLE_MOVE_STEP_SQ,
            };
            if dist_sq > 0.0 {
                any_moved = true;
            }
            if !olympiad::is_spectating(&state, char_id)
                && !olympiad::is_in_active_olympiad_match(&state, char_id)
                && ((just_arrived && prev != Some((ix, iy, iz))) || dist_sq >= DURABLE_MOVE_STEP_SQ)
            {
                to_commit.push((char_id, ix, iy, iz, head));
            }
        }

        if !to_commit.is_empty() {
            if let Ok(mut st) = self.store.lock() {
                let mut recorded = Vec::with_capacity(to_commit.len());
                for (char_id, ix, iy, iz, head) in to_commit {
                    if st.record_location(char_id, ix, iy, iz, head, false).is_ok() {
                        recorded.push((char_id, ix, iy, iz));
                    }
                }
                if !recorded.is_empty() {
                    let t_sql = Instant::now();
                    let flushed = st.flush_hot_wal().is_ok();
                    sqlite_writes_us = sqlite_writes_us.saturating_add(perf::elapsed_us(t_sql));
                    if flushed {
                        for (char_id, ix, iy, iz) in recorded {
                            state.last_committed_pos.insert(char_id, (ix, iy, iz));
                        }
                    }
                }
            }
        }

        let hot_world_us = perf::elapsed_us(t_hot);
        let t_env = Instant::now();
        let now_ms = state.now_ms();
        for (conn_id, ix, iy, iz) in arrived_water_sync {
            movement::sync_water_state(
                &self.world_data,
                &mut state,
                conn_id,
                ix,
                iy,
                iz,
                now_ms,
                &mut outbound,
            );
            movement::sync_environmental_zones(
                &self.world_data,
                &self.store,
                &mut state,
                conn_id,
                ix,
                iy,
                iz,
                now_ms,
                &mut outbound,
            );
        }
        teleport::flush_expired_pending_teleports(
            &self.world_data,
            &self.store,
            &mut state,
            now_ms,
            self.opts.aoi_radius,
            self.opts.show_monster_level,
            &mut outbound,
        );
        movement::tick_drowning(&self.world_data, &self.store, &mut state, now_ms, &mut outbound);
        movement::tick_environmental_zones(
            &self.world_data,
            &self.store,
            &mut state,
            now_ms,
            &mut outbound,
        );
        tick_ground_pickups(&self.world_data, &self.store, &mut state, &arrived_set, &mut outbound);
        let env_and_pickups_us = perf::elapsed_us(t_env);
        let t_combat = Instant::now();
        tick_combat(&self.world_data, &self.store, &mut state, now_ms, &mut outbound);
        combat_skills_effects_us = combat_skills_effects_us.saturating_add(perf::elapsed_us(t_combat));
        #[cfg(feature = "bots")]
        let bot_begin = bots_enabled.then(||state.sim.living.work.timers());
        let t_bots = (bots_enabled || collect_timings).then(Instant::now);
        bots::tick_bot_combat_with_stats(
            &self.world_data,
            &self.store,
            &mut state,
            &mut outbound,
        );
        bots::tick_bot_trades(&mut state);
        #[cfg(feature = "bots")]
        if state.sim.inference.is_some() {
            bots::inference::tick(self, &mut state, &mut outbound);
        }
        if let Some(t0) = t_bots {
            let dt = perf::elapsed_us(t0);
            bots_combat_us = dt;
            if bots_enabled {
                bots_us = bots_us.saturating_add(dt);
            }
        }
        let t_misc = Instant::now();
        #[cfg(feature = "bots")]
        party::command::verify_clans(&mut state, &self.store, now_ms);
        #[cfg(feature = "bots")]
        if bots_enabled {
            let now = state.epoch_now_ms();
            bots::living_world::town_visits::advance(&self.world_data, &mut state, Some(&self.store), now, &mut outbound);
        }
        party::tick_party(&mut state, now_ms, &mut outbound);
        trade::tick_trades(&mut state, now_ms, &mut outbound);
        arena::tick_arena_duel(&mut state, now_ms, &mut outbound);
        fishing::tick_fishing(&mut state, now_ms, &mut outbound);
        any_moved |= vehicles::tick_vehicles(&self.world_data, &self.store, &mut state, now_ms, dt_sec, &mut outbound);
        monrace::tick_monrace(&mut state, now_ms, &mut outbound);
        let rift_now_ms = state.epoch_now_ms();
        rift::tick_rift(
            &self.world_data,
            &mut state,
            rift_now_ms,
            self.opts.aoi_radius,
            self.opts.show_monster_level,
            &mut outbound,
        );
        sepulchers::tick_sepulchers(
            &mut state,
            rift_now_ms,
            self.opts.aoi_radius,
            self.opts.show_monster_level,
            &mut outbound,
        );
        sepulchers::drain_pending_chapel_key_recovery(
            &self.world_data,
            &self.store,
            &mut state,
            &mut outbound,
        );
        olympiad::tick_olympiad(
            &self.world_data,
            &self.store,
            &mut state,
            now_ms,
            self.opts.aoi_radius,
            self.opts.show_monster_level,
            &mut outbound,
        );
        let world_misc_us = perf::elapsed_us(t_misc);
        let t_se = Instant::now();
        tick_summons(&self.world_data, &self.store, &mut state, now_ms, &mut outbound);
        summon::tick_cubics(&self.world_data, &self.store, &mut state, now_ms, &mut outbound);
        tick_effects(
            &self.world_data,
            &self.store,
            &mut state,
            now_ms,
            self.opts.show_monster_level,
            &mut outbound,
        );
        combat_skills_effects_us = combat_skills_effects_us.saturating_add(perf::elapsed_us(t_se));
        let t_dn = Instant::now();
        let day_night_now = world_time::is_game_night(state.epoch_now_ms());
        let day_night_changed = sync_day_night_spawns(
            &self.world_data,
            &mut state,
            day_night_now,
            self.opts.aoi_radius,
            self.opts.show_monster_level,
            &mut outbound,
        );
        if day_night_changed {
            let online_conns: Vec<u64> = state
                .sessions
                .iter()
                .filter(|(_, s)| s.phase == ConnPhase::InWorld)
                .map(|(&cid, _)| cid)
                .collect();
            for conn_id in online_conns {
                items::refresh_actor_equipment_and_stats(
                    &self.world_data,
                    &self.store,
                    &mut state,
                    conn_id,
                    true,
                    false,
                    false,
                    &mut outbound,
                );
            }
        }
        let npc_day_night_spawns_us = perf::elapsed_us(t_dn);
        let t_lc = Instant::now();
        tick_npc_lifecycle_with_store(
            Some(&self.world_data),
            Some(&self.store),
            &mut state,
            now_ms,
            self.opts.aoi_radius,
            self.opts.show_monster_level,
            &mut outbound,
        );
        if !state.npc_world.respawned_boss_ids.is_empty() {
            let drained: Vec<u32> = state.npc_world.respawned_boss_ids.drain(..).collect();
            if let Ok(st) = self.store.lock() {
                let t_sql = Instant::now();
                for boss_id in drained {
                    if let Err(err) = st.delete_raid_boss_respawn(boss_id) {
                        eprintln!("l2-server: failed to clear raid_boss_state for {boss_id}: {err}");
                    }
                }
                sqlite_writes_us = sqlite_writes_us.saturating_add(perf::elapsed_us(t_sql));
            }
        }
        let npc_lifecycle_us = perf::elapsed_us(t_lc);
        let t_wander = Instant::now();
        tick_npc_wander(
            &self.world_data,
            &mut state,
            now_ms,
            self.opts.aoi_radius,
            &mut outbound,
        );
        let npc_wander_us = perf::elapsed_us(t_wander);

        // Base castle/siege/manor/seven-signs tick runs unconditionally;
        // autonomous bot simulation runs inside `bots::tick_living_world`.
        let epoch_now_i64 = state.epoch_now_ms();
        let base_due = !state.sim.sieges_initialized
            || epoch_now_i64.saturating_sub(state.sim.last_siege_tick_ms) >= 1_000;
        let mut bots_changed = false;
        // Background model results can arrive between the one-second
        // economic passes. Commit bounded work on the next free frame.
        #[cfg(feature = "bots")]
        if bots_enabled && (state.sim.inference.is_some() || state.sim.living.has_clan_objectives()) {
            let start = Instant::now();
            bots::living_world::strategy::tick(&self.world_data, &self.store, &mut state, epoch_now_i64);
            bots::living_world::titles::tick(&self.world_data, &self.store, &mut state, epoch_now_i64, &mut outbound);
            let dt = perf::elapsed_us(start);
            bots_living_world_us = bots_living_world_us.saturating_add(dt);
            bots_us = bots_us.saturating_add(dt);
        }
        #[cfg(feature = "bots")]
        if bots_enabled && !base_due {
            let sim = &mut state.sim;
            let dt = sim.living.between_updates(&self.world_data, &sim.config, &self.store, epoch_now_i64);
            bots_living_world_us = bots_living_world_us.saturating_add(dt);
            bots_us = bots_us.saturating_add(dt);
        }
        if base_due {
            let t_smf = Instant::now();
            let players: Vec<(i64, f64, f64)> = state
                .char_to_conn
                .values()
                .filter_map(|&conn_id| {
                    let session = state.sessions.get(&conn_id)?;
                    let actor = session.actor.as_ref()?;
                    let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                    Some((actor.char_id, f64::from(snap.x), f64::from(snap.y)))
                })
                .collect();
            let was_uninitialized = !state.sim.sieges_initialized;
            siege::ensure_castles_initialized(&mut state.sim, &self.store, epoch_now_i64);
            let castle_ids: Vec<u32> = state.sim.sieges.iter().map(|c| c.id).collect();
            for cid in castle_ids {
                siege::ensure_castle_doors(&mut state, cid);
            }
            let newly_activated =
                siege::tick_base_siege_start_and_missed(&mut state.sim, epoch_now_i64);
            if !newly_activated.is_empty() {
                siege::broadcast_siege_relations_for_clans(
                    &self.store,
                    &mut state,
                    &newly_activated,
                    &[],
                    &mut outbound,
                );
            }
            if was_uninitialized {
                siege::reconcile_boot_battle_owners(&self.store, &mut state, epoch_now_i64);
                let sim = &mut state.sim;
                siege::hydrate_castle_regen_cache(
                    &self.store,
                    &sim.sieges,
                    &mut sim.castle_regen_cache,
                );
                clan_hall::refresh_online_clan_hall_regen_from_cache(&mut state);
            }
            #[cfg(feature = "bots")]
            if !newly_activated.is_empty() && state.sim.config.sieges.bot_sieges {
                // Restore persisted objectives before any commander evaluates
                // completion or retires a saved order on the first frame.
                state.npc_world.siege_runtime.next_tick_ms = 0;
                siege::tick_siege_structures(&self.world_data, &self.store, &mut state, now_ms, &mut outbound);
            }
            state.sim.last_siege_tick_ms = epoch_now_i64;
            siege_us = perf::elapsed_us(t_smf);
            alliance::tick(&self.world_data, &self.store, &mut state, epoch_now_i64, &mut outbound);
            let castle_owners_before: Vec<(u32, Option<i64>)> = state
                .sim
                .sieges
                .iter()
                .map(|c| (c.id, c.owner_clan_id))
                .collect();
            let t_bots = (bots_enabled || collect_timings).then(Instant::now);
            #[cfg(feature = "bots")]
            if bots_enabled {
                bots::buff_service::halls::refresh(&self.world_data, &mut state);
                bots::living_world::deposits::track_trades(&mut state);
            }
            bots::tick_living_world(
                &self.world_data,
                &self.store,
                &mut state.sim,
                epoch_now_i64,
                &players,
                &newly_activated,
            );
            let owner_changes: Vec<(u32, i64, i64)> = state
                .sim
                .sieges
                .iter()
                .filter_map(|c| {
                    let prev = castle_owners_before
                        .iter()
                        .find(|(id, _)| *id == c.id)
                        .and_then(|(_, owner)| *owner);
                    (prev != c.owner_clan_id).then_some((
                        c.id,
                        prev.unwrap_or(0),
                        c.owner_clan_id.unwrap_or(0),
                    ))
                })
                .collect();
            for &(castle_id, prev_owner, new_owner) in &owner_changes {
                siege::on_castle_owner_changed(
                    &self.store,
                    &mut state,
                    castle_id,
                    prev_owner,
                    new_owner,
                    true,
                );
                if prev_owner > 0 && prev_owner != new_owner {
                    items::unequip_castle_regalia_for_castle_loss(
                        &self.world_data,
                        &self.store,
                        &mut state,
                        castle_id,
                        prev_owner,
                        &mut outbound,
                    );
                }
            }
            bots::tick_cold_q348(
                &self.world_data,
                &self.store,
                &mut state,
                epoch_now_i64,
            );
            bots::tick_cold_olympiad(
                &self.world_data,
                &self.store,
                &mut state,
                epoch_now_i64,
                &mut outbound,
            );
            #[cfg(feature = "bots")]
            if bots_enabled {
                bots::living_world::deposits::announce(&self.world_data, &mut state, &mut outbound);
                bots::living_world::delivery::tick(self, &mut state, epoch_now_i64, &mut outbound);
                bots::living_world::finish_abilities(&self.world_data, &self.store, &mut state, epoch_now_i64);
                bots::living_world::ambition::tick(&self.world_data, &self.store, &mut state, epoch_now_i64, &mut outbound);
                bots::siege::tick_with_output(&self.world_data, &self.store, &mut state, epoch_now_i64, &mut outbound);
                bots::tick_raids(&self.world_data, &mut state, epoch_now_i64, &players);
                bots::chatter::tick(&self.world_data, &mut state, &mut outbound);
            }
            if let Some(t0) = t_bots {
                let dt = perf::elapsed_us(t0);
                bots_living_world_us = bots_living_world_us.saturating_add(dt);
                if bots_enabled {
                    bots_us = bots_us.saturating_add(dt);
                }
            }
            let t_smf2 = Instant::now();
            let ending_castles: Vec<u32> = if state.sim.config.sieges.enabled {
                state
                    .sim
                    .sieges
                    .iter()
                    .filter(|c| c.active && epoch_now_i64 >= c.ends_at)
                    .map(|c| c.id)
                    .collect()
            } else {
                Vec::new()
            };
            let ending_clans = collect_ending_siege_clans(
                &state.sim.sieges,
                &state.npc_world.siege_runtime,
                &ending_castles,
                &owner_changes,
            );
            let cleared = siege::finalize_ended_sieges(&mut state.sim, epoch_now_i64);
            if !ending_castles.is_empty() {
                siege::broadcast_siege_relations_for_clans(
                    &self.store,
                    &mut state,
                    &ending_castles,
                    &ending_clans,
                    &mut outbound,
                );
            }
            if !cleared.is_empty() {
                bots::on_sieges_cleared(&mut state.sim.living, &cleared);
                for &castle_id in &cleared {
                    state.npc_world.siege_runtime.former_owners.remove(&castle_id);
                    state.npc_world.siege_runtime.original_owners.remove(&castle_id);
                    state.npc_world.siege_runtime.battle_ends_at.remove(&castle_id);
                }
                if let Ok(mut st) = self.store.lock() {
                    let t_sql = Instant::now();
                    for castle_id in cleared {
                        if let Err(err) =
                            st.save_castle_siege_registrations(i64::from(castle_id), &[])
                        {
                            eprintln!(
                                "l2-server: failed to clear siege registrations for castle {castle_id}: {err}"
                            );
                        }
                        if let Err(err) = st.clear_castle_battle_owners(i64::from(castle_id)) {
                            eprintln!(
                                "l2-server: failed to clear battle owners for castle {castle_id}: {err}"
                            );
                        }
                    }
                    sqlite_writes_us = sqlite_writes_us.saturating_add(perf::elapsed_us(t_sql));
                }
            }
            siege_us = siege_us.saturating_add(perf::elapsed_us(t_smf2));
            let t_manor = Instant::now();
            manor::tick_manor(&self.world_data, &self.store, &mut state, epoch_now_i64);
            manor_us = perf::elapsed_us(t_manor);
            let t_bots = (bots_enabled || collect_timings).then(Instant::now);
            bots_changed = bots::sync_visible_bots(
                &self.world_data,
                &self.store,
                &mut state,
                epoch_now_i64.max(0) as u64,
                self.opts.aoi_radius,
                &mut outbound,
            );
            if let Some(t0) = t_bots {
                let dt = perf::elapsed_us(t0);
                bots_sync_visible_us = dt;
                if bots_enabled {
                    bots_us = bots_us.saturating_add(dt);
                }
            }
            let t_smf3 = Instant::now();
            seven_signs::tick_festival_rounds(
                &self.world_data,
                &self.store,
                &mut state,
                self.opts.aoi_radius,
                self.opts.show_monster_level,
                &mut outbound,
            );
            festival_us = perf::elapsed_us(t_smf3);
        }
        if let Some(observer) = state.sim.config.observer.as_ref() {
            if observer.should_publish() {
                let t_obs = Instant::now();
                if let Some(live) = observer_bridge::try_build_live(
                    &state,
                    &self.world_data,
                    epoch_now_i64 as u64,
                    &self.store,
                ) {
                    // Record before `set_live` wakes waiting HTTP handlers so
                    // `/observer/api/perf` observes this publish without racing
                    // later tick work (e.g. SQLite WAL checkpoints).
                    let us = perf::elapsed_us(t_obs);
                    self.perf.record_observer_us(us);
                    observer.set_live(live);
                    observer_us = Some(us);
                } else {
                    #[cfg(feature = "bots")]
                    { state.sim.living.work.observer_deferrals += 1; }
                }
            }
        }
        if let Some(status_path) = state.sim.config.status_file.clone() {
            if epoch_now_i64.saturating_sub(state.sim.last_status_write_ms) >= 2_000 {
                state.sim.last_status_write_ms = epoch_now_i64;
                let bots = bots::bot_count(&state.sim.living);
                let players = state.char_to_conn.len();
                let capacity = if cfg!(feature = "bots") && state.sim.config.bot_population.enabled {
                    state.sim.config.bot_population.max_playing_population.max(0) as usize
                } else {
                    0
                };
                write_launcher_status_file(
                    &status_path,
                    bots,
                    players,
                    capacity,
                    epoch_now_i64 as u64,
                );
            }
        }

        let t_aoi = Instant::now();
        if any_moved || bots_changed {
            refresh_all_aoi(
                &mut state,
                self.opts.aoi_radius,
                self.opts.show_monster_level,
                &mut outbound,
            );
        }
        let aoi_refresh_us = perf::elapsed_us(t_aoi);

        let t_css = Instant::now();
        clan_hall::tick_zaken_door(&mut state, epoch_now_i64, &mut outbound);
        if clan_hall::tick_clan_halls(&self.world_data, &self.store, &mut state, epoch_now_i64) {
            clan::tick_clans(
                &self.world_data,
                &self.store,
                &mut state,
                epoch_now_i64,
                &mut outbound,
            );
        }
        #[cfg(feature = "bots")]
        clan::tick_autonomous_war(&self.store, &mut state, epoch_now_i64, &mut outbound);
        siege::tick_siege_structures(&self.world_data, &self.store, &mut state, now_ms, &mut outbound);
        geodata::tick_garden_of_eva_doors(&mut state, now_ms, &mut outbound);
        let clan_siege_structs_us = perf::elapsed_us(t_css);
        if self.opts.checkpoint_interval_ms > 0 {
            let interval = self.opts.checkpoint_interval_ms;
            if now_ms.saturating_sub(state.last_checkpoint_ms) >= interval {
                let t_sql = Instant::now();
                match wal_worker::try_periodic(
                    &self.store,
                    state.sim.wal_worker.as_mut(),
                    Duration::from_millis(interval),
                ) {
                    Ok(false) => {} // A writer owns the store. Retry on the next tick.
                    Ok(true) => state.last_checkpoint_ms = now_ms,
                    Err(err) => {
                        eprintln!("l2-server: periodic checkpoint failed: {err}");
                        state.last_checkpoint_ms = now_ms;
                    }
                }
                sqlite_writes_us = sqlite_writes_us.saturating_add(perf::elapsed_us(t_sql));
            }
        }

        #[cfg(feature = "bots")]
        let bot_frame = bot_begin.map(|begin| state.sim.living.work.finish_frame(
            begin,epoch_now_i64,bots_us,bots_combat_us,bots_sync_visible_us,
        ));
        let timing_counts = if collect_timings {
            let (bots_total, hot_bots, tracked_bots, geo_regions_loaded) =
                bots::bench_counts(&state.sim.living);
            Some((
                bots_total,
                hot_bots,
                tracked_bots,
                geo_regions_loaded,
                state.char_to_conn.len(),
                state.npc_world.npcs.len(),
            ))
        } else {
            None
        };
        self.dispatch_outbound(outbound);
        drop(state);

        let total_us = perf::elapsed_us(t_tick);
        self.perf.record_combat_skills_effects_us(combat_skills_effects_us);
        self.perf.record_npc_day_night_spawns_us(npc_day_night_spawns_us);
        self.perf.record_npc_lifecycle_us(npc_lifecycle_us);
        self.perf.record_npc_wander_us(npc_wander_us);
        if bots_enabled {
            self.perf.record_bots_us(bots_us);
        }
        let phases = [
            ("world_movement", hot_world_us),
            ("environment", env_and_pickups_us),
            ("world_misc", world_misc_us),
            ("siege", siege_us),
            ("manor", manor_us),
            ("festival", festival_us),
            ("aoi", aoi_refresh_us),
            ("clans_and_siege", clan_siege_structs_us),
            ("combat_skills_effects", combat_skills_effects_us),
            ("npc_day_night_spawns", npc_day_night_spawns_us),
            ("npc_lifecycle", npc_lifecycle_us),
            ("npc_wander", npc_wander_us),
            ("sqlite_writes", sqlite_writes_us),
            ("bots", if bots_enabled { bots_us } else { 0 }),
            ("observer", observer_us.unwrap_or(0)),
        ];
        #[cfg(feature = "bots")]
        let detail = bot_frame.as_ref().map(|f| f as &dyn std::fmt::Display);
        #[cfg(not(feature = "bots"))]
        let detail = None;
        self.perf.record_tick_total(total_us, &phases, detail);
        timing_counts.map(|(bots_total, hot_bots, tracked_bots, geo_regions_loaded, players_online, npc_count)| {
            TickPhaseTimings {
                total_us,
                hot_world_us,
                env_and_pickups_us,
                combat_skills_effects_us,
                bots_combat_us,
                world_misc_us,
                npc_day_night_spawns_us,
                npc_lifecycle_us,
                npc_wander_us,
                bots_living_world_us,
                bots_sync_visible_us,
                siege_manor_festival_us: siege_us + manor_us + festival_us,
                aoi_refresh_us,
                clan_siege_structs_us,
                sqlite_writes_us,
                was_base_due: base_due,
                bots_total,
                hot_bots,
                tracked_bots,
                geo_regions_loaded,
                players_online,
                npc_count,
            }
        })
    }
}

/// Async TCP + 32 Hz simulation Lineage 2 Chronicle 4 GameServer.
pub struct GameServer {
    runtime: Arc<GameRuntime>,
    local_port: u16,
    tick_thread: Option<JoinHandle<()>>,
    admin_watcher: Option<admin::AdminAssetWatcher>,
}

impl GameServer {
    /// Starts listening for L2 C4 GameServer connections on `opts.hostname:opts.port`
    /// and spawns the simulation tick thread.
    pub fn start(
        opts: GameServerOptions,
        world_data: Arc<LoadedWorldData>,
        store: Arc<Mutex<WorldStore>>,
        admissions: SessionAdmissionBook,
    ) -> io::Result<Self> {
        Self::start_with_sim(
            opts,
            world_data,
            store,
            admissions,
            SimulationConfig::default(),
        )
    }

    /// Starts the game server with an explicit living-world simulation configuration.
    pub fn start_with_sim(
        opts: GameServerOptions,
        world_data: Arc<LoadedWorldData>,
        store: Arc<Mutex<WorldStore>>,
        admissions: SessionAdmissionBook,
        sim_config: SimulationConfig,
    ) -> io::Result<Self> {
        Self::start_with_sim_inner(opts, world_data, store, admissions, sim_config, true)
    }

    /// Starts the game server bound to TCP without spawning the background tick
    /// thread, enabling deterministic zero-sleep tick benchmarking via
    /// [`GameServer::step_tick_manual`].
    pub fn start_manual_with_sim(
        opts: GameServerOptions,
        world_data: Arc<LoadedWorldData>,
        store: Arc<Mutex<WorldStore>>,
        admissions: SessionAdmissionBook,
        sim_config: SimulationConfig,
    ) -> io::Result<Self> {
        Self::start_with_sim_inner(opts, world_data, store, admissions, sim_config, false)
    }

    fn start_with_sim_inner(
        opts: GameServerOptions,
        world_data: Arc<LoadedWorldData>,
        store: Arc<Mutex<WorldStore>>,
        admissions: SessionAdmissionBook,
        sim_config: SimulationConfig,
        spawn_tick_thread: bool,
    ) -> io::Result<Self> {
        let cell_size = DEFAULT_SPATIAL_CELL_SIZE;
        let mut hot_world = HotWorldEngine::new(cell_size)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
        let mut aoi_grid = SpatialGrid2D::new(cell_size)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;

        let tick_hz = opts.tick_hz.max(1);
        let aoi_radius = if opts.aoi_radius.is_finite() && opts.aoi_radius >= 0.0 {
            opts.aoi_radius
        } else {
            DEFAULT_AOI_RADIUS
        };

        let mut normalized_opts = opts;
        normalized_opts.tick_hz = tick_hz;
        normalized_opts.aoi_radius = aoi_radius;

        // Bounded world time acceleration (1.0x default / off): accelerated living-world
        // runs advance the simulation/observer epoch clock while the hot-world tick cadence
        // stays at real time.
        let wall_clock = WallClock::with_scale(sim_config.world_time_scale);
        let start_ms = wall_clock.now_ms();
        let mut npc_world = NpcWorld::new(start_ms ^ 0x517c_c1b7_2722_0a95);
        npc_world.show_monster_level = normalized_opts.show_monster_level;
        npc_world.aoi_radius = normalized_opts.aoi_radius;
        npc_world.raid_minion_respawn_sec = sim_config.general.raid_minion_respawn_sec.max(1);
        let boot_epoch_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
            .saturating_add(sim_config.general.epoch_offset_ms);
        let mut restored_bosses = Vec::new();
        if let Ok(st) = store.lock() {
            if let Ok(dead_bosses) = st.load_raid_boss_respawns() {
                for (boss_id, respawn_at_ms) in dead_bosses {
                    if respawn_at_ms > boot_epoch_ms {
                        let bp = world_data
                            .npc_templates
                            .get(&boss_id)
                            .and_then(|tmpl| {
                                world_data
                                    .npc_spawns
                                    .iter()
                                    .find_map(|area| {
                                        area.spawns
                                            .iter()
                                            .find(|sd| sd.self_id == boss_id)
                                            .map(|sd| (area, sd))
                                    })
                                    .map(|(area, sd)| {
                                        let fixed = if boss_id == 12169 && !sd.coords.is_empty() {
                                            let idx = l2_world_data::spawn::orfen_spawn_coord_index(
                                                npc_world.rng.next_f64(),
                                            );
                                            sd.coords.get(idx).or_else(|| sd.coords.first()).copied()
                                        } else {
                                            sd.coords.first().copied()
                                        };
                                        let (clan_name, help_radius) = world_data
                                            .npc_clans
                                            .get(&boss_id)
                                            .map(|c| (Arc::from(c.clan_name.as_str()), c.help_radius))
                                            .unwrap_or_else(|| (Arc::from(""), 0.0));
                                        let has_spoils = world_data
                                            .static_world
                                            .get_reward(boss_id)
                                            .is_some_and(|r| {
                                                r.spoils.iter().any(|g| !g.items.is_empty())
                                            });
                                        Arc::new(npc_world::SpawnBlueprint {
                                            template: Arc::clone(tmpl),
                                            fixed_coord: fixed,
                                            bounds: Arc::from(area.bounds.as_slice()),
                                            respawn_sec: sd.respawn_sec,
                                            bias_sec: sd.bias_sec,
                                            period: sd.period,
                                            aggro_radius: world_data
                                                .npc_aggro_ranges
                                                .get(&boss_id)
                                                .copied()
                                                .unwrap_or(npc_world::DEFAULT_HOSTILE_AGGRO_RANGE),
                                            clan_name,
                                            help_radius,
                                            has_spoils,
                                        })
                                    })
                            });
                        if let Some(bp) = bp {
                            npc_world.suppressed_boss_spawns.insert(boss_id);
                            restored_bosses.push((bp, respawn_at_ms));
                        } else if let Err(err) = st.delete_raid_boss_respawn(boss_id) {
                            eprintln!("l2-server: failed to prune orphan raid_boss_state for {boss_id}: {err}");
                        }
                    } else if let Err(err) = st.delete_raid_boss_respawn(boss_id) {
                        eprintln!("l2-server: failed to clear expired raid_boss_state for {boss_id}: {err}");
                    }
                }
            }
        }
        let bots_enabled = cfg!(feature = "bots") && sim_config.bot_population.enabled;
        let perf = Arc::new(PerfCollector::new(tick_hz));
        if let Ok(mut st) = store.lock() {
            st.set_perf_collector(Arc::clone(&perf));
        }
        let observer_to_attach = sim_config.observer.clone();
        if let Some(observer) = observer_to_attach.as_ref() {
            observer.set_perf_collector(Arc::clone(&perf), bots_enabled, tick_hz);
        }
        let admin_data_dir = sim_config.data_dir.clone();
        admin::refresh_admin_assets_from_disk(&admin_data_dir);
        let geodata_dir = sim_config.geodata_dir.clone();
        let mut geodata = geodata::NativeGeodata::new(geodata_dir);
        geodata.set_perf_collector(Arc::clone(&perf));

        let mut npc_count = spawn_initial_npcs_with_geodata(
            &world_data,
            &mut npc_world,
            &mut hot_world,
            &mut aoi_grid,
            Some(&mut geodata),
        );
        if sim_config.seven_signs.enabled {
            npc_count += spawn_extra_npc_areas_with_geodata(
                &world_data.seven_signs_npcs,
                &world_data,
                &mut npc_world,
                &mut hot_world,
                &mut aoi_grid,
                Some(&mut geodata),
            );
        }
        if !world_data.manor_npcs.is_empty() {
            npc_count += spawn_extra_npc_areas_with_geodata(
                &world_data.manor_npcs,
                &world_data,
                &mut npc_world,
                &mut hot_world,
                &mut aoi_grid,
                Some(&mut geodata),
            );
        }
        if !world_data.grand_boss_ambient_spawns.is_empty() {
            npc_count += spawn_extra_npc_areas_with_geodata(
                &world_data.grand_boss_ambient_spawns,
                &world_data,
                &mut npc_world,
                &mut hot_world,
                &mut aoi_grid,
                Some(&mut geodata),
            );
        }
        if !world_data.sepulcher_spawns.is_empty() {
            npc_count += sepulchers::spawn_static_sepulcher_npcs(
                &world_data,
                &mut npc_world,
                &mut hot_world,
                &mut aoi_grid,
            );
        }
        if npc_count > 0 || !world_data.npc_templates.is_empty() {
            eprintln!(
                "l2-server: spawned {} NPCs ({} shared templates)",
                npc_count,
                world_data.npc_templates.len()
            );
        }

        effects::set_configured_effect_slot_limits(sim_config.effect_slot_limits);
        let mut sim = WorldSim::new(sim_config, wall_clock.now_ms());
        // WorldSim anchors the virtual clock after NPC loading. Convert the
        // persisted epoch only once that origin is known, especially at 100x.
        for (bp, at) in restored_bosses {
            let due = at.saturating_sub(sim.epoch_origin_ms).max(0) as u64;
            npc_world.schedule_respawn_at(bp, due);
        }
        #[cfg(feature = "bots")]
        if bots_enabled {
            sim.inference = bots::inference::start(&world_data, sim.config.bot_population.inference.as_ref());
        }
        if let Ok(mut st) = store.lock() {
            if bots_enabled {
                sim.inventory_reader = st.inventory_reader();
            }
            if normalized_opts.checkpoint_interval_ms > 0 {
                sim.wal_worker = wal_worker::WalWorker::start(st.db_path(), Arc::clone(&perf), bots_enabled);
                if bots_enabled && sim.wal_worker.is_some()
                    && let Err(err) = st.set_background_checkpoint_limit()
                {
                    eprintln!("l2-server: keeping default automatic checkpoints: {err}");
                }
            }
        }
        bots::set_geodata_shared(
            &mut sim.living,
            geodata.shared_cache(),
            geodata.shared_barriers(),
        );
        let boot_epoch_ms = sim
            .epoch_origin_ms
            .saturating_add(wall_clock.now_ms() as i64);
        siege::hydrate_castle_ownership_into_runtime(
            &store,
            &mut npc_world.siege_runtime,
            boot_epoch_ms,
        );
        siege::hydrate_castle_doors(
            sim.config.sieges.door_hp_scale,
            &mut aoi_grid,
            &mut npc_world.siege_runtime,
            &mut geodata,
        );
        siege::apply_persisted_door_upgrades(
            &store,
            sim.config.sieges.door_hp_scale,
            &mut npc_world.siege_runtime,
        );
        siege::hydrate_missing_castle_heralds(
            &world_data,
            &mut npc_world,
            &mut hot_world,
            &mut aoi_grid,
        );
        clan_hall::hydrate_clan_hall_doors(&world_data, &store, &mut npc_world, &mut geodata);
        geodata::hydrate_garden_of_eva_doors(&world_data, &mut npc_world, &mut geodata, wall_clock.now_ms());
        if let Ok(st) = store.lock() {
            match st.fetch_all_clan_wars() {
                Ok(wars) => {
                    sim.player_clan_wars = wars.into_iter().collect();
                }
                Err(err) => {
                    eprintln!("l2-server: warning: failed to hydrate clan_wars: {err}");
                }
            }
        }
        clan_hall::hydrate_clan_hall_regen_zones(
            &world_data,
            &store,
            &mut sim.clan_hall_regen_zones,
        );
        // Restore before binding TCP. No client can observe a partly
        // rehydrated actor or queue behind the initial SQLite scan.
        #[cfg(feature = "bots")]
        if bots_enabled {
            let epoch = sim.epoch_origin_ms.saturating_add(wall_clock.now_ms() as i64);
            sim.living.initialize(&world_data, &sim.config, &store, epoch);
        }
        // Load the current festival cycle before the first population
        // checkpoint can hold the writer while the game loop waits for it.
        // The normal tick still handles retries and cycle transitions.
        if sim.config.seven_signs.enabled {
            let now = sim.epoch_origin_ms.saturating_add(wall_clock.now_ms() as i64);
            sim.seven_signs.hydrate_from_store(&store);
            sim.seven_signs.initialize_and_persist(&sim.config.seven_signs, now, &store);
        }
        let runtime = Arc::new(GameRuntime {
            opts: normalized_opts.clone(),
            world_data,
            store,
            admissions,
            state: Mutex::new(WorldState {
                sessions: HashMap::new(),
                char_to_conn: HashMap::new(),
                hot_world,
                aoi_grid,
                npc_world,
                ground_items: GroundItemWorld::new(),
                geodata,
                arena_duel: None,
                clock: MultiRateClock::new(start_ms),
                wall_clock,
                tick_count: 0,
                sim,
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
            }),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf,
        });

        let sink_rt = Arc::clone(&runtime);
        let sink = Arc::new(move |ev: NetEvent| {
            sink_rt.handle_event(ev);
        });

        // Hold `tcp` mutex across `bind` so early events see the initialized handle.
        let mut tcp_guard = runtime
            .tcp
            .lock()
            .map_err(|_| io::Error::other("game server tcp slot lock poisoned"))?;
        let handle = TcpServerHandle::bind(&normalized_opts.hostname, normalized_opts.port, sink)?;
        let local_port = handle.local_port();
        *tcp_guard = Some(handle);
        drop(tcp_guard);

        let tick_rt = Arc::clone(&runtime);
        let dt_sec = if tick_hz == BASE_HZ {
            BASE_DT_SEC
        } else {
            1.0f32 / (tick_hz as f32)
        };
        let tick_interval = Duration::from_nanos(1_000_000_000u64 / u64::from(tick_hz));

        let tick_thread = if spawn_tick_thread {
            Some(match thread::Builder::new()
                .name("l2-game-tick".to_string())
                .spawn(move || {
                let mut next_tick = Instant::now() + tick_interval;
                let (lock, cvar) = &tick_rt.tick_stop;
                loop {
                    let wait = next_tick.saturating_duration_since(Instant::now());
                    if !wait.is_zero() {
                        if let Ok(guard) = lock.lock() {
                            if *guard {
                                break;
                            }
                            let (guard, _) = match cvar.wait_timeout(guard, wait) {
                                Ok(pair) => pair,
                                Err(_) => break,
                            };
                            if *guard {
                                break;
                            }
                        } else {
                            break;
                        }
                    } else if let Ok(guard) = lock.lock() {
                        if *guard {
                            break;
                        }
                    } else {
                        break;
                    }

                    tick_rt.tick_step(dt_sec);

                    let now = Instant::now();
                    next_tick += tick_interval;
                    if now.saturating_duration_since(next_tick) > tick_interval * 4 {
                        next_tick = now + tick_interval;
                    }
                }
            }) {
            Ok(jh) => jh,
            Err(err) => {
                // Close and drop TcpServerHandle outside `state`/`tcp` locks to break the Arc cycle.
                let handle = runtime.tcp.lock().ok().and_then(|mut g| g.take());
                if let Some(mut h) = handle {
                    h.close();
                }
                return Err(err);
            }
        })
        } else {
            None
        };

        let admin_watcher = if spawn_tick_thread {
            match admin::AdminAssetWatcher::spawn(admin_data_dir.clone()) {
                Ok(w) => {
                    // Close the startup race between initial asset load and OS watch registration.
                    admin::refresh_admin_assets_from_disk(&admin_data_dir);
                    Some(w)
                }
                Err(err) => {
                    eprintln!("l2-server: failed to spawn admin file watcher: {err}; use admin-reload");
                    None
                }
            }
        } else {
            None
        };

        // Attach only after TCP bind and tick-thread spawn have both succeeded
        // so early error returns never leave `publisher_attached` stuck `true`.
        if let Some(observer) = observer_to_attach.as_ref() {
            observer.attach_publisher();
        }

        Ok(Self {
            runtime,
            local_port,
            tick_thread,
            admin_watcher,
        })
    }

    /// Returns the bound TCP port (resolving OS-assigned ephemeral port when `port == 0`).
    pub fn local_port(&self) -> u16 {
        self.local_port
    }

    /// Executes a single deterministic simulation tick at `virtual_now_ms` and
    /// returns per-subsystem microsecond timings (for manual benchmark harnesses).
    pub fn step_tick_manual(&self, dt_sec: f32, virtual_now_ms: u64) -> Option<TickPhaseTimings> {
        if let Ok(mut state) = self.runtime.state.lock() {
            state.sim.manual_now_ms = Some(virtual_now_ms);
        }
        self.runtime.tick_step_inner(dt_sec, true)
    }

    /// Teleports online `InWorld` sessions to `coords` using the standard
    /// [`teleport::teleport_to`] path (for manual benchmark placement).
    pub fn bench_spread_players_to_coords(&self, coords: &[(i32, i32, i32)]) -> usize {
        let mut outbound = Vec::new();
        let moved = {
            let Ok(mut state) = self.runtime.state.lock() else {
                return 0;
            };
            let mut conns: Vec<u64> = state.char_to_conn.values().copied().collect();
            conns.sort_unstable();
            let mut count = 0usize;
            for (conn_id, &(x, y, z)) in conns.into_iter().zip(coords.iter()) {
                if teleport::teleport_to(
                    &self.runtime,
                    &mut state,
                    conn_id,
                    x,
                    y,
                    z,
                    0,
                    true,
                    &mut outbound,
                ) {
                    count += 1;
                }
            }
            count
        };
        self.runtime.dispatch_outbound(outbound);
        moved
    }

    /// Starts short in-place movement legs on all online `InWorld` sessions so
    /// benchmark ticks exercise `step_movement`, `aoi_grid`, and `refresh_all_aoi`.
    pub fn bench_nudge_players(&self, dx: f32, dy: f32) {
        let Ok(mut state) = self.runtime.state.lock() else {
            return;
        };
        let ids: Vec<u32> = state.char_to_conn.keys().filter_map(|&id| u32::try_from(id).ok()).collect();
        for id in ids {
            if let Some(snap) = state.hot_world.get_entity(id) {
                let _ = state.hot_world.set_destination(
                    id,
                    snap.x + dx,
                    snap.y + dy,
                    snap.z,
                    140.0,
                );
            }
        }
    }

    /// Returns a shared handle to the runtime performance collector.
    pub fn perf_collector(&self) -> SharedPerfCollector {
        Arc::clone(&self.runtime.perf)
    }

    /// Returns a snapshot of current tick, player, connection, and hot-entity counters.
    pub fn stats(&self) -> GameServerStats {
        if let Ok(guard) = self.runtime.state.lock() {
            GameServerStats {
                tick_count: guard.tick_count,
                online_players: guard.char_to_conn.len(),
                connections: guard.sessions.len(),
                hot_entities: guard.hot_world.len(),
            }
        } else {
            GameServerStats::default()
        }
    }

    /// Stops the simulation tick loop, closes all TCP connections, and flushes live positions.
    pub fn close(&mut self) {
        if let Some(mut watcher) = self.admin_watcher.take() {
            watcher.stop();
        }
        if let Ok(mut stop) = self.runtime.tick_stop.0.lock() {
            *stop = true;
            self.runtime.tick_stop.1.notify_all();
        }
        if let Some(jh) = self.tick_thread.take() {
            let _ = jh.join();
        }
        if let Ok(state) = self.runtime.state.lock() {
            if let Some(observer) = state.sim.config.observer.as_ref() {
                observer.detach_publisher();
            }
        }

        // Take and drop `tcp` lock BEFORE calling `TcpServerHandle::close()` so Tokio
        // shutdown callbacks never deadlock against `self.runtime.tcp`.
        let handle = self.runtime.tcp.lock().ok().and_then(|mut g| g.take());
        if let Some(mut h) = handle {
            h.close();
        }

        if let Ok(mut state) = self.runtime.state.lock() {
            if state.closing { return; }
            state.closing = true;
            state.sim.wal_worker.take();
            let conn_ids: Vec<u64> = state.sessions.keys().copied().collect();
            let mut discarded = Vec::new();
            for conn_id in conn_ids {
                despawn_session_actor(&mut state, &self.runtime.store, conn_id, &mut discarded);
            }
            state.sessions.clear();
            state.char_to_conn.clear();
            #[cfg(feature = "bots")]
            siege::field_state::checkpoint(&mut state, &self.runtime.store, true);
            state.npc_world.clear();
            state.ground_items.clear();
            state.hot_world.clear();
            state.aoi_grid.clear();
            #[cfg(feature = "bots")]
            {
                let now_ms = state.epoch_now_ms();
                state.sim.living.save_on_close(&self.runtime.world_data, &self.runtime.store, now_ms);
            }
            bots::clear_visibility(&mut state.sim.living);
            state.last_committed_pos.clear();
        }
    }
}

impl Drop for GameServer {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod request_wiring_tests;

/// Collects every positive clan ID whose siege-relation view must be refreshed when
/// `ending_castles` conclude on a tick, including current owners, registered attackers,
/// owners displaced on the same tick via `owner_changes`, and battle-scoped former/original
/// owners before cleanup removes them.
fn collect_ending_siege_clans(
    sieges: &[siege::CastleState],
    siege_runtime: &siege::SiegeRuntimeState,
    ending_castles: &[u32],
    owner_changes: &[(u32, i64, i64)],
) -> Vec<i64> {
    if ending_castles.is_empty() {
        return Vec::new();
    }
    let mut clans: Vec<i64> = sieges
        .iter()
        .filter(|c| ending_castles.contains(&c.id))
        .flat_map(|c| {
            c.owner_clan_id
                .into_iter()
                .filter(|&id| id > 0)
                .chain(c.registrations.iter().map(|&(id, _)| id).filter(|&id| id > 0))
        })
        .collect();
    for &(castle_id, prev_owner, _) in owner_changes {
        if prev_owner > 0 && ending_castles.contains(&castle_id) {
            clans.push(prev_owner);
        }
    }
    for &castle_id in ending_castles {
        if let Some(former) = siege_runtime.former_owners.get(&castle_id) {
            clans.extend(former.iter().copied().filter(|&id| id > 0));
        }
        if let Some(orig) = siege_runtime
            .original_owners
            .get(&castle_id)
            .copied()
            .filter(|&id| id > 0)
        {
            clans.push(orig);
        }
    }
    clans.sort_unstable();
    clans.dedup();
    clans
}

#[cfg(test)]
mod combat_skills_tests;

#[cfg(test)]
mod stats_regression_tests;

#[cfg(test)]
mod npc_dialog_oracle_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use l2_c4_protocol::wire::{PacketReader, PacketWriter};
    use l2_c4_protocol::social_responses::encode_skills_list;

    use crate::persistence::ItemRecord;

    pub(super) struct TempDirGuard {
        pub(super) path: PathBuf,
    }

    impl TempDirGuard {
        pub(super) fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            // A clock tick is shared between parallel tests on Windows.
            // Never delete another fixture's live SQLite directory.
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2_server_game_{tag}_{}_{nanos}_{seq}",
                std::process::id()
            ));
            std::fs::create_dir(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    pub(super) struct RawClient {
        stream: TcpStream,
        cipher: C4XorCipher,
    }

    impl RawClient {
        pub(super) fn connect(port: u16, xor_key: [u8; 8]) -> Self {
            let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream.set_nodelay(true).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            Self {
                stream,
                cipher: C4XorCipher::new(xor_key),
            }
        }

        pub(super) fn send_packet(&mut self, mut body: Vec<u8>) {
            if self.cipher.is_enabled() {
                self.cipher.encrypt_in_place(&mut body);
            }
            let framed = frame_packet(&body).unwrap();
            self.stream.write_all(&framed).unwrap();
        }

        pub(super) fn recv_packet(&mut self) -> Vec<u8> {
            let mut len_buf = [0u8; 2];
            self.stream.read_exact(&mut len_buf).unwrap();
            let total = u16::from_le_bytes(len_buf) as usize;
            assert!(total >= 2);
            let mut body = vec![0u8; total - 2];
            self.stream.read_exact(&mut body).unwrap();
            if self.cipher.is_enabled() {
                self.cipher.decrypt_in_place(&mut body);
            }
            body
        }

        /// Reads one packet if one arrives within `timeout`; returns `None` when the
        /// connection stays quiet (used for negative controls that assert silence).
        pub(super) fn try_recv_packet(&mut self, timeout: Duration) -> Option<Vec<u8>> {
            self.stream.set_read_timeout(Some(timeout)).unwrap();
            let mut len_buf = [0u8; 2];
            if self.stream.read_exact(&mut len_buf).is_err() {
                self.stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                return None;
            }
            let total = u16::from_le_bytes(len_buf) as usize;
            assert!(total >= 2);
            let mut body = vec![0u8; total - 2];
            self.stream.read_exact(&mut body).unwrap();
            if self.cipher.is_enabled() {
                self.cipher.decrypt_in_place(&mut body);
            }
            self.stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            Some(body)
        }

        pub(super) fn set_read_timeout(&self, timeout: Duration) {
            self.stream.set_read_timeout(Some(timeout)).unwrap();
        }

        fn enable_cipher(&mut self) {
            self.cipher.enable();
        }

        pub(super) fn recv_until_opcode(&mut self, target_opcode: u8) -> Vec<u8> {
            for _ in 0..256 {
                let pkt = self.recv_packet();
                if pkt.first().copied() == Some(target_opcode) {
                    return pkt;
                }
            }
            panic!("did not receive opcode 0x{target_opcode:02x}");
        }
    }

    pub(super) fn send_protocol_version(client: &mut RawClient, protocol: i32) {
        let mut w = PacketWriter::new(0x00);
        w.write_d(protocol);
        client.send_packet(w.finish(false));
    }

    pub(super) fn send_auth_login(client: &mut RawClient, account: &str, key1: i32, key2: i32) {
        let mut w = PacketWriter::new(0x08);
        w.write_s(account)
            .write_d(key2)
            .write_d(key1)
            .write_d(key1)
            .write_d(key2)
            .write_d(0);
        client.send_packet(w.finish(false));
    }

    pub(super) fn send_create_char(client: &mut RawClient, name: &str, race: i32, sex: i32, class_id: i32) {
        let mut w = PacketWriter::new(0x0b);
        w.write_s(name)
            .write_d(race)
            .write_d(sex)
            .write_d(class_id)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0);
        client.send_packet(w.finish(false));
    }

    pub(super) fn send_char_selected(client: &mut RawClient, slot: i32) {
        let mut w = PacketWriter::new(0x0d);
        w.write_d(slot);
        client.send_packet(w.finish(false));
    }

    pub(super) fn send_enter_world(client: &mut RawClient) {
        let w = PacketWriter::new(0x03);
        client.send_packet(w.finish(false));
    }

    fn send_move_to_location(
        client: &mut RawClient,
        dst_x: i32,
        dst_y: i32,
        dst_z: i32,
        src_x: i32,
        src_y: i32,
        src_z: i32,
    ) {
        let mut w = PacketWriter::new(0x01);
        w.write_d(dst_x)
            .write_d(dst_y)
            .write_d(dst_z)
            .write_d(src_x)
            .write_d(src_y)
            .write_d(src_z)
            .write_d(1);
        client.send_packet(w.finish(false));
    }

    fn send_speak(client: &mut RawClient, text: &str, kind: i32, target: Option<&str>) {
        let mut w = PacketWriter::new(0x38);
        w.write_s(text).write_d(kind);
        if kind == CHAT_TELL {
            w.write_s(target.unwrap_or(""));
        }
        client.send_packet(w.finish(false));
    }

    pub(super) fn send_action(client: &mut RawClient, target_id: i32, x: i32, y: i32, z: i32) {
        let mut w = PacketWriter::new(0x04);
        w.write_d(target_id)
            .write_d(x)
            .write_d(y)
            .write_d(z)
            .write_c(0);
        client.send_packet(w.finish(false));
    }

    pub(super) fn send_logout(client: &mut RawClient) {
        let w = PacketWriter::new(0x09);
        client.send_packet(w.finish(false));
    }

    #[test]
    fn paperdoll_and_entity_packet_builders_match_c4_wire_layouts() {
        let items = vec![
            ItemRecord {
                id: 4_000_001,
                self_id: 2369,
                name: "Squire's Sword".to_string(),
                amount: 1,
                enchant: 5,
                equipped: true,
                slot: 7,
                class1: 0,
                class2: 0,
            },
            ItemRecord {
                id: 4_000_002,
                self_id: 1146,
                name: "Squire's Shirt".to_string(),
                amount: 1,
                enchant: 0,
                equipped: true,
                slot: 10,
                class1: 1,
                class2: 1,
            },
            ItemRecord {
                id: 4_000_003,
                self_id: 57,
                name: "Adena".to_string(),
                amount: 500,
                enchant: 0,
                equipped: false,
                slot: 0,
                class1: 4,
                class2: 4,
            },
        ];

        let paperdoll = build_paperdoll(&items);
        assert_eq!(paperdoll[7].id, 4_000_001);
        assert_eq!(paperdoll[7].self_id, 2369);
        assert_eq!(paperdoll[10].self_id, 1146);
        assert_eq!(weapon_enchant_effect(&paperdoll), 5);

        let two_hand_and_shield = vec![
            ItemRecord {
                id: 4_000_010,
                self_id: 2368,
                name: "Training Gloves".to_string(),
                amount: 1,
                enchant: 0,
                equipped: true,
                slot: 14,
                class1: 0,
                class2: 0,
            },
            ItemRecord {
                id: 4_000_011,
                self_id: 20,
                name: "Buckler".to_string(),
                amount: 1,
                enchant: 0,
                equipped: true,
                slot: 8,
                class1: 1,
                class2: 1,
            },
        ];
        let pd2 = build_paperdoll(&two_hand_and_shield);
        assert_eq!(pd2[14].self_id, 2368);
        assert_eq!(pd2[8].id, 0, "two-hand weapon suppresses shield slot");

        let world_data = LoadedWorldData::minimal_builtin();
        let ch = CharacterRecord {
            id: 2_000_001,
            username: "headless_1".to_string(),
            name: "TestHero".to_string(),
            title: "".to_string(),
            class_id: 0,
            race: 0,
            sex: 0,
            face: 1,
            hair: 2,
            hair_color: 1,
            level: 1,
            exp: 0,
            sp: 0,
            hp: 126.4,
            max_hp: 126.4,
            mp: 38.4,
            max_mp: 38.4,
            cp: 50.56,
            max_cp: 50.56,
            loc_x: -72662,
            loc_y: 258431,
            loc_z: -3104,
            head: 0,
            pvp: 0,
            pk: 0,
            karma: 0,
            eval_score: 0,
            rec_remain: 0,
            clan_id: 0,
            clan_privileges: 0,
            clan_crest_id: 0,
            clan_large_crest_id: 0,
            clan_ally_id: 0,
            clan_ally_crest_id: 0,
            clan_leader_id: 0,
            clan_join_expiry_time: 0,
            clan_create_expiry_time: 0,
            items,
            passive_skills: Vec::new(),
        };

        let (ui_pkt, view) = build_user_info_and_view(&ch, &world_data, 0);
        let mut ur = PacketReader::new(&ui_pkt);
        assert_eq!(ur.opcode(), Some(0x04));
        assert_eq!(ur.read_d().unwrap(), -72662);
        assert_eq!(ur.read_d().unwrap(), 258431);
        assert_eq!(ur.read_d().unwrap(), -3104);
        assert_eq!(ur.read_d().unwrap(), 0);
        assert_eq!(ur.read_d().unwrap(), 2_000_001);
        assert_eq!(ur.read_s().unwrap(), "TestHero");

        let ci_pkt = build_char_info_packet(&view, ch.loc_x, ch.loc_y, ch.loc_z, false);
        let mut cr = PacketReader::new(&ci_pkt);
        assert_eq!(cr.opcode(), Some(0x03));
        assert_eq!(cr.read_d().unwrap(), -72662);
        assert_eq!(cr.read_d().unwrap(), 258431);
        assert_eq!(cr.read_d().unwrap(), -3104);
        assert_eq!(cr.read_d().unwrap(), 0);
        assert_eq!(cr.read_d().unwrap(), 2_000_001);
        assert_eq!(cr.read_s().unwrap(), "TestHero");

        let il_pkt = build_items_list_packet(false, &ch.items);
        let mut ir = PacketReader::new(&il_pkt);
        assert_eq!(ir.opcode(), Some(0x1b));
        assert_eq!(ir.read_h().unwrap(), 0);
        assert_eq!(ir.read_h().unwrap(), 3);
        assert_eq!(ir.read_h().unwrap(), 0); // class1 weapon
        assert_eq!(ir.read_d().unwrap(), 4_000_001);
        assert_eq!(ir.read_d().unwrap(), 2369);
        assert_eq!(ir.read_d().unwrap(), 1);
        assert_eq!(ir.read_h().unwrap(), 0); // class2
        assert_eq!(ir.read_h().unwrap(), 0);
        assert_eq!(ir.read_h().unwrap(), 1); // equipped
        assert_eq!(ir.read_d().unwrap(), 1 << 7); // body_part
        assert_eq!(ir.read_h().unwrap(), 5); // enchant

        let cs_pkt = build_char_selected_packet(&ch, &world_data, 120_000);
        let mut csr = PacketReader::new(&cs_pkt);
        assert_eq!(csr.opcode(), Some(0x15));
        assert_eq!(csr.read_s().unwrap(), "TestHero");
        assert_eq!(csr.read_d().unwrap(), 2_000_001);
    }

    #[test]
    fn full_player_lifecycle_walk_speak_action_aoi_and_logout_over_tcp() {
        let temp = TempDirGuard::new("lifecycle");
        let (store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(store));
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let admissions = SessionAdmissionBook::new();
        admissions.register("headless_1".to_string(), 111, 222, 1);

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };

        let mut server = GameServer::start(
            opts,
            Arc::clone(&world_data),
            Arc::clone(&store),
            admissions,
        )
        .unwrap();
        let port = server.local_port();
        assert!(port > 0);

        // Client 1: ticket-authenticated handshake -> create char -> enter world -> move -> speak -> action -> logout.
        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        let cipher_init = c1.recv_packet();
        assert_eq!(cipher_init[0], 0x00);

        send_auth_login(&mut c1, "headless_1", 111, 222);
        let select0 = c1.recv_packet();
        assert_eq!(select0[0], 0x13); // CharSelectInfo
        let mut sr0 = PacketReader::new(&select0);
        assert_eq!(sr0.read_d().unwrap(), 0);

        send_create_char(&mut c1, "AlphaHero", 0, 0, 0);
        let create_ok = c1.recv_packet();
        assert_eq!(create_ok[0], 0x19); // CharCreateSuccess
        let select1 = c1.recv_packet();
        assert_eq!(select1[0], 0x13);
        let mut sr1 = PacketReader::new(&select1);
        assert_eq!(sr1.read_d().unwrap(), 1);
        assert_eq!(sr1.read_s().unwrap(), "AlphaHero");
        let c1_id = sr1.read_d().unwrap();

        send_char_selected(&mut c1, 0);
        let selected = c1.recv_packet();
        assert_eq!(selected[0], 0x15);

        send_enter_world(&mut c1);
        let ui = c1.recv_packet();
        assert_eq!(ui[0], 0x04); // UserInfo
        let mut uir = PacketReader::new(&ui);
        let start_x = uir.read_d().unwrap();
        let start_y = uir.read_d().unwrap();
        let start_z = uir.read_d().unwrap();
        let _boat = uir.read_d().unwrap();
        let actor_id = uir.read_d().unwrap();
        assert_eq!(actor_id, c1_id);
        assert_eq!(uir.read_s().unwrap(), "AlphaHero");

        let items = c1.recv_packet();
        assert_eq!(items[0], 0x1b); // ItemsList

        // Client 2: direct zero-key handoff on same starting spawn -> verifies AOI CharInfo both ways.
        let mut c2 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c2, 656);
        assert_eq!(c2.recv_packet()[0], 0x00);
        send_auth_login(&mut c2, "headless_2", 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_create_char(&mut c2, "BetaHero", 0, 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x19);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_char_selected(&mut c2, 0);
        assert_eq!(c2.recv_packet()[0], 0x15);
        send_enter_world(&mut c2);
        let c2_ui = c2.recv_packet();
        assert_eq!(c2_ui[0], 0x04);
        let mut c2_ur = PacketReader::new(&c2_ui);
        let _ = (c2_ur.read_d().unwrap(), c2_ur.read_d().unwrap(), c2_ur.read_d().unwrap(), c2_ur.read_d().unwrap());
        let c2_id = c2_ur.read_d().unwrap();
        assert_eq!(c2.recv_packet()[0], 0x1b);

        // Both clients should see each other's CharInfo (0x03).
        let c2_sees_c1 = c2.recv_until_opcode(0x03);
        let mut r21 = PacketReader::new(&c2_sees_c1);
        let _ = (r21.read_d().unwrap(), r21.read_d().unwrap(), r21.read_d().unwrap(), r21.read_d().unwrap());
        assert_eq!(r21.read_d().unwrap(), c1_id);

        let c1_sees_c2 = c1.recv_until_opcode(0x03);
        let mut r12 = PacketReader::new(&c1_sees_c2);
        let _ = (r12.read_d().unwrap(), r12.read_d().unwrap(), r12.read_d().unwrap(), r12.read_d().unwrap());
        assert_eq!(r12.read_d().unwrap(), c2_id);

        // MoveToLocation -> both clients receive MoveToLocation (0x01), and tick updates store location.
        let dst_x = start_x + 80;
        let dst_y = start_y + 40;
        send_move_to_location(&mut c1, dst_x, dst_y, start_z, start_x, start_y, start_z);
        let m1 = c1.recv_until_opcode(0x01);
        let mut mr1 = PacketReader::new(&m1);
        assert_eq!(mr1.read_d().unwrap(), c1_id);
        assert_eq!(mr1.read_d().unwrap(), dst_x);
        assert_eq!(mr1.read_d().unwrap(), dst_y);

        let m2 = c2.recv_until_opcode(0x01);
        let mut mr2 = PacketReader::new(&m2);
        assert_eq!(mr2.read_d().unwrap(), c1_id);

        // Speak ALL -> both clients receive Speak (0x4a).
        send_speak(&mut c1, "Hello C4", 0, None);
        let sp1 = c1.recv_until_opcode(0x4a);
        let mut spr1 = PacketReader::new(&sp1);
        assert_eq!(spr1.read_d().unwrap(), c1_id);
        assert_eq!(spr1.read_d().unwrap(), 0);
        assert_eq!(spr1.read_s().unwrap(), "AlphaHero");
        assert_eq!(spr1.read_s().unwrap(), "Hello C4");

        let sp2 = c2.recv_until_opcode(0x4a);
        let mut spr2 = PacketReader::new(&sp2);
        assert_eq!(spr2.read_d().unwrap(), c1_id);
        assert_eq!(spr2.read_d().unwrap(), 0);
        assert_eq!(spr2.read_s().unwrap(), "AlphaHero");
        assert_eq!(spr2.read_s().unwrap(), "Hello C4");

        // Action -> DestSelected (0xa6) + StatusUpdate (0x0e) + RelationChanged (0xce).
        send_action(&mut c1, c2_id, start_x, start_y, start_z);
        let dest_sel = c1.recv_until_opcode(0xa6);
        let mut dsr = PacketReader::new(&dest_sel);
        assert_eq!(dsr.read_d().unwrap(), c2_id);
        assert_eq!(dsr.read_h().unwrap(), 0);
        let su = c1.recv_until_opcode(0x0e);
        let mut sur = PacketReader::new(&su);
        assert_eq!(sur.read_d().unwrap(), c2_id);
        assert_eq!(sur.read_d().unwrap(), 2);

        // Poll store until the simulation tick thread reaches target coordinates and flushes hot_wal.
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            let arrived = store
                .lock()
                .ok()
                .and_then(|st| st.character_by_id(i64::from(c1_id)))
                .is_some_and(|rec| rec.loc_x == dst_x && rec.loc_y == dst_y && rec.loc_z == start_z);
            if arrived {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for character {c1_id} to reach ({dst_x}, {dst_y}, {start_z})"
            );
            std::thread::sleep(Duration::from_millis(20));
        }

        // Logout Client 1 -> receives LogoutSuccess (0x7e) and Client 2 receives DeleteOb (0x12).
        send_logout(&mut c1);
        assert_eq!(c1.recv_until_opcode(0x7e)[0], 0x7e);
        let del2 = c2.recv_until_opcode(0x12);
        let mut dr2 = PacketReader::new(&del2);
        assert_eq!(dr2.read_d().unwrap(), c1_id);

        // Verify persisted moved position in WorldStore.
        {
            let st = store.lock().unwrap();
            let rec = st.character_by_id(i64::from(c1_id)).unwrap();
            assert_eq!(rec.loc_x, dst_x);
            assert_eq!(rec.loc_y, dst_y);
            assert_eq!(rec.loc_z, start_z);
        }

        let stats = server.stats();
        assert!(stats.tick_count > 0);
        assert_eq!(stats.online_players, 1);

        server.close();
        assert_eq!(server.stats().online_players, 0);
        assert_eq!(server.stats().connections, 0);
    }

    #[test]
    fn non_zero_xor_cipher_and_restart_to_lobby_work_end_to_end() {
        let temp = TempDirGuard::new("xor_restart");
        let (store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(store));
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let admissions = SessionAdmissionBook::new();
        let xor_key = [0x94, 0x35, 0x00, 0x00, 0xA1, 0x6C, 0x54, 0x87];

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key,
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };

        let mut server = GameServer::start(opts, world_data, store, admissions).unwrap();
        let mut client = RawClient::connect(server.local_port(), xor_key);

        send_protocol_version(&mut client, 656);
        let init = client.recv_packet();
        assert_eq!(init[0], 0x00);
        assert_eq!(init[1], 0x01);
        assert_eq!(&init[2..10], &xor_key);
        client.enable_cipher();

        send_auth_login(&mut client, "xor_user_1", 0, 0);
        assert_eq!(client.recv_packet()[0], 0x13);
        send_create_char(&mut client, "XorHero", 4, 0, 53);
        assert_eq!(client.recv_packet()[0], 0x19);
        assert_eq!(client.recv_packet()[0], 0x13);
        send_char_selected(&mut client, 0);
        assert_eq!(client.recv_packet()[0], 0x15);
        send_enter_world(&mut client);
        assert_eq!(client.recv_packet()[0], 0x04);
        assert_eq!(client.recv_packet()[0], 0x1b);

        // Restart -> Restart (0x5f) + CharSelectInfo (0x13).
        client.send_packet(PacketWriter::new(0x46).finish(false));
        assert_eq!(client.recv_until_opcode(0x5f)[0], 0x5f);
        let lobby = client.recv_packet();
        assert_eq!(lobby[0], 0x13);

        server.close();
    }

    #[test]
    fn covers_char_create_errors_delete_stop_validate_whisper_stale_kick_and_bad_protocol() {
        let temp = TempDirGuard::new("edge_cases");
        let (store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(store));
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };

        let mut server = GameServer::start(opts, world_data, Arc::clone(&store), admissions).unwrap();
        let port = server.local_port();

        // 1. Invalid protocol (-2) must disconnect cleanly.
        let mut bad_proto = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut bad_proto, -2);
        let mut eof_buf = [0u8; 4];
        assert_eq!(bad_proto.stream.read(&mut eof_buf).unwrap(), 0);

        // 2. EnterCharCreation, validation failures, create + delete.
        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_eq!(c1.recv_packet()[0], 0x00);
        send_auth_login(&mut c1, "edge_user_1", 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x13);

        c1.send_packet(PacketWriter::new(0x0e).finish(false));
        let tpl_pkt = c1.recv_packet();
        assert_eq!(tpl_pkt[0], 0x17); // CharTemplates
        assert_eq!(tpl_pkt.len(), 736);
        assert_eq!(PacketReader::new(&tpl_pkt).read_d().unwrap(), 9);

        // Invalid starting class (race=0, class=53) -> fail(0).
        send_create_char(&mut c1, "BadClass", 0, 0, 53);
        let f0 = c1.recv_packet();
        assert_eq!(f0[0], 0x1a);
        assert_eq!(PacketReader::new(&f0).read_d().unwrap(), 0);

        // > 16 chars -> fail(3).
        send_create_char(&mut c1, "TooLongCharName17", 0, 0, 0);
        let f3 = c1.recv_packet();
        assert_eq!(f3[0], 0x1a);
        assert_eq!(PacketReader::new(&f3).read_d().unwrap(), 3);

        // Invalid chars -> fail(4).
        send_create_char(&mut c1, "Bad_Name!", 0, 0, 0);
        let f4 = c1.recv_packet();
        assert_eq!(f4[0], 0x1a);
        assert_eq!(PacketReader::new(&f4).read_d().unwrap(), 4);

        // Valid create, then duplicate name -> fail(2), then delete slot 0 -> 0 chars.
        send_create_char(&mut c1, "TempHero", 0, 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x19);
        assert_eq!(c1.recv_packet()[0], 0x13);

        send_create_char(&mut c1, "TempHero", 0, 0, 0);
        let f2 = c1.recv_packet();
        assert_eq!(f2[0], 0x1a);
        assert_eq!(PacketReader::new(&f2).read_d().unwrap(), 2);

        let mut del = PacketWriter::new(0x0c);
        del.write_d(0);
        c1.send_packet(del.finish(false));
        assert_eq!(c1.recv_packet()[0], 0x23);
        let after_del = c1.recv_packet();
        assert_eq!(after_del[0], 0x13);
        assert_eq!(PacketReader::new(&after_del).read_d().unwrap(), 0);

        // Create permanent hero & enter world.
        send_create_char(&mut c1, "EdgeHero1", 0, 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x19);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_char_selected(&mut c1, 0);
        assert_eq!(c1.recv_packet()[0], 0x15);
        send_enter_world(&mut c1);
        let ui1 = c1.recv_packet();
        assert_eq!(ui1[0], 0x04);
        let mut ur1 = PacketReader::new(&ui1);
        let (sx, sy, sz) = (ur1.read_d().unwrap(), ur1.read_d().unwrap(), ur1.read_d().unwrap());
        let _ = ur1.read_d().unwrap();
        let c1_id = ur1.read_d().unwrap();
        assert_eq!(c1.recv_packet()[0], 0x1b);

        // ItemsList popup request (0x0f).
        c1.send_packet(PacketWriter::new(0x0f).finish(false));
        let il_popup = c1.recv_until_opcode(0x1b);
        assert_eq!(PacketReader::new(&il_popup).read_h().unwrap(), 1);

        // ValidatePosition within tolerance updates the server silently.
        let mut vp_ok = PacketWriter::new(0x48);
        vp_ok
            .write_d(sx + 50)
            .write_d(sy + 20)
            .write_d(sz)
            .write_d(1234)
            .write_d(0);
        c1.send_packet(vp_ok.finish(false));

        // ValidatePosition way out of bounds (> 512) -> clamped back to server coords.
        let mut vp_far = PacketWriter::new(0x48);
        vp_far
            .write_d(sx + 5000)
            .write_d(sy)
            .write_d(sz)
            .write_d(4321)
            .write_d(0);
        c1.send_packet(vp_far.finish(false));
        let vl2 = c1.recv_until_opcode(0x61);
        let mut vlr2 = PacketReader::new(&vl2);
        assert_eq!(vlr2.read_d().unwrap(), c1_id);
        assert_eq!(vlr2.read_d().unwrap(), sx + 50);
        assert_eq!(vlr2.read_d().unwrap(), sy + 20);
        assert_eq!(vlr2.read_d().unwrap(), sz);
        assert_eq!(vlr2.read_d().unwrap(), 4321, "only the rejected report produces a correction");

        // StopMove -> echoes StopMove (0x47) and persists location.
        let mut sm = PacketWriter::new(0x36);
        sm.write_d(sx + 60)
            .write_d(sy + 30)
            .write_d(sz)
            .write_d(9000);
        c1.send_packet(sm.finish(false));
        let sm_reply = c1.recv_until_opcode(0x47);
        let mut smr = PacketReader::new(&sm_reply);
        assert_eq!(smr.read_d().unwrap(), c1_id);
        assert_eq!(smr.read_d().unwrap(), sx + 60);

        // Action self + DestCancel.
        send_action(&mut c1, c1_id, sx + 60, sy + 30, sz);
        assert_eq!(c1.recv_until_opcode(0xa6)[0], 0xa6);
        let mut dc = PacketWriter::new(0x37);
        dc.write_h(0);
        c1.send_packet(dc.finish(false));
        assert_eq!(c1.recv_until_opcode(0x2a)[0], 0x2a);

        // Client 2 logs in to receive whisper + observe stale-account kick.
        let mut c2 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c2, 656);
        assert_eq!(c2.recv_packet()[0], 0x00);
        send_auth_login(&mut c2, "edge_user_2", 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_create_char(&mut c2, "EdgeHero2", 0, 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x19);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_char_selected(&mut c2, 0);
        assert_eq!(c2.recv_packet()[0], 0x15);
        send_enter_world(&mut c2);
        assert_eq!(c2.recv_packet()[0], 0x04);
        assert_eq!(c2.recv_packet()[0], 0x1b);
        assert_eq!(c2.recv_until_opcode(0x03)[0], 0x03);

        // Private tell (kind = 2) from c1 -> EdgeHero2.
        send_speak(&mut c1, "Secret msg", CHAT_TELL, Some("EdgeHero2"));
        let tell2 = c2.recv_until_opcode(0x4a);
        let mut tr2 = PacketReader::new(&tell2);
        assert_eq!(tr2.read_d().unwrap(), c1_id);
        assert_eq!(tr2.read_d().unwrap(), CHAT_TELL);
        assert_eq!(tr2.read_s().unwrap(), "EdgeHero1");
        assert_eq!(tr2.read_s().unwrap(), "Secret msg");

        // Stale login for same account ("EDGE_USER_1") kicks c1 and broadcasts DeleteOb to c2.
        let mut c1_dup = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1_dup, 656);
        assert_eq!(c1_dup.recv_packet()[0], 0x00);
        send_auth_login(&mut c1_dup, "EDGE_USER_1", 0, 0);
        assert_eq!(c1_dup.recv_packet()[0], 0x13);
        assert_eq!(c2.recv_until_opcode(0x12)[0], 0x12);

        server.close();
    }

    #[test]
    fn rejects_extreme_i32_bounds_and_clamps_stop_move_teleports_without_panic() {
        let temp = TempDirGuard::new("bounds_and_stop_clamp");
        let (store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(store));
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };

        let mut server = GameServer::start(opts, world_data, Arc::clone(&store), admissions).unwrap();
        let port = server.local_port();

        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_eq!(c1.recv_packet()[0], 0x00);
        send_auth_login(&mut c1, "bounds_user_1", 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_create_char(&mut c1, "BoundsHero", 0, 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x19);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_char_selected(&mut c1, 0);
        assert_eq!(c1.recv_packet()[0], 0x15);
        send_enter_world(&mut c1);
        let ui = c1.recv_packet();
        assert_eq!(ui[0], 0x04);
        let mut ur = PacketReader::new(&ui);
        let (sx, sy, sz) = (ur.read_d().unwrap(), ur.read_d().unwrap(), ur.read_d().unwrap());
        let _ = ur.read_d().unwrap();
        let c1_id = ur.read_d().unwrap();
        assert_eq!(c1.recv_packet()[0], 0x1b);

        // Out-of-bounds MoveToLocation, StopMove, and ValidatePosition with i32::MIN / i32::MAX
        // must return ActionFailed (0x25) without overflow or mutex poisoning.
        for &(bx, by, bz) in &[
            (i32::MIN, 0, 0),
            (0, i32::MIN, 0),
            (0, 0, i32::MIN),
            (i32::MAX, i32::MAX, i32::MAX),
        ] {
            send_move_to_location(&mut c1, bx, by, bz, sx, sy, sz);
            assert_eq!(c1.recv_until_opcode(0x25)[0], 0x25);

            let mut sm_bad = PacketWriter::new(0x36);
            sm_bad.write_d(bx).write_d(by).write_d(bz).write_d(0);
            c1.send_packet(sm_bad.finish(false));
            assert_eq!(c1.recv_until_opcode(0x25)[0], 0x25);

            let mut vp_bad = PacketWriter::new(0x48);
            vp_bad.write_d(bx).write_d(by).write_d(bz).write_d(0).write_d(0);
            c1.send_packet(vp_bad.finish(false));
            assert_eq!(c1.recv_until_opcode(0x25)[0], 0x25);
        }

        // StopMove teleport attempt (+5000 units) within world bounds must be clamped to server pos.
        let mut sm_far = PacketWriter::new(0x36);
        sm_far
            .write_d(sx + 5000)
            .write_d(sy)
            .write_d(sz)
            .write_d(1000);
        c1.send_packet(sm_far.finish(false));
        let sm_reply = c1.recv_until_opcode(0x47);
        let mut smr = PacketReader::new(&sm_reply);
        assert_eq!(smr.read_d().unwrap(), c1_id);
        assert_eq!(smr.read_d().unwrap(), sx);
        assert_eq!(smr.read_d().unwrap(), sy);
        assert_eq!(smr.read_d().unwrap(), sz);

        // Subsequent valid MoveToLocation still succeeds cleanly.
        send_move_to_location(&mut c1, sx + 30, sy + 20, sz, sx, sy, sz);
        let mv = c1.recv_until_opcode(0x01);
        let mut mvr = PacketReader::new(&mv);
        assert_eq!(mvr.read_d().unwrap(), c1_id);
        assert_eq!(mvr.read_d().unwrap(), sx + 30);
        assert_eq!(mvr.read_d().unwrap(), sy + 20);

        server.close();
    }

    #[test]
    fn non_auto_create_rejects_unknown_account_and_allows_existing_account() {
        let temp = TempDirGuard::new("no_auto_create");
        let (mut store_init, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store_init.ensure_account("known_user", "pw").unwrap();
        let store = Arc::new(Mutex::new(store_init));
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let admissions = SessionAdmissionBook::new();
        admissions.register("missing_user".to_string(), 101, 202, 1);
        admissions.register("known_user".to_string(), 303, 404, 1);

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: false,
            allow_direct_zero_auth: false,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };

        let mut server = GameServer::start(opts, world_data, store, admissions).unwrap();
        let port = server.local_port();

        let mut c_missing = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c_missing, 656);
        assert_eq!(c_missing.recv_packet()[0], 0x00);
        send_auth_login(&mut c_missing, "missing_user", 101, 202);
        let mut eof_buf = [0u8; 4];
        assert_eq!(c_missing.stream.read(&mut eof_buf).unwrap(), 0);

        let mut c_known = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c_known, 656);
        assert_eq!(c_known.recv_packet()[0], 0x00);
        send_auth_login(&mut c_known, "known_user", 303, 404);
        assert_eq!(c_known.recv_packet()[0], 0x13);

        server.close();
    }

    #[test]
    fn speak_ignores_disallowed_channels_and_char_select_populates_hair_slot() {
        let temp = TempDirGuard::new("speak_and_slot16");
        let (store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(store));
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };

        let mut server = GameServer::start(opts, world_data, Arc::clone(&store), admissions).unwrap();
        let port = server.local_port();

        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_eq!(c1.recv_packet()[0], 0x00);
        send_auth_login(&mut c1, "chan_user_1", 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_create_char(&mut c1, "ChanHero", 0, 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x19);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_char_selected(&mut c1, 0);
        assert_eq!(c1.recv_packet()[0], 0x15);
        send_enter_world(&mut c1);
        assert_eq!(c1.recv_packet()[0], 0x04);
        assert_eq!(c1.recv_packet()[0], 0x1b);

        // Disallowed channels (announcement=10, hero=17) must be dropped without echoing Speak,
        // while subsequent ALL (0) arrives cleanly.
        send_speak(&mut c1, "fake announcement", 10, None);
        send_speak(&mut c1, "fake hero", 17, None);
        send_speak(&mut c1, "real all", 0, None);
        let sp = c1.recv_until_opcode(0x4a);
        let mut spr = PacketReader::new(&sp);
        let _ = spr.read_d().unwrap();
        assert_eq!(spr.read_d().unwrap(), 0);
        let _ = spr.read_s().unwrap();
        assert_eq!(spr.read_s().unwrap(), "real all");

        // Verify build_char_select_packet populates paperdoll_ids[15] and paperdoll_self_ids[15]
        // from paperdoll slot 16.
        {
            let mut st = store.lock().unwrap();
            st.ensure_account("slot16_user", "").unwrap();
            let created = st
                .create_character(NewCharacterSpec {
                    username: "slot16_user".to_string(),
                    name: "HairSlotHero".to_string(),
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
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: vec![NewItemSpec {
                        self_id: 6845,
                        name: "Cat Ear".to_string(),
                        amount: 1,
                        equipped: true,
                        slot: 16,
                        class1: 1,
                        class2: 1,
                    }],
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap();
            let pkt = build_char_select_packet("slot16_user", &st);
            let mut r = PacketReader::new(&pkt);
            assert_eq!(r.opcode(), Some(0x13));
            assert_eq!(r.read_d().unwrap(), 1);
            assert_eq!(r.read_s().unwrap(), "HairSlotHero");
            assert_eq!(r.read_d().unwrap(), created.id as i32);
            assert_eq!(r.read_s().unwrap(), "slot16_user");
            for _ in 0..10 {
                let _ = r.read_d().unwrap();
            }
            let _hp = r.read_f().unwrap();
            let _mp = r.read_f().unwrap();
            for _ in 0..13 {
                let _ = r.read_d().unwrap();
            }
            let mut pids = [0i32; 16];
            for pid in &mut pids {
                *pid = r.read_d().unwrap();
            }
            let mut psids = [0i32; 16];
            for psid in &mut psids {
                *psid = r.read_d().unwrap();
            }
            assert_eq!(pids[15], created.items[0].id as i32);
            assert_eq!(psids[15], 6845);
        }

        server.close();
    }

    #[test]
    fn open_rejects_excess_connections_and_enforces_configured_protocol() {
        let temp = TempDirGuard::new("max_conn_and_proto");
        let (store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(store));
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 746,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: false,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };

        let mut server = GameServer::start(opts, world_data, store, admissions).unwrap();
        let port = server.local_port();

        // Configured protocol (746) succeeds while default 656 is rejected.
        let mut c_default = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c_default, DEFAULT_PROTOCOL);
        let mut eof_buf = [0u8; 4];
        assert_eq!(c_default.stream.read(&mut eof_buf).unwrap(), 0);

        let mut c_configured = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c_configured, 746);
        assert_eq!(c_configured.recv_packet()[0], 0x00);
        drop(c_configured);

        // Wait for async TCP teardown of `c_configured` before filling to MAX_GAME_CONNECTIONS.
        let drain_deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < drain_deadline {
            if server.runtime.state.lock().unwrap().sessions.is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }

        // At MAX_GAME_CONNECTIONS, a new NetEvent::Open is rejected without growing sessions.
        {
            let mut st = server.runtime.state.lock().unwrap();
            assert!(st.sessions.is_empty());
            for i in 0..MAX_GAME_CONNECTIONS {
                st.sessions
                    .insert(100_000 + i as u64, ConnSession::new([0u8; 8]));
            }
            assert_eq!(st.sessions.len(), MAX_GAME_CONNECTIONS);
        }
        server.runtime.handle_event(NetEvent::Open {
            conn_id: 999_999,
            remote_addr: "127.0.0.1".to_string(),
            remote_port: 12345,
        });
        {
            let st = server.runtime.state.lock().unwrap();
            assert_eq!(st.sessions.len(), MAX_GAME_CONNECTIONS);
            assert!(!st.sessions.contains_key(&999_999));
        }

        server.close();
    }

    const GOLDEN_AUTH_AND_ENTER_JSON: &str =
        include_str!("../../tests/fixtures/auth_and_enter_golden.json");

    fn golden_entry(label: &str) -> (usize, String) {
        let root = crate::json::parse_json(GOLDEN_AUTH_AND_ENTER_JSON).expect("parse golden json");
        let arr = root.as_array().expect("golden top-level array");
        let entry = arr
            .iter()
            .find(|e| e.get("label").and_then(|v| v.as_str()) == Some(label))
            .unwrap_or_else(|| panic!("missing golden label {label}"));
        let byte_len = entry
            .get("byteLen")
            .and_then(|v| v.as_i64())
            .expect("golden byteLen") as usize;
        let canonical_hex = entry
            .get("canonicalHex")
            .and_then(|v| v.as_str())
            .expect("golden canonicalHex")
            .to_string();
        (byte_len, canonical_hex)
    }

    fn mask_range(buf: &mut [u8], start: usize, end: usize) {
        let s = start.min(buf.len());
        let e = end.min(buf.len());
        buf[s..e].fill(0xee);
    }

    /// Mirror `scripts/wire-suite.js::canonicalizePacket`.
    pub(super) fn canonicalize_packet_hex(name: &str, raw: &[u8]) -> String {
        let mut buf = raw.to_vec();
        match name {
            "CipherInit" => mask_range(&mut buf, 2, 10),
            "CharSelected" if buf.len() > 60 => {
                let mut off = 1usize;
                while off + 1 < buf.len() && !(buf[off] == 0 && buf[off + 1] == 0) {
                    off += 2;
                }
                off += 2 + 4;
                while off + 1 < buf.len() && !(buf[off] == 0 && buf[off + 1] == 0) {
                    off += 2;
                }
                off += 2 + 28;
                mask_range(&mut buf, off, off + 12);
                mask_range(&mut buf, off + 200, off + 204);
            }
            "UserInfo" if buf.len() >= 13 => mask_range(&mut buf, 1, 13),
            "MoveToLocation" if buf.len() >= 29 => mask_range(&mut buf, 5, 29),
            "SpawnItem" | "StatusUpdate" => mask_range(&mut buf, 1, 5),
            "ItemsList" if buf.len() >= 5 => {
                let count = u16::from_le_bytes([buf[3], buf[4]]) as usize;
                for i in 0..count {
                    let base = 5 + i * 28;
                    if base + 28 > buf.len() {
                        break;
                    }
                    mask_range(&mut buf, base + 2, base + 6);
                }
            }
            "PurchaseList" | "SellList" if buf.len() >= 11 => {
                let count = u16::from_le_bytes([buf[9], buf[10]]) as usize;
                for i in 0..count {
                    let base = 11 + i * 32;
                    if base + 32 > buf.len() {
                        break;
                    }
                    mask_range(&mut buf, base + 2, base + 6);
                }
            }
            "WareHouseDepositList" | "WareHouseWithdrawalList" if buf.len() >= 9 => {
                let count = u16::from_le_bytes([buf[7], buf[8]]) as usize;
                for i in 0..count {
                    let base = 9 + i * 32;
                    if base + 32 > buf.len() {
                        break;
                    }
                    mask_range(&mut buf, base + 2, base + 6);
                    mask_range(&mut buf, base + 28, base + 32);
                }
            }
            "PrivateStoreListSell" if buf.len() >= 17 => {
                let count = u32::from_le_bytes([buf[13], buf[14], buf[15], buf[16]]) as usize;
                let stride = if count > 0 { (buf.len() - 17) / count } else { 0 };
                if stride >= 28 {
                    for i in 0..count {
                        let base = 17 + i * stride;
                        if base + stride > buf.len() {
                            break;
                        }
                        mask_range(&mut buf, base + 4, base + 8);
                    }
                }
            }
            "NpcHtml" if buf.len() >= 7 => {
                let mut r = PacketReader::new(raw);
                let _npc_id = r.read_d().unwrap_or(0);
                let html = r.read_s().unwrap_or_default();
                let mut hex = String::with_capacity(12 + html.len() * 2);
                hex.push_str("0f:eeeeeeee:");
                for b in html.as_bytes() {
                    use std::fmt::Write as _;
                    let _ = write!(&mut hex, "{b:02x}");
                }
                return hex;
            }
            _ => {}
        }
        let mut hex = String::with_capacity(buf.len() * 2);
        for b in buf {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{b:02x}");
        }
        hex
    }

    fn assert_matches_golden(label: &str, name: &str, raw: &[u8]) {
        let (exp_len, exp_hex) = golden_entry(label);
        assert_eq!(
            raw.len(),
            exp_len,
            "{label}: byte length mismatch (actual={}, expected={exp_len})",
            raw.len()
        );
        let actual_hex = canonicalize_packet_hex(name, raw);
        assert_eq!(
            actual_hex, exp_hex,
            "{label}: canonicalHex mismatch\nactual:   {actual_hex}\nexpected: {exp_hex}"
        );
    }

    #[test]
    fn unit_packets_match_golden_auth_and_enter_byte_for_byte() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));

        let temp = TempDirGuard::new("golden_unit");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "").unwrap();
        store.ensure_account("headless_2", "").unwrap();

        // Empty CharSelectInfo
        let empty_select = build_char_select_packet("headless_1", &store);
        assert_matches_golden("human.CharSelectInfo.empty", "CharSelectInfo", &empty_select);

        let make_items = |class_id: u32, shot_id: u32| -> Vec<NewItemSpec> {
            let mut list: Vec<NewItemSpec> = world_data
                .starter_items_for_class(class_id)
                .iter()
                .map(|sp| {
                    let w = world_data.item_wire.get(&sp.self_id).unwrap();
                    NewItemSpec {
                        self_id: sp.self_id,
                        name: w.name.clone(),
                        amount: sp.amount,
                        equipped: sp.equipped,
                        slot: w.slot as i32,
                        class1: w.class1,
                        class2: w.class2,
                    }
                })
                .collect();
            let sw = world_data.item_wire.get(&shot_id).unwrap();
            list.push(NewItemSpec {
                self_id: shot_id,
                name: sw.name.clone(),
                amount: STARTER_SHOT_AMOUNT,
                equipped: false,
                slot: 0,
                class1: sw.class1,
                class2: sw.class2,
            });
            list
        };

        let make_skills = |class_id: u32| -> Vec<NewSkillSpec> {
            world_data
                .base_skills_for_class(class_id)
                .into_iter()
                .map(|sk| NewSkillSpec {
                    self_id: sk.self_id,
                    name: sk.name,
                    passive: sk.passive,
                    level: sk.level,
                })
                .collect()
        };

        let (hf_hp, hf_mp) = world_data.template_vitals_for(0);
        let hf_spawn = world_data.default_spawn_for_class(0);
        let human = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "WireHuman1".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: DEFAULT_START_HP,
                max_hp: hf_hp,
                mp: DEFAULT_START_MP,
                max_mp: hf_mp,
                cp: 0.0,
                max_cp: 0.0,
                loc_x: hf_spawn.loc_x,
                loc_y: hf_spawn.loc_y,
                loc_z: hf_spawn.loc_z,
                starter_items: make_items(0, 1835),
                starter_skills: make_skills(0),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();

        let (df_hp, df_mp) = world_data.template_vitals_for(53);
        let df_spawn = world_data.default_spawn_for_class(53);
        let dwarf = store
            .create_character(NewCharacterSpec {
                username: "headless_2".to_string(),
                name: "WireDwarf2".to_string(),
                class_id: 53,
                race: 4,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: DEFAULT_START_HP,
                max_hp: df_hp,
                mp: DEFAULT_START_MP,
                max_mp: df_mp,
                cp: 0.0,
                max_cp: 0.0,
                loc_x: df_spawn.loc_x,
                loc_y: df_spawn.loc_y,
                loc_z: df_spawn.loc_z,
                starter_items: make_items(53, 1835),
                starter_skills: make_skills(53),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();

        let cs_human = build_char_selected_packet(&human, &world_data, 30_000);
        assert_matches_golden("human.CharSelected", "CharSelected", &cs_human);

        let (ui_human, _) = build_user_info_and_view(&human, &world_data, 0);
        assert_matches_golden("human.UserInfo", "UserInfo", &ui_human);

        let il_human = build_items_list_sorted_packet(false, &human.items);
        assert_matches_golden("human.ItemsList", "ItemsList", &il_human);

        let mut hf_flat = Vec::new();
        for (self_id, level, passive) in store.skills_for_character(human.id) {
            hf_flat.extend_from_slice(&[i32::from(passive), level, self_id]);
        }
        let sl_human = encode_skills_list(&hf_flat);
        assert_matches_golden("human.SkillsList", "SkillsList", &sl_human);

        let (ui_dwarf, _) = build_user_info_and_view(&dwarf, &world_data, 0);
        assert_matches_golden("dwarf.UserInfo", "UserInfo", &ui_dwarf);

        let mut hm_flat = Vec::new();
        for sk in make_skills(10) {
            hm_flat.extend_from_slice(&[i32::from(sk.passive), sk.level, sk.self_id as i32]);
        }
        let sl_mystic = encode_skills_list(&hm_flat);
        assert_matches_golden("mystic.SkillsList", "SkillsList", &sl_mystic);
    }

    #[test]
    fn live_auth_and_enter_flow_matches_golden_and_reconciles_auto_skills() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = TempDirGuard::new("golden_live");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };
        let mut server = GameServer::start(opts, Arc::clone(&world_data), Arc::clone(&store), admissions).unwrap();
        let port = server.local_port();

        // Human Fighter (WireHuman1)
        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_matches_golden("human.CipherInit", "CipherInit", &c1.recv_packet());
        send_auth_login(&mut c1, "headless_1", 0, 0);
        assert_matches_golden("human.CharSelectInfo.empty", "CharSelectInfo", &c1.recv_packet());

        send_create_char(&mut c1, "WireHuman1", 0, 0, 0);
        assert_matches_golden("human.CharCreateSuccess", "CharCreateSuccess", &c1.recv_packet());
        let select_after = c1.recv_packet();
        assert_eq!(select_after[0], 0x13);

        // Duplicate name fail
        send_create_char(&mut c1, "WireHuman1", 0, 0, 0);
        assert_matches_golden("human.CharCreateFail.dup", "CharCreateFail", &c1.recv_packet());

        send_char_selected(&mut c1, 0);
        assert_matches_golden("human.CharSelected", "CharSelected", &c1.recv_packet());

        send_enter_world(&mut c1);
        let ui1 = c1.recv_packet();
        assert_matches_golden("human.UserInfo", "UserInfo", &ui1);
        assert_matches_golden("human.ItemsList", "ItemsList", &c1.recv_packet());
        let henna = c1.recv_packet();
        assert_eq!(henna[0], 0xe4, "expected HennaInfo (0xe4) at EnterWorld");
        let mut hr = PacketReader::new(&henna);
        for _ in 0..6 {
            assert_eq!(hr.read_c().unwrap(), 0);
        }
        assert_eq!(hr.read_d().unwrap(), 3);
        assert_eq!(hr.read_d().unwrap(), 0);
        let macro_pkt = c1.recv_packet();
        assert_eq!(macro_pkt[0], 0xe7, "expected MacroList (0xe7) at EnterWorld");
        let mut macro_r = PacketReader::new(&macro_pkt);
        assert_eq!(macro_r.read_c().unwrap(), 0);
        assert_eq!(macro_r.read_d().unwrap(), 1, "first MacroList revision is 1");
        assert_eq!(macro_r.read_c().unwrap(), 0, "empty macro count");
        assert_eq!(macro_r.read_c().unwrap(), 0, "empty macro present flag");
        let etc = c1.recv_packet();
        assert_eq!(etc[0], 0xf3, "expected EtcStatusUpdate (0xf3) at EnterWorld");
        let mut etr = PacketReader::new(&etc);
        for _ in 0..5 {
            assert_eq!(etr.read_d().unwrap(), 0);
        }
        // Visible environment (NpcInfo / CharInfo) arrives before SkillsList; skip it.
        let skills_pkt = c1.recv_until_opcode(0x58);
        assert_matches_golden("human.SkillsList", "SkillsList", &skills_pkt);

        let ex_pkt = c1.recv_packet();
        assert_eq!(ex_pkt[0], 0xfe, "expected ExStorageMaxCount (0xfe) at EnterWorld");
        let mut ex_r = PacketReader::new(&ex_pkt);
        assert_eq!(ex_r.read_h().unwrap(), 0x2e);
        assert_eq!(ex_r.read_d().unwrap(), 80, "human inventory limit");
        assert_eq!(
            ex_r.read_d().unwrap(),
            100,
            "player warehouse limit (C4 non-dwarf base 100 + 6 * Expand Storage 1371 level)"
        );
        assert_eq!(ex_r.read_d().unwrap(), 20, "clan warehouse limit");
        assert_eq!(ex_r.read_d().unwrap(), 3, "private sell limit");
        assert_eq!(ex_r.read_d().unwrap(), 4, "private buy limit");
        assert_eq!(ex_r.read_d().unwrap(), 50, "dwarven recipe limit");
        assert_eq!(ex_r.read_d().unwrap(), 50, "common recipe limit");

        let ui1_computed = c1.recv_packet();
        assert_eq!(ui1_computed[0], 0x04, "expected second computed UserInfo (0x04) at EnterWorld");
        assert_ne!(ui1_computed, ui1, "computed UserInfo must differ from pre-calc template UserInfo");
        let mut cr = PacketReader::new(&ui1_computed);
        for _ in 0..5 {
            let _ = cr.read_d().unwrap();
        }
        let _ = cr.read_s().unwrap(); // name
        for _ in 0..11 {
            let _ = cr.read_d().unwrap(); // race..MEN
        }
        let computed_max_hp = cr.read_d().unwrap();
        assert!(computed_max_hp > 80, "expected CON-scaled maxHp in second UserInfo, got {computed_max_hp}");
        for _ in 0..(7 + 32) {
            let _ = cr.read_d().unwrap(); // hp..0x28 + 32 paperdoll ints
        }
        let computed_p_atk = cr.read_d().unwrap();
        let _computed_atk_spd = cr.read_d().unwrap();
        let computed_p_def = cr.read_d().unwrap();
        let computed_evasion = cr.read_d().unwrap();
        let computed_accuracy = cr.read_d().unwrap();
        assert!(computed_p_atk > 4, "expected computed pAtk > template 4, got {computed_p_atk}");
        assert_ne!(computed_p_def, 80, "expected computed pDef != template 80, got {computed_p_def}");
        assert!(computed_evasion > 0 && computed_accuracy > 0);
        for _ in 0..15 {
            let _ = cr.read_d().unwrap(); // crit..fly_walk
        }
        let computed_move_mult = cr.read_f().unwrap();
        assert!(computed_move_mult > 1.0, "expected DEX-scaled move_mult > 1.0, got {computed_move_mult}");
        let _ = (cr.read_f().unwrap(), cr.read_f().unwrap(), cr.read_f().unwrap());
        for _ in 0..4 {
            let _ = cr.read_d().unwrap(); // hair..is_gm
        }
        let _ = cr.read_s().unwrap(); // title
        for _ in 0..5 {
            let _ = cr.read_d().unwrap(); // clan..relation
        }
        let _ = (cr.read_c().unwrap(), cr.read_c().unwrap(), cr.read_c().unwrap());
        let _ = (cr.read_d().unwrap(), cr.read_d().unwrap()); // pk, pvp
        assert_eq!(cr.read_h().unwrap(), 0); // cubics
        let _ = (cr.read_c().unwrap(), cr.read_d().unwrap(), cr.read_c().unwrap());
        for _ in 0..8 {
            let _ = cr.read_d().unwrap(); // clan_priv..zeros
        }
        let _ = (cr.read_h().unwrap(), cr.read_h().unwrap(), cr.read_d().unwrap(), cr.read_h().unwrap());
        let _ = (cr.read_d().unwrap(), cr.read_d().unwrap()); // class_id, 0
        let computed_max_cp = cr.read_d().unwrap();
        let computed_cp = cr.read_d().unwrap();
        let (_, _, hf_max_cp) = world_data.vitals_for(0, 1);
        // UserInfo writeD truncates fractional values (JS Buffer.writeInt32LE).
        assert_eq!(computed_max_cp, hf_max_cp.trunc() as i32);
        assert_eq!(computed_cp, computed_max_cp);

        // Remaining EnterWorld tail: party reset, day/night, final refresh,
        // shortcut bar, cooldowns, quest list, welcome text.
        assert_eq!(c1.recv_packet()[0], 0x50, "PartySmallWindowDeleteAll");
        let day_night = c1.recv_packet();
        assert!(
            matches!(day_night[0], 0x1c | 0x1d),
            "expected Sunrise/Sunset, got 0x{:02x}",
            day_night[0]
        );
        assert_eq!(c1.recv_packet()[0], 0x04, "final refresh UserInfo");
        assert_eq!(c1.recv_packet()[0], 0xfe, "final refresh ExStorageMaxCount");
        let sc_pkt = c1.recv_until_opcode(0x45);
        assert_eq!(sc_pkt[0], 0x45, "ShortCutInit");
        let mut scr = PacketReader::new(&sc_pkt);
        assert_eq!(scr.read_d().unwrap(), 3, "expected 3 starter shortcuts for Human Fighter");
        let cool_pkt = c1.recv_until_opcode(0xc1);
        assert_eq!(PacketReader::new(&cool_pkt).read_d().unwrap(), 0);
        assert_eq!(c1.recv_until_opcode(0x80)[0], 0x80, "QuestList");
        let welcome = c1.recv_until_opcode(0x64);
        let mut wr = PacketReader::new(&welcome);
        assert_eq!(wr.read_d().unwrap(), 34, "ConsoleText welcome caption");

        let mut uir = PacketReader::new(&ui1);
        let sx = uir.read_d().unwrap();
        let sy = uir.read_d().unwrap();
        let sz = uir.read_d().unwrap();
        send_move_to_location(&mut c1, sx + 40, sy + 20, sz, sx, sy, sz);
        assert_matches_golden("human.MoveToLocation", "MoveToLocation", &c1.recv_until_opcode(0x01));

        send_logout(&mut c1);
        assert_matches_golden("human.LogoutSuccess", "LogoutSuccess", &c1.recv_until_opcode(0x7e));

        // Verify shortcuts were persisted for WireHuman1
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_name("WireHuman1").unwrap();
            assert_eq!(st.shortcuts_for_character(ch.id).len(), 3);
        }

        // Dwarf Fighter (WireDwarf2)
        let mut c2 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c2, 656);
        assert_eq!(c2.recv_packet()[0], 0x00);
        send_auth_login(&mut c2, "headless_2", 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_create_char(&mut c2, "WireDwarf2", 4, 0, 53);
        assert_eq!(c2.recv_packet()[0], 0x19);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_char_selected(&mut c2, 0);
        assert_eq!(c2.recv_packet()[0], 0x15);
        send_enter_world(&mut c2);
        assert_matches_golden("dwarf.UserInfo", "UserInfo", &c2.recv_packet());
        assert_eq!(c2.recv_packet()[0], 0x1b);
        assert_eq!(c2.recv_packet()[0], 0xe4, "empty HennaInfo");
        assert_eq!(c2.recv_packet()[0], 0xe7, "empty MacroList before SkillsList");
        assert_eq!(c2.recv_packet()[0], 0xf3, "EtcStatusUpdate");
        assert_eq!(c2.recv_until_opcode(0x58)[0], 0x58);
        send_logout(&mut c2);
        assert_eq!(c2.recv_until_opcode(0x7e)[0], 0x7e);

        // Human Mystic (WireMystic3)
        let mut c3 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c3, 656);
        assert_eq!(c3.recv_packet()[0], 0x00);
        send_auth_login(&mut c3, "headless_3", 0, 0);
        assert_eq!(c3.recv_packet()[0], 0x13);
        send_create_char(&mut c3, "WireMystic3", 0, 0, 10);
        assert_eq!(c3.recv_packet()[0], 0x19);
        assert_eq!(c3.recv_packet()[0], 0x13);
        send_char_selected(&mut c3, 0);
        assert_eq!(c3.recv_packet()[0], 0x15);
        send_enter_world(&mut c3);
        assert_eq!(c3.recv_packet()[0], 0x04);
        assert_eq!(c3.recv_packet()[0], 0x1b);
        assert_eq!(c3.recv_packet()[0], 0xe4);
        assert_eq!(c3.recv_packet()[0], 0xe7);
        assert_eq!(c3.recv_packet()[0], 0xf3);
        assert_matches_golden("mystic.SkillsList", "SkillsList", &c3.recv_until_opcode(0x58));
        send_logout(&mut c3);
        assert_eq!(c3.recv_until_opcode(0x7e)[0], 0x7e);

        // Verify EnterWorld automatic skill reconciliation on a level-5 char missing 1322 and 1320.
        let bare_id = {
            let mut st = store.lock().unwrap();
            st.ensure_account("headless_auto", "").unwrap();
            let created = st
                .create_character(NewCharacterSpec {
                    username: "headless_auto".to_string(),
                    name: "AutoSkillHero".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 5,
                    hp: 50.0,
                    max_hp: 80.0,
                    mp: 25.0,
                    max_mp: 30.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    loc_x: -72662,
                    loc_y: 258431,
                    loc_z: -3104,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap();
            assert!(st.skills_for_character(created.id).is_empty());
            created.id
        };
        let mut c4 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c4, 656);
        assert_eq!(c4.recv_packet()[0], 0x00);
        send_auth_login(&mut c4, "headless_auto", 0, 0);
        assert_eq!(c4.recv_packet()[0], 0x13);
        send_char_selected(&mut c4, 0);
        assert_eq!(c4.recv_packet()[0], 0x15);
        send_enter_world(&mut c4);
        assert_eq!(c4.recv_packet()[0], 0x04);
        assert_eq!(c4.recv_packet()[0], 0x1b);
        assert_eq!(c4.recv_packet()[0], 0xe4, "empty HennaInfo");
        assert_eq!(c4.recv_packet()[0], 0xe7, "empty MacroList before SkillsList");
        assert_eq!(c4.recv_packet()[0], 0xf3, "EtcStatusUpdate");
        let sl4 = c4.recv_until_opcode(0x58);
        assert_eq!(sl4[0], 0x58);
        let mut slr = PacketReader::new(&sl4);
        assert_eq!(slr.read_d().unwrap(), 2);
        // 1320 (passive=1, level=1), then 1322 (passive=0, level=1)
        assert_eq!((slr.read_d().unwrap(), slr.read_d().unwrap(), slr.read_d().unwrap()), (1, 1, 1320));
        assert_eq!((slr.read_d().unwrap(), slr.read_d().unwrap(), slr.read_d().unwrap()), (0, 1, 1322));
        {
            let st = store.lock().unwrap();
            assert_eq!(
                st.skills_for_character(bare_id),
                vec![(1320, 1, true), (1322, 1, false)]
            );
        }

        server.close();
    }

    fn canonicalize_combat_packet(pkt: &[u8]) -> Vec<u8> {
        let mut buf = pkt.to_vec();
        let mask_range = |b: &mut Vec<u8>, start: usize, end: usize| {
            let s = start.min(b.len());
            let e = end.min(b.len());
            for byte in &mut b[s..e] {
                *byte = 0xee;
            }
        };
        match buf.first().copied() {
            Some(0x05) if buf.len() >= 26 => {
                // Attack: mask targetId, damage, flags, x, y, z, hitCount? No, wire-suite masks 5..26!
                mask_range(&mut buf, 5, 26);
            }
            Some(0x2b) if buf.len() >= 5 => {
                // AutoAttackStart: mask targetObjId (1..5)
                mask_range(&mut buf, 1, 5);
            }
            Some(0x16) if buf.len() >= 29 => {
                // NpcInfo: mask objId (1..5) and x, y, z, head (13..29)
                mask_range(&mut buf, 1, 5);
                mask_range(&mut buf, 13, 29);
            }
            Some(0x48) if buf.len() >= 37 => {
                // SkillStarted: mask targetId (5..9) and x, y, z (25..37)
                mask_range(&mut buf, 5, 9);
                mask_range(&mut buf, 25, 37);
            }
            Some(0x76) if buf.len() >= 17 => {
                // MagicSkillLaunched: mask targetId(s) + tail (17..end)
                let end = buf.len();
                mask_range(&mut buf, 17, end);
            }
            _ => {}
        }
        buf
    }

    fn bytes_to_hex(bytes: &[u8]) -> String {
        let mut s = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            use std::fmt::Write;
            let _ = write!(s, "{b:02x}");
        }
        s
    }

    fn send_attack(client: &mut RawClient, id: i32, x: i32, y: i32, z: i32) {
        let mut w = PacketWriter::new(0x0a);
        w.write_d(id)
            .write_d(x)
            .write_d(y)
            .write_d(z)
            .write_c(0);
        client.send_packet(w.finish(false));
    }

    fn send_skill_use(client: &mut RawClient, skill_id: i32) {
        let mut w = PacketWriter::new(0x2f);
        w.write_d(skill_id).write_d(0).write_c(0);
        client.send_packet(w.finish(false));
    }

    #[test]
    fn melee_packets_match_golden_canonical_bytes() {
        use l2_c4_protocol::game_responses::{encode_attack, encode_auto_attack_start};
        let fixture_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/combat_melee_golden.json");
        let raw = std::fs::read_to_string(&fixture_path).expect("read combat_melee_golden.json");
        let json = crate::json::parse_json(&raw).expect("parse combat_melee_golden.json");

        let atk_golden = json.get("melee.Attack").expect("melee.Attack fixture");
        let atk_pkt = encode_attack(2_000_000, 1_030_781, 10, 0, -71359, 258422, -3104, &[]);
        assert_eq!(
            atk_pkt.len(),
            atk_golden.get("byteLen").and_then(|v| v.as_i64()).unwrap() as usize
        );
        assert_eq!(
            bytes_to_hex(&canonicalize_combat_packet(&atk_pkt)),
            atk_golden.get("canonicalHex").and_then(|v| v.as_str()).unwrap()
        );

        let stance_golden = json
            .get("melee.AutoAttackStart")
            .expect("melee.AutoAttackStart fixture");
        let stance_pkt = encode_auto_attack_start(1_030_781);
        assert_eq!(
            stance_pkt.len(),
            stance_golden.get("byteLen").and_then(|v| v.as_i64()).unwrap() as usize
        );
        assert_eq!(
            bytes_to_hex(&canonicalize_combat_packet(&stance_pkt)),
            stance_golden.get("canonicalHex").and_then(|v| v.as_str()).unwrap()
        );

        // Negative control: wrong attacker ID or extra hit changes unmasked bytes.
        let wrong_src = encode_attack(2_000_001, 1_030_781, 10, 0, -71359, 258422, -3104, &[]);
        assert_ne!(
            bytes_to_hex(&canonicalize_combat_packet(&wrong_src)),
            atk_golden.get("canonicalHex").and_then(|v| v.as_str()).unwrap()
        );

        // Verify NpcInfo (0x16) canonical bytes against golden summon.NpcInfo.12006.
        let npc_golden = json
            .get("summon.NpcInfo.12006")
            .expect("summon.NpcInfo.12006 fixture");
        let cat_tmpl = crate::data_loader::NpcTemplate {
            self_id: 12006,
            display_id: None,
            kind: "Summon".to_string(),
            name: "Cat The Cat A".to_string(),
            title: "WireMystic3".to_string(),
            level: 1,
            hostile: false,
            raid_boss: false,
            base_str: 40,
            base_dex: 30,
            base_con: 43,
            base_int: 21,
            base_wit: 20,
            base_men: 10,
            p_atk: 10.0,
            p_atk_rnd: 10.0,
            p_def: 40.0,
            m_atk: 10.0,
            m_def: 30.0,
            accur: 0.0,
            evasion: 0.0,
            crit: 40.0,
            atk_spd: 257,
            cast_spd: 333,
            atk_radius: 40,
            walk_spd: 80,
            run_spd: 120,
            max_hp: 100.0,
            max_mp: 50.0,
            rev_hp: 2.0,
            rev_mp: 1.0,
            corpse_time_ms: 7000,
            radius: 9.0,
            size: 16.0,
            weapon: 0,
            shield: 0,
            armor: 0,
            reuse_time: 0,
            exp: 0.0,
            sp: 0,
            strong_type_max_hp_mul: 1.0,
            strong_type_skill_ids: Vec::new(),
            race: String::new(),
            undead: false,
            passive_damage_modifiers: Default::default(),
            passive_abnormal_mods: Default::default(),
        };
        let cat_npc = NpcInstance {
            id: 1_033_995,
            template: Arc::new(cat_tmpl),
            blueprint: None,
            head: 0,
            dead: false,
            state_run: true,
            show_summon_animation: true,
            state_attack: false,
            combat: None,
            spoil: None,
            sown: None,
            home_x: 0,
            home_y: 0,
            home_z: 0,
        };
        let cat_snap = l2_hot_world_core::EntitySnapshot {
            entity_id: 1_033_995,
            flags: FLAG_ALIVE,
            hp: 100.0,
            max_hp: 100.0,
            mp: 50.0,
            max_mp: 50.0,
            cp: 0.0,
            max_cp: 0.0,
            x: -80000.0,
            y: 240000.0,
            z: -3500.0,
            dest_x: -80000.0,
            dest_y: 240000.0,
            dest_z: -3500.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            lod_tier: 0,
        };
        let npc_pkt = build_npc_info_packet(&cat_npc, &cat_snap, true);
        assert_eq!(
            npc_pkt.len(),
            npc_golden.get("byteLen").and_then(|v| v.as_i64()).unwrap() as usize
        );
        assert_eq!(
            bytes_to_hex(&canonicalize_combat_packet(&npc_pkt)),
            npc_golden.get("canonicalHex").and_then(|v| v.as_str()).unwrap()
        );
    }

    #[test]
    fn player_selects_and_kills_gremlin_over_tcp_and_ignores_bogus_requests() {
        use crate::data_loader::{
            NpcSpawnArea, NpcSpawnCoord, NpcSpawnDef, NpcTemplate, NpcTerritoryBound, SpawnPeriod,
        };

        let fixture_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/combat_melee_golden.json");
        let fixture_json =
            crate::json::parse_json(&std::fs::read_to_string(fixture_path).unwrap()).unwrap();
        let golden_atk_hex = fixture_json
            .get("melee.Attack")
            .and_then(|v| v.get("canonicalHex"))
            .and_then(|v| v.as_str())
            .unwrap()
            .to_string();
        let golden_stance_hex = fixture_json
            .get("melee.AutoAttackStart")
            .and_then(|v| v.get("canonicalHex"))
            .and_then(|v| v.as_str())
            .unwrap()
            .to_string();

        let temp = TempDirGuard::new("melee_kill");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();

        let mut world_data = LoadedWorldData::minimal_builtin();
        let gremlin_tmpl = NpcTemplate {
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
            max_hp: 62.0,
            max_mp: 44.0,
            rev_hp: 3.16,
            rev_mp: 0.91,
            corpse_time_ms: 900,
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
        };
        let helper_tmpl = NpcTemplate {
            self_id: 7009,
            kind: "Npc".to_string(),
            name: "Newbie Helper".to_string(),
            max_hp: 100.0,
            ..gremlin_tmpl.clone()
        };
        world_data.add_test_npc(
            gremlin_tmpl,
            NpcSpawnArea {
                self_id: "ti_gremlin".to_string(),
                bounds: vec![NpcTerritoryBound {
                    loc_x: -71100,
                    loc_y: 258271,
                    min_z: -3148,
                    max_z: -3104,
                }],
                spawns: vec![NpcSpawnDef {
                    self_id: 5198,
                    name: "Gremlin".to_string(),
                    coords: vec![NpcSpawnCoord {
                        loc_x: -71100,
                        loc_y: 258271,
                        loc_z: -3104,
                        head: 0,
                    }],
                    total: 1,
                    respawn_sec: 1,
                    bias_sec: 0,
                    period: SpawnPeriod::Always,
                }],
            },
        );
        world_data.add_test_npc(
            helper_tmpl,
            NpcSpawnArea {
                self_id: "ti_helper".to_string(),
                bounds: Vec::new(),
                spawns: vec![NpcSpawnDef {
                    self_id: 7009,
                    name: "Newbie Helper".to_string(),
                    coords: vec![NpcSpawnCoord {
                        loc_x: -71126,
                        loc_y: 258428,
                        loc_z: -3104,
                        head: 32768,
                    }],
                    total: 1,
                    respawn_sec: 60,
                    bias_sec: 0,
                    period: SpawnPeriod::Always,
                }],
            },
        );

        let world_data = Arc::new(world_data);
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "").unwrap();
        let created = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "MeleeHero".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 126.4,
                max_hp: 126.4,
                mp: 38.4,
                max_mp: 38.4,
                cp: 50.56,
                max_cp: 50.56,
                loc_x: -71338,
                loc_y: 258271,
                loc_z: -3104,
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
                starter_items: vec![NewItemSpec {
                    self_id: 2369,
                    name: "Squire's Sword".to_string(),
                    amount: 1,
                    equipped: true,
                    slot: 7,
                    class1: 0,
                    class2: 0,
                }],
            })
            .unwrap();
        assert_eq!(created.id, 2_000_000);

        let store = Arc::new(Mutex::new(store));
        let admissions = SessionAdmissionBook::new();
        admissions.register("headless_1".to_string(), 111, 222, 1);

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };
        let mut server =
            GameServer::start(opts, Arc::clone(&world_data), Arc::clone(&store), admissions)
                .unwrap();
        let port = server.local_port();

        let mut client = RawClient::connect(port, [0u8; 8]);
        client
            .stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        client
            .stream
            .set_read_timeout(Some(Duration::from_secs(15)))
            .unwrap();
        send_protocol_version(&mut client, 656);
        let cipher_init = client.recv_packet();
        assert_eq!(cipher_init[0], 0x00);
        send_auth_login(&mut client, "headless_1", 111, 222);
        let _char_select = client.recv_until_opcode(0x13);
        send_char_selected(&mut client, 0);
        let _char_selected = client.recv_until_opcode(0x15);
        send_enter_world(&mut client);

        // Expect UserInfo (0x04), ItemsList (0x1b), SkillsList (0x58), and 2 NpcInfo (0x16) packets.
        let mut gremlin_info: Option<(i32, i32, i32, i32)> = None;
        let mut saw_non_attackable = false;
        for _ in 0..16 {
            let pkt = client.recv_packet();
            if pkt.first().copied() == Some(0x16) {
                let mut r = PacketReader::new(&pkt);
                let id = r.read_d().unwrap();
                let disp_id = r.read_d().unwrap();
                let attackable = r.read_d().unwrap();
                let x = r.read_d().unwrap();
                let y = r.read_d().unwrap();
                let z = r.read_d().unwrap();
                if disp_id == 1_005_198 && attackable == 1 {
                    gremlin_info = Some((id, x, y, z));
                } else if disp_id == 1_007_009 && attackable == 0 {
                    saw_non_attackable = true;
                }
                if gremlin_info.is_some() && saw_non_attackable {
                    break;
                }
            }
        }
        let (mob_id, mob_x, mob_y, mob_z) = gremlin_info.expect("attackable Gremlin NpcInfo");
        assert!(saw_non_attackable, "expected non-attackable Newbie Helper NpcInfo");

        // Bogus Attack + bogus SkillUse must be handled gracefully without disconnect.
        send_attack(&mut client, 999_999_999, -71338, 258271, -3104);
        let fail_pkt = client.recv_until_opcode(0x25);
        assert_eq!(fail_pkt[0], 0x25);
        send_skill_use(&mut client, 99_999);

        // Select Gremlin -> DestSelected (0xa6) + StatusUpdate (0x0e)
        send_action(&mut client, mob_id, mob_x, mob_y, mob_z);
        let sel_pkt = client.recv_until_opcode(0xa6);
        let mut sr = PacketReader::new(&sel_pkt);
        assert_eq!(sr.read_d().unwrap(), mob_id);
        let _status = client.recv_until_opcode(0x0e);

        // Attack Gremlin -> approach (MoveToPawn 0x60), then Attack (0x05), AutoAttackStart (0x2b), Die (0x06)
        send_attack(&mut client, mob_id, mob_x, mob_y, mob_z);
        let mut saw_attack = false;
        let mut saw_stance = false;
        let mut saw_die = false;
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline && !(saw_attack && saw_stance && saw_die) {
            let pkt = client.recv_packet();
            match pkt.first().copied() {
                Some(0x05) => {
                    if !saw_attack {
                        assert_eq!(pkt.len(), 32);
                        assert_eq!(bytes_to_hex(&canonicalize_combat_packet(&pkt)), golden_atk_hex);
                        saw_attack = true;
                    }
                }
                Some(0x2b) => {
                    if !saw_stance {
                        assert_eq!(pkt.len(), 16);
                        assert_eq!(bytes_to_hex(&canonicalize_combat_packet(&pkt)), golden_stance_hex);
                        saw_stance = true;
                    }
                }
                Some(0x06) => {
                    let mut dr = PacketReader::new(&pkt);
                    if dr.read_d().unwrap() == mob_id {
                        saw_die = true;
                    }
                }
                _ => {}
            }
        }
        assert!(saw_attack, "expected Attack (0x05) matching golden bytes");
        assert!(saw_stance, "expected AutoAttackStart (0x2b) matching golden bytes");
        assert!(saw_die, "expected Die (0x06) for slain Gremlin within 15s");
        let died_at = Instant::now();

        // Trigger AOI refresh immediately after Die via a small move; corpse must remain until decay.
        send_move_to_location(&mut client, mob_x, mob_y, mob_z, mob_x, mob_y, mob_z);

        // Verify corpse decays (DeleteObject 0x12) only after corpse time and Gremlin respawns (NpcInfo 0x16)
        let mut saw_delete = false;
        let mut saw_respawn = false;
        let respawn_deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < respawn_deadline && !(saw_delete && saw_respawn) {
            let pkt = client.recv_packet();
            match pkt.first().copied() {
                Some(0x12) => {
                    let mut dr = PacketReader::new(&pkt);
                    if dr.read_d().unwrap() == mob_id {
                        assert!(
                            died_at.elapsed() >= Duration::from_millis(250),
                            "DeleteObject (0x12) arrived too early ({:?}) before corpse decay",
                            died_at.elapsed()
                        );
                        saw_delete = true;
                    }
                }
                Some(0x16) => {
                    let mut nr = PacketReader::new(&pkt);
                    let new_id = nr.read_d().unwrap();
                    let disp_id = nr.read_d().unwrap();
                    if disp_id == 1_005_198 && new_id != mob_id {
                        saw_respawn = true;
                    }
                }
                _ => {}
            }
        }
        assert!(saw_delete, "expected DeleteObject (0x12) after corpse decay");
        assert!(saw_respawn, "expected NpcInfo (0x16) for respawned Gremlin");

        server.close();
    }

    #[test]
    fn magic_packets_match_golden_canonical_bytes() {
        use l2_c4_protocol::game_responses::{encode_magic_skill_launched, encode_skill_started};
        use l2_c4_protocol::wire::js_num_to_wire_i32;
        use l2_hot_combat_core::{calc_cast_spd, calc_skill_hit_time, calc_skill_reuse_ms};

        let fixture_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/combat_magic_golden.json");
        let raw = std::fs::read_to_string(&fixture_path).expect("read combat_magic_golden.json");
        let json = crate::json::parse_json(&raw).expect("parse combat_magic_golden.json");

        let cast_spd = calc_cast_spd(20);
        let hit_time_wire =
            js_num_to_wire_i32(calc_skill_hit_time(4000.0, cast_spd, true, false, false));
        let reuse_wire = calc_skill_reuse_ms(6000.0, cast_spd, false, 1.0, 1.0) as i32;

        let started_golden = json
            .get("magic.SkillStarted.1177")
            .expect("magic.SkillStarted.1177 fixture");
        let started_pkt = encode_skill_started(
            2_000_002,
            1_030_790,
            1177,
            1,
            hit_time_wire,
            reuse_wire,
            -90600,
            248250,
            -3568,
        );
        assert_eq!(
            started_pkt.len(),
            started_golden.get("byteLen").and_then(|v| v.as_i64()).unwrap() as usize
        );
        assert_eq!(
            bytes_to_hex(&canonicalize_combat_packet(&started_pkt)),
            started_golden
                .get("canonicalHex")
                .and_then(|v| v.as_str())
                .unwrap()
        );

        let launched_golden = json
            .get("magic.MagicSkillLaunched.1177")
            .expect("magic.MagicSkillLaunched.1177 fixture");
        let launched_pkt = encode_magic_skill_launched(2_000_002, 1177, 1, &[1_030_790]);
        assert_eq!(
            launched_pkt.len(),
            launched_golden.get("byteLen").and_then(|v| v.as_i64()).unwrap() as usize
        );
        assert_eq!(
            bytes_to_hex(&canonicalize_combat_packet(&launched_pkt)),
            launched_golden
                .get("canonicalHex")
                .and_then(|v| v.as_str())
                .unwrap()
        );

        // Negative control: wrong skill ID or caster ID fails canonical match.
        let wrong_skill = encode_skill_started(
            2_000_002,
            1_030_790,
            1216,
            1,
            hit_time_wire,
            reuse_wire,
            -90600,
            248250,
            -3568,
        );
        assert_ne!(
            bytes_to_hex(&canonicalize_combat_packet(&wrong_skill)),
            started_golden
                .get("canonicalHex")
                .and_then(|v| v.as_str())
                .unwrap()
        );
    }

    #[test]
    fn player_casts_wind_strike_over_tcp_and_matches_golden() {
        use crate::data_loader::{
            NpcSpawnArea, NpcSpawnCoord, NpcSpawnDef, NpcTemplate, SpawnPeriod,
        };

        let fixture_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/combat_magic_golden.json");
        let fixture_json =
            crate::json::parse_json(&std::fs::read_to_string(fixture_path).unwrap()).unwrap();
        let golden_started_hex = fixture_json
            .get("magic.SkillStarted.1177")
            .and_then(|v| v.get("canonicalHex"))
            .and_then(|v| v.as_str())
            .unwrap()
            .to_string();
        let golden_launched_hex = fixture_json
            .get("magic.MagicSkillLaunched.1177")
            .and_then(|v| v.get("canonicalHex"))
            .and_then(|v| v.as_str())
            .unwrap()
            .to_string();

        let temp = TempDirGuard::new("magic_cast");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();

        let mut world_data = LoadedWorldData::minimal_builtin();
        let mob_tmpl = NpcTemplate {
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
            max_hp: 62.0,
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
        };
        world_data.add_test_npc(
            mob_tmpl,
            NpcSpawnArea {
                self_id: "ti_mystic_gremlin".to_string(),
                bounds: Vec::new(),
                spawns: vec![NpcSpawnDef {
                    self_id: 5198,
                    name: "Gremlin".to_string(),
                    coords: vec![NpcSpawnCoord {
                        loc_x: -90400,
                        loc_y: 248250,
                        loc_z: -3568,
                        head: 0,
                    }],
                    total: 1,
                    respawn_sec: 10,
                    bias_sec: 0,
                    period: SpawnPeriod::Always,
                }],
            },
        );

        let world_data = Arc::new(world_data);
        store.set_world_data(Arc::clone(&world_data));

        // Provision headless_1, headless_2, then headless_3 so Mystic char_id == 2_000_002 (82841e00).
        for (idx, (acc, name, class_id)) in [
            ("headless_1", "WireChar1", 0),
            ("headless_2", "WireChar2", 53),
            ("headless_3", "WireMystic3", 10),
        ]
        .iter()
        .enumerate()
        {
            store.ensure_account(acc, "").unwrap();
            let skills = if *class_id == 10 {
                vec![NewSkillSpec {
                    self_id: 1177,
                    name: "Wind Strike".to_string(),
                    passive: false,
                    level: 1,
                }]
            } else {
                Vec::new()
            };
            let items = if *class_id == 10 {
                vec![NewItemSpec {
                    self_id: 6,
                    name: "Apprentice's Wand".to_string(),
                    amount: 1,
                    equipped: true,
                    slot: 7,
                    class1: 0,
                    class2: 0,
                }]
            } else {
                Vec::new()
            };
            let created = store
                .create_character(NewCharacterSpec {
                    username: (*acc).to_string(),
                    name: (*name).to_string(),
                    class_id: *class_id,
                    race: if *class_id == 53 { 4 } else { 0 },
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 1,
                    hp: 159.58,
                    max_hp: 159.58,
                    mp: 58.4,
                    max_mp: 58.4,
                    cp: 63.83,
                    max_cp: 63.83,
                    loc_x: -90600,
                    loc_y: 248250,
                    loc_z: -3568,
                    starter_skills: skills,
                    starter_shortcuts: Vec::new(),
                    starter_items: items,
                })
                .unwrap();
            assert_eq!(created.id, 2_000_000 + idx as i64);
        }

        let store = Arc::new(Mutex::new(store));
        let admissions = SessionAdmissionBook::new();
        admissions.register("headless_3".to_string(), 333, 444, 1);

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };
        let mut server =
            GameServer::start(opts, Arc::clone(&world_data), Arc::clone(&store), admissions)
                .unwrap();
        let port = server.local_port();

        let mut client = RawClient::connect(port, [0u8; 8]);
        client
            .stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        client
            .stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        send_protocol_version(&mut client, 656);
        let cipher_init = client.recv_packet();
        assert_eq!(cipher_init[0], 0x00);
        send_auth_login(&mut client, "headless_3", 333, 444);
        let _char_select = client.recv_until_opcode(0x13);
        send_char_selected(&mut client, 0);
        let _char_selected = client.recv_until_opcode(0x15);
        send_enter_world(&mut client);

        let mut mob_info: Option<(i32, i32, i32, i32)> = None;
        for _ in 0..16 {
            let pkt = client.recv_packet();
            if pkt.first().copied() == Some(0x16) {
                let mut r = PacketReader::new(&pkt);
                let id = r.read_d().unwrap();
                let disp_id = r.read_d().unwrap();
                let attackable = r.read_d().unwrap();
                let x = r.read_d().unwrap();
                let y = r.read_d().unwrap();
                let z = r.read_d().unwrap();
                if disp_id == 1_005_198 && attackable == 1 {
                    mob_info = Some((id, x, y, z));
                    break;
                }
            }
        }
        let (mob_id, mob_x, mob_y, mob_z) = mob_info.expect("attackable Gremlin NpcInfo");

        // Select Gremlin -> DestSelected (0xa6) + StatusUpdate (0x0e)
        send_action(&mut client, mob_id, mob_x, mob_y, mob_z);
        let sel_pkt = client.recv_until_opcode(0xa6);
        assert_eq!(PacketReader::new(&sel_pkt).read_d().unwrap(), mob_id);
        let _target_status = client.recv_until_opcode(0x0e);

        // Cast Wind Strike (1177) -> SkillStarted (0x48), MagicSkillLaunched (0x76), StatusUpdate (0x0e), Die (0x06)
        send_skill_use(&mut client, 1177);
        let mut saw_started = false;
        let mut saw_launched = false;
        let mut saw_mp_update = false;
        let mut saw_die = false;
        let deadline = Instant::now() + Duration::from_secs(7);
        while Instant::now() < deadline && !(saw_started && saw_launched && saw_mp_update && saw_die) {
            let pkt = client.recv_packet();
            match pkt.first().copied() {
                Some(0x48) => {
                    assert_eq!(pkt.len(), 48);
                    assert_eq!(
                        bytes_to_hex(&canonicalize_combat_packet(&pkt)),
                        golden_started_hex
                    );
                    saw_started = true;
                }
                Some(0x76) => {
                    assert_eq!(pkt.len(), 32);
                    assert_eq!(
                        bytes_to_hex(&canonicalize_combat_packet(&pkt)),
                        golden_launched_hex
                    );
                    saw_launched = true;
                }
                Some(0x0e) => {
                    let mut r = PacketReader::new(&pkt);
                    if r.read_d().unwrap() == 2_000_002 {
                        saw_mp_update = true;
                    }
                }
                Some(0x06) => {
                    let mut r = PacketReader::new(&pkt);
                    if r.read_d().unwrap() == mob_id {
                        saw_die = true;
                    }
                }
                _ => {}
            }
        }
        assert!(saw_started, "expected SkillStarted (0x48) matching golden bytes");
        assert!(saw_launched, "expected MagicSkillLaunched (0x76) matching golden bytes");
        assert!(saw_mp_update, "expected player MP StatusUpdate (0x0e)");
        assert!(saw_die, "expected Die (0x06) for slain Gremlin");

        server.close();
    }

    #[test]
    fn dead_player_vitals_persist_across_relogin_blocks_actions_and_revives_at_regional_destination() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = TempDirGuard::new("m2_dead_relogin");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };
        let mut server =
            GameServer::start(opts, Arc::clone(&world_data), Arc::clone(&store), admissions).unwrap();
        let port = server.local_port();
        let spawn = world_data.default_spawn_for_class(0);

        // 1. Login and enter world with a fresh Human Fighter
        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_eq!(c1.recv_packet()[0], 0x00);
        send_auth_login(&mut c1, "headless_dead", 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_create_char(&mut c1, "DeadHero", 0, 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x19);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_char_selected(&mut c1, 0);
        assert_eq!(c1.recv_packet()[0], 0x15);
        send_enter_world(&mut c1);
        let ui1 = c1.recv_packet();
        assert_eq!(ui1[0], 0x04);
        let mut ur = PacketReader::new(&ui1);
        let sx = ur.read_d().unwrap();
        let sy = ur.read_d().unwrap();
        let sz = ur.read_d().unwrap();
        let _ = ur.read_d().unwrap();
        let char_id = ur.read_d().unwrap();
        let _ = c1.recv_until_opcode(0x04); // second computed UserInfo

        // Move away from spawn so TeleportToLocation on RestartPoint is observable.
        send_move_to_location(&mut c1, sx + 120, sy + 60, sz, sx, sy, sz);
        assert_eq!(c1.recv_until_opcode(0x01)[0], 0x01);
        std::thread::sleep(Duration::from_millis(150));

        // 2. Kill the player via runtime apply_damage
        {
            let mut st_guard = server.runtime.state.lock().unwrap();
            let now_ms = st_guard.wall_clock.now_ms();
            let mut out = Vec::new();
            let dealt = apply_damage(&mut st_guard, 1_000_000, char_id as u32, 9999, now_ms, &mut out);
            assert!(dealt > 0);
            server.runtime.dispatch_outbound(out);
        }
        let die_pkt = c1.recv_until_opcode(0x06);
        assert_eq!(PacketReader::new(&die_pkt).read_d().unwrap(), char_id);

        // 3. Dead player cannot MoveToLocation, Attack, or SkillUse (ActionFailed 0x25)
        send_move_to_location(&mut c1, sx + 200, sy + 200, sz, sx, sy, sz);
        assert_eq!(c1.recv_until_opcode(0x25)[0], 0x25);
        send_attack(&mut c1, 1_000_000, sx, sy, sz);
        assert_eq!(c1.recv_until_opcode(0x25)[0], 0x25);
        send_skill_use(&mut c1, 1322);
        assert_eq!(c1.recv_until_opcode(0x25)[0], 0x25);

        // 4. Logout persists hp=0 in WorldStore
        send_logout(&mut c1);
        assert_eq!(c1.recv_until_opcode(0x7e)[0], 0x7e);
        {
            let st = store.lock().unwrap();
            let rec = st.character_by_id(i64::from(char_id)).unwrap();
            assert_eq!(rec.hp, 0.0, "dead HP must persist across logout");
        }

        // 5. Relogin keeps hp=0 from DB, emits Die, and still blocks movement
        let mut c2 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c2, 656);
        assert_eq!(c2.recv_packet()[0], 0x00);
        send_auth_login(&mut c2, "headless_dead", 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_char_selected(&mut c2, 0);
        assert_eq!(c2.recv_packet()[0], 0x15);
        send_enter_world(&mut c2);
        let relogin_ui = c2.recv_packet();
        assert_eq!(relogin_ui[0], 0x04);
        let mut rur = PacketReader::new(&relogin_ui);
        for _ in 0..5 {
            let _ = rur.read_d().unwrap();
        }
        let _ = rur.read_s().unwrap();
        for _ in 0..12 {
            let _ = rur.read_d().unwrap(); // race..max_hp
        }
        let relogin_hp = rur.read_d().unwrap();
        assert_eq!(relogin_hp, 0, "relogin UserInfo must keep persisted hp=0");
        assert_eq!(c2.recv_until_opcode(0x06)[0], 0x06);

        send_move_to_location(&mut c2, sx + 300, sy + 300, sz, sx, sy, sz);
        assert_eq!(c2.recv_until_opcode(0x25)[0], 0x25);

        // 6. Invalid RestartPoint (clan hall = 1) rejects with ActionFailed (0x25)
        let mut rp_bad = PacketWriter::new(0x6d);
        rp_bad.write_d(1);
        c2.send_packet(rp_bad.finish(false));
        assert_eq!(c2.recv_until_opcode(0x25)[0], 0x25);

        // 7. RestartPoint(0) revives at 70% max HP and teleports to the C4
        // regional gatekeeper (the dead position is on Talking Island, region
        // cell 17_25 -> ti_village + (50, 0)), not the class starter spawn.
        let mut rp_ok = PacketWriter::new(0x6d);
        rp_ok.write_d(0);
        c2.send_packet(rp_ok.finish(false));
        let su_pkt = c2.recv_until_opcode(0x0e);
        let mut sur = PacketReader::new(&su_pkt);
        assert_eq!(sur.read_d().unwrap(), char_id);
        let _attr_count = sur.read_d().unwrap();
        assert_eq!(sur.read_d().unwrap(), 0x09); // HP attr
        let revived_hp = sur.read_d().unwrap();
        let (expected_max_hp, _, _) = world_data.vitals_for(0, 1);
        assert_eq!(revived_hp, (expected_max_hp * 0.7).round() as i32);
        assert_eq!(c2.recv_until_opcode(0x07)[0], 0x07); // Revive
        let social_pkt = c2.recv_until_opcode(0x2d); // SocialAction 9 stand-up
        let mut social_reader = PacketReader::new(&social_pkt);
        assert_eq!(social_reader.read_d().unwrap(), char_id);
        assert_eq!(social_reader.read_d().unwrap(), 9);
        let tp_pkt = c2.recv_until_opcode(0x28);
        let mut tpr = PacketReader::new(&tp_pkt);
        assert_eq!(tpr.read_d().unwrap(), char_id);
        assert_eq!(tpr.read_d().unwrap(), -84058); // Talking Island gatekeeper
        assert_eq!(tpr.read_d().unwrap(), 244604);
        assert_eq!(tpr.read_d().unwrap(), -3728);
        assert_ne!((spawn.loc_x, spawn.loc_y), (-84058, 244604));
        c2.send_packet(PacketWriter::new(0x30).finish(false));
        assert_eq!(c2.recv_until_opcode(0x04)[0], 0x04); // UserInfo after Appearing (0x30)

        // 8. Positive control: revived player can now move
        send_move_to_location(&mut c2, spawn.loc_x + 40, spawn.loc_y + 20, spawn.loc_z, spawn.loc_x, spawn.loc_y, spawn.loc_z);
        assert_eq!(c2.recv_until_opcode(0x01)[0], 0x01);

        server.close();
    }

    #[test]
    fn live_death_penalty_persists_and_restart_point_clears_entitlement_over_tcp() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = TempDirGuard::new("m2_death_penalty_restart");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let admissions = SessionAdmissionBook::new();
        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };
        let mut server =
            GameServer::start(opts, Arc::clone(&world_data), Arc::clone(&store), admissions).unwrap();
        let port = server.local_port();
        let spawn = world_data.default_spawn_for_class(0);

        // 1. Login/enter world, then seed Level 10 / 55000 EXP for the death penalty.
        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_eq!(c1.recv_packet()[0], 0x00);
        send_auth_login(&mut c1, "headless_pen1", 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_create_char(&mut c1, "PenHero", 0, 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x19);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_char_selected(&mut c1, 0);
        assert_eq!(c1.recv_packet()[0], 0x15);
        send_enter_world(&mut c1);
        let ui1 = c1.recv_packet();
        assert_eq!(ui1[0], 0x04);
        let mut ur = PacketReader::new(&ui1);
        let _sx = ur.read_d().unwrap();
        let _sy = ur.read_d().unwrap();
        let _sz = ur.read_d().unwrap();
        let _ = ur.read_d().unwrap();
        let char_id = ur.read_d().unwrap();
        let char_id_i64 = i64::from(char_id);
        let _ = c1.recv_until_opcode(0x04); // second computed UserInfo
        {
            let mut db = store.lock().unwrap();
            db.record_experience(char_id_i64, 10, 55_000, 0, true).unwrap();
        }

        // 2. Lethal damage through the real damage/death path: Level 10 interval
        // 22968 * 1775 / 20000 = 2038 EXP lost (C4 v2.1 ramp), 55000 -> 52962.
        {
            let mut st_guard = server.runtime.state.lock().unwrap();
            let now_ms = st_guard.wall_clock.now_ms();
            let mut out = Vec::new();
            let dealt = apply_damage_with_stats(
                &world_data,
                &store,
                &mut st_guard,
                1_000_000,
                char_id as u32,
                9999,
                now_ms,
                &mut out,
            );
            assert!(dealt > 0);
            server.runtime.dispatch_outbound(out);
        }
        let die_pkt = c1.recv_until_opcode(0x06);
        assert_eq!(PacketReader::new(&die_pkt).read_d().unwrap(), char_id);
        {
            let db = store.lock().unwrap();
            let rec = db.character_by_id(char_id_i64).unwrap();
            assert_eq!(
                (rec.level, rec.exp),
                (10, 52_962),
                "death must apply the C4 v2.1 death penalty ramp"
            );
            let row = db
                .fetch_character_death_experience(char_id_i64)
                .unwrap()
                .expect("pending death entitlement row");
            assert!(row.pending_restoration);
            assert_eq!(row.exp_before_death, 55_000);
            assert_eq!(row.exp_lost, 2_038);
            assert_eq!(row.exp_after_death, 52_962);
        }

        // 3. RestartPoint(0) over the wire clears the pending entitlement
        // (resolutionReason=restart_to_town) without restoring EXP and
        // teleports to the C4 regional TI gatekeeper (starter spawn cell
        // 17_25 -> ti_village + (50, 0)), not to the class starter spawn.
        let mut rp = PacketWriter::new(0x6d);
        rp.write_d(0);
        c1.send_packet(rp.finish(false));
        let su_pkt = c1.recv_until_opcode(0x0e);
        assert_eq!(PacketReader::new(&su_pkt).read_d().unwrap(), char_id);
        let revive_pkt = c1.recv_until_opcode(0x07);
        assert_eq!(revive_pkt[0], 0x07);
        let social_pkt = c1.recv_until_opcode(0x2d);
        let mut social_reader = PacketReader::new(&social_pkt);
        assert_eq!(social_reader.read_d().unwrap(), char_id);
        assert_eq!(social_reader.read_d().unwrap(), 9);
        let tp_pkt = c1.recv_until_opcode(0x28);
        let mut tpr = PacketReader::new(&tp_pkt);
        assert_eq!(tpr.read_d().unwrap(), char_id);
        assert_eq!(tpr.read_d().unwrap(), -84058);
        assert_eq!(tpr.read_d().unwrap(), 244604);
        assert_eq!(tpr.read_d().unwrap(), -3728);
        assert_ne!((spawn.loc_x, spawn.loc_y), (-84058, 244604));
        c1.send_packet(PacketWriter::new(0x30).finish(false));
        let _user_info = c1.recv_until_opcode(0x04);
        {
            let db = store.lock().unwrap();
            let row = db
                .fetch_character_death_experience(char_id_i64)
                .unwrap()
                .expect("resolved death row");
            assert!(!row.pending_restoration);
            assert_eq!(row.resolution_reason, "restart_to_town");
            assert!(row.resolved_at.is_some());
            let rec = db.character_by_id(char_id_i64).unwrap();
            assert_eq!((rec.level, rec.exp), (10, 52_962));
        }

        server.close();
    }

    #[test]
    fn move_during_cast_or_swing_queues_until_action_finishes() {
        let temp = TempDirGuard::new("m6_move_queue");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        let mut world_data = LoadedWorldData::minimal_builtin();
        let gremlin = crate::data_loader::NpcTemplate {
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
            max_hp: 500.0,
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
        };
        let mystic_spawn = world_data.default_spawn_for_class(10);
        world_data.add_test_npc(
            gremlin,
            crate::data_loader::NpcSpawnArea {
                self_id: "m6_mob".to_string(),
                bounds: Vec::new(),
                spawns: vec![crate::data_loader::NpcSpawnDef {
                    self_id: 5198,
                    name: "Gremlin".to_string(),
                    coords: vec![crate::data_loader::NpcSpawnCoord {
                        loc_x: mystic_spawn.loc_x + 20,
                        loc_y: mystic_spawn.loc_y,
                        loc_z: mystic_spawn.loc_z,
                        head: 0,
                    }],
                    total: 1,
                    respawn_sec: 10,
                    bias_sec: 0,
                    period: crate::data_loader::SpawnPeriod::Always,
                }],
            },
        );
        let world_data = Arc::new(world_data);
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };
        let mut server =
            GameServer::start(opts, Arc::clone(&world_data), Arc::clone(&store), admissions).unwrap();
        let port = server.local_port();

        let mut client = RawClient::connect(port, [0u8; 8]);
        client
            .stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        send_protocol_version(&mut client, 656);
        assert_eq!(client.recv_packet()[0], 0x00);
        send_auth_login(&mut client, "headless_m6", 0, 0);
        assert_eq!(client.recv_packet()[0], 0x13);
        send_create_char(&mut client, "MoveQueueHero", 0, 0, 10);
        assert_eq!(client.recv_packet()[0], 0x19);
        assert_eq!(client.recv_packet()[0], 0x13);
        send_char_selected(&mut client, 0);
        assert_eq!(client.recv_packet()[0], 0x15);
        send_enter_world(&mut client);
        let ui = client.recv_packet();
        let mut ur = PacketReader::new(&ui);
        let sx = ur.read_d().unwrap();
        let sy = ur.read_d().unwrap();
        let sz = ur.read_d().unwrap();
        let _ = ur.read_d().unwrap();
        let player_id = ur.read_d().unwrap();
        let mob_pkt = client.recv_until_opcode(0x16);
        let mob_id = PacketReader::new(&mob_pkt).read_d().unwrap();

        send_action(&mut client, mob_id, mystic_spawn.loc_x + 20, mystic_spawn.loc_y, mystic_spawn.loc_z);
        assert_eq!(client.recv_until_opcode(0xa6)[0], 0xa6);
        assert_eq!(client.recv_until_opcode(0x0e)[0], 0x0e);

        // 1. Mid-cast MoveToLocation is blocked with ActionFailed, queues move, lets cast finish, then moves.
        send_skill_use(&mut client, 1177);
        assert_eq!(client.recv_until_opcode(0x48)[0], 0x48); // SkillStarted
        send_move_to_location(&mut client, sx + 100, sy + 50, sz, sx, sy, sz);
        assert_eq!(client.recv_until_opcode(0x25)[0], 0x25); // ActionFailed while casting
        {
            let st = server.runtime.state.lock().unwrap();
            let psnap = st.hot_world.get_entity(player_id as u32).unwrap();
            assert_eq!(
                psnap.flags & l2_hot_world_core::FLAG_MOVING,
                0,
                "player must not start moving while casting"
            );
        }

        // Wait for cast to land (0x76) and queued MoveToLocation (0x01) to fire after cast finishes.
        assert_eq!(client.recv_until_opcode(0x76)[0], 0x76);
        let move_pkt = client.recv_until_opcode(0x01);
        let mut mr = PacketReader::new(&move_pkt);
        assert_eq!(mr.read_d().unwrap(), player_id);
        assert_eq!(mr.read_d().unwrap(), sx + 100);
        assert_eq!(mr.read_d().unwrap(), sy + 50);

        // 2. Mid-swing MoveToLocation is blocked with ActionFailed, queues move, lets swing finish, then moves & cancels auto-attack.
        send_attack(&mut client, mob_id, mystic_spawn.loc_x + 20, mystic_spawn.loc_y, mystic_spawn.loc_z);
        assert_eq!(client.recv_until_opcode(0x05)[0], 0x05); // Attack swing started
        send_move_to_location(&mut client, sx + 200, sy + 80, sz, sx, sy, sz);
        assert_eq!(client.recv_until_opcode(0x25)[0], 0x25); // ActionFailed while swinging
        let move2_pkt = client.recv_until_opcode(0x01);
        let mut mr2 = PacketReader::new(&move2_pkt);
        assert_eq!(mr2.read_d().unwrap(), player_id);
        assert_eq!(mr2.read_d().unwrap(), sx + 200);
        assert_eq!(mr2.read_d().unwrap(), sy + 80);

        server.close();
    }

    #[test]
    #[ignore]
    fn bench_tick_1_and_100_players() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let spawn = world_data.default_spawn_for_class(0);

        let measure = |tag: &str, player_count: usize, moving: bool| -> f64 {
            let temp = TempDirGuard::new(tag);
            let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
            store.set_world_data(Arc::clone(&world_data));
            store.ensure_account("bench_acc", "").unwrap();

            let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
            let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
            let start_ms = WallClock::new().now_ms();
            let mut npc_world = NpcWorld::new(start_ms ^ 0x517c_c1b7_2722_0a95);
            let npc_count =
                spawn_initial_npcs(&world_data, &mut npc_world, &mut hot_world, &mut aoi_grid);
            assert!(npc_count > 25_000);

            let mut sessions = HashMap::new();
            let mut char_to_conn = HashMap::new();
            let mut last_committed_pos = HashMap::new();

            for i in 0..player_count {
                let x = spawn.loc_x + ((i % 10) as i32) * 50;
                let y = spawn.loc_y + ((i / 10) as i32) * 50;
                let z = spawn.loc_z;
                let ch = store
                    .create_character(NewCharacterSpec {
                        username: "bench_acc".to_string(),
                        name: format!("Bench{i}"),
                        class_id: 0,
                        race: 0,
                        sex: 0,
                        face: 0,
                        hair: 0,
                        hair_color: 0,
                        level: 1,
                        hp: 126.4,
                        max_hp: 126.4,
                        mp: 38.4,
                        max_mp: 38.4,
                        cp: 50.56,
                        max_cp: 50.56,
                        loc_x: x,
                        loc_y: y,
                        loc_z: z,
                        starter_items: Vec::new(),
                        starter_skills: Vec::new(),
                        starter_shortcuts: Vec::new(),
                    })
                    .unwrap_or_else(|_| {
                        // Max 7 chars per account; create fresh account per batch of 7
                        let acc = format!("bench_acc_{}", i / 7);
                        let _ = store.ensure_account(&acc, "");
                        store
                            .create_character(NewCharacterSpec {
                                username: acc,
                                name: format!("Bench{i}"),
                                class_id: 0,
                                race: 0,
                                sex: 0,
                                face: 0,
                                hair: 0,
                                hair_color: 0,
                                level: 1,
                                hp: 126.4,
                                max_hp: 126.4,
                                mp: 38.4,
                                max_mp: 38.4,
                                cp: 50.56,
                                max_cp: 50.56,
                                loc_x: x,
                                loc_y: y,
                                loc_z: z,
                                starter_items: Vec::new(),
                                starter_skills: Vec::new(),
                                starter_shortcuts: Vec::new(),
                            })
                            .unwrap()
                    });
                let (_, view) = build_user_info_and_view_with_stats(&ch, &world_data, 0, true);
                let entity_id = ch.id as u32;
                hot_world
                    .upsert_entity(EntitySpec {
                        entity_id,
                        flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                        hp: ch.hp as f32,
                        max_hp: ch.max_hp as f32,
                        mp: ch.mp as f32,
                        max_mp: ch.max_mp as f32,
                        cp: ch.cp as f32,
                        max_cp: ch.max_cp as f32,
                        hp_regen: 2.0,
                        mp_regen: 1.0,
                        cp_regen: 1.0,
                        x: x as f32,
                        y: y as f32,
                        z: z as f32,
                        move_speed: view.run_speed as f32,
                        aggro_radius: 0.0,
                        aggro_eligible_at_ms: 0,
                        lod_tier: 0,
                    })
                    .unwrap();
                if moving {
                    let _ = hot_world.set_destination(
                        entity_id,
                        (x + 20_000) as f32,
                        (y + 20_000) as f32,
                        z as f32,
                        view.run_speed as f32,
                    );
                }
                aoi_grid.upsert(entity_id, f64::from(x), f64::from(y));
                let conn_id = (i + 1) as u64;
                let mut sess = ConnSession::new([0u8; 8]);
                sess.phase = ConnPhase::InWorld;
                sess.actor = Some(view);
                sessions.insert(conn_id, sess);
                char_to_conn.insert(ch.id, conn_id);
                last_committed_pos.insert(ch.id, (x, y, z));
            }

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
                wall_clock: WallClock::new(),
                tick_count: 0,
                last_committed_pos,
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
            let mut init_out = Vec::new();
            refresh_all_aoi(&mut state, DEFAULT_AOI_RADIUS, true, &mut init_out);

            let runtime = GameRuntime {
                opts: GameServerOptions {
                    port: 0,
                    allow_direct_zero_auth: true,
                    ..GameServerOptions::default()
                },
                world_data: Arc::clone(&world_data),
                store: Arc::new(Mutex::new(store)),
                admissions: SessionAdmissionBook::new(),
                state: Mutex::new(state),
                tcp: Mutex::new(None),
                tick_stop: (Mutex::new(false), Condvar::new()),
                perf: Default::default(),
            };

            let t0 = Instant::now();
            for _ in 0..1000 {
                runtime.tick_step(BASE_DT_SEC);
            }
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
            elapsed_ms / 1000.0
        };

        let ms_1_stat = measure("bench_1_stat", 1, false);
        let ms_100_stat = measure("bench_100_stat", 100, false);
        let ms_100_mov = measure("bench_100_mov", 100, true);
        println!("bench_tick 1 stationary player:    {ms_1_stat:.3} ms/tick");
        println!("bench_tick 100 stationary players: {ms_100_stat:.3} ms/tick");
        println!("bench_tick 100 moving players:     {ms_100_mov:.3} ms/tick");
    }

    const GOLDEN_INVENTORY_GROUND_JSON: &str =
        include_str!("../../tests/fixtures/inventory_ground_golden.json");

    fn inventory_golden_entry(label: &str) -> (usize, String) {
        let root =
            crate::json::parse_json(GOLDEN_INVENTORY_GROUND_JSON).expect("parse inventory golden");
        let arr = root.as_array().expect("inventory golden array");
        let entry = arr
            .iter()
            .find(|e| e.get("label").and_then(|v| v.as_str()) == Some(label))
            .unwrap_or_else(|| panic!("missing golden label {label}"));
        let byte_len = entry
            .get("byteLen")
            .and_then(|v| v.as_i64())
            .expect("golden byteLen") as usize;
        let canonical_hex = entry
            .get("canonicalHex")
            .and_then(|v| v.as_str())
            .expect("golden canonicalHex")
            .to_string();
        (byte_len, canonical_hex)
    }

    fn assert_matches_inventory_golden(label: &str, name: &str, raw: &[u8]) {
        let (exp_len, exp_hex) = inventory_golden_entry(label);
        assert_eq!(raw.len(), exp_len, "{label}: byte length mismatch");
        assert_eq!(
            canonicalize_packet_hex(name, raw),
            exp_hex,
            "{label}: canonicalHex mismatch"
        );
    }

    #[test]
    fn inventory_ground_packets_match_golden_byte_for_byte() {
        use l2_c4_protocol::game_responses::encode_spawn_item;

        let spawn_self = encode_spawn_item(5_000_000, 1060, -81432, 243424, -3720, 1, 1);
        assert_matches_inventory_golden("drop.SpawnItem.self", "SpawnItem", &spawn_self);
        assert_matches_inventory_golden("drop.SpawnItem.arrivingPeer", "SpawnItem", &spawn_self);

        let status_load = build_self_vitals_and_load_status_update(
            2_000_000, 50.0, 126.4, 25.0, 38.4, 50.56, 50.56, 11841.0, 109020.0,
        );
        assert_matches_inventory_golden(
            "drop.StatusUpdate.curLoad",
            "StatusUpdate",
            &status_load,
        );

        // Negative control: different selfId or curLoad changes unmasked canonical bytes.
        let wrong_spawn = encode_spawn_item(5_000_000, 1061, -81432, 243424, -3720, 1, 1);
        let (_, exp_spawn_hex) = inventory_golden_entry("drop.SpawnItem.self");
        assert_ne!(canonicalize_packet_hex("SpawnItem", &wrong_spawn), exp_spawn_hex);

        let wrong_load = build_self_vitals_and_load_status_update(
            2_000_000, 50.0, 126.4, 25.0, 38.4, 50.56, 50.56, 11836.0, 109020.0,
        );
        let (_, exp_su_hex) = inventory_golden_entry("drop.StatusUpdate.curLoad");
        assert_ne!(canonicalize_packet_hex("StatusUpdate", &wrong_load), exp_su_hex);
    }

    #[test]
    fn live_inventory_ground_drop_peer_aoi_and_pickup_matches_golden_over_tcp() {
        use crate::persistence::AddItemSpec;

        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = TempDirGuard::new("inv_ground_tcp");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };
        let mut server = GameServer::start(
            opts,
            Arc::clone(&world_data),
            Arc::clone(&store),
            admissions,
        )
        .unwrap();
        let port = server.local_port();

        let drop_x = -81432;
        let drop_y = 243424;
        let drop_z = -3720;

        // Create base characters (`headless_1` human fighter, `headless_2` dwarf fighter).
        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_eq!(c1.recv_packet()[0], 0x00);
        send_auth_login(&mut c1, "headless_1", 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_create_char(&mut c1, "WireHuman1", 0, 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x19);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_logout(&mut c1);
        assert_eq!(c1.recv_until_opcode(0x7e)[0], 0x7e);

        let mut c2 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c2, 656);
        assert_eq!(c2.recv_packet()[0], 0x00);
        send_auth_login(&mut c2, "headless_2", 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_create_char(&mut c2, "WireDwarf2", 4, 0, 53);
        assert_eq!(c2.recv_packet()[0], 0x19);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_logout(&mut c2);
        assert_eq!(c2.recv_until_opcode(0x7e)[0], 0x7e);

        // Seed both characters at dropSpot and grant 5 Lesser Healing Potions (1060) to human fighter.
        let human_id = {
            let mut st = store.lock().unwrap();
            let h = st.character_by_name("WireHuman1").unwrap();
            let d = st.character_by_name("WireDwarf2").unwrap();
            st.record_location(h.id, drop_x, drop_y, drop_z, 0, true).unwrap();
            st.record_location(d.id, drop_x, drop_y, drop_z, 0, true).unwrap();
            st.add_item(
                h.id,
                AddItemSpec {
                    self_id: 1060,
                    name: "Lesser Healing Potion".to_string(),
                    amount: 5,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            h.id
        };

        // Reconnect c1 and enter world.
        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_eq!(c1.recv_packet()[0], 0x00);
        send_auth_login(&mut c1, "headless_1", 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_char_selected(&mut c1, 0);
        assert_eq!(c1.recv_packet()[0], 0x15);
        send_enter_world(&mut c1);
        assert_eq!(c1.recv_packet()[0], 0x04); // pre UserInfo
        let il_pkt = c1.recv_packet();
        assert_eq!(il_pkt[0], 0x1b); // ItemsList

        // Parse ItemsList to find objectId of Lesser Healing Potion (1060).
        let mut ir = PacketReader::new(&il_pkt);
        let _popup = ir.read_h().unwrap();
        let count = ir.read_h().unwrap() as usize;
        let mut potion_obj_id = None;
        let mut count_before = 0i32;
        for _ in 0..count {
            let _c1 = ir.read_h().unwrap();
            let obj_id = ir.read_d().unwrap();
            let self_id = ir.read_d().unwrap();
            let amount = ir.read_d().unwrap();
            let _c2 = ir.read_h().unwrap();
            let _unk1 = ir.read_h().unwrap();
            let equipped = ir.read_h().unwrap();
            let _body_part = ir.read_d().unwrap();
            let _enchant = ir.read_h().unwrap();
            let _unk2 = ir.read_h().unwrap();
            if self_id == 1060 && equipped == 0 {
                potion_obj_id = Some(obj_id);
                count_before = amount;
            }
        }
        let potion_obj_id = potion_obj_id.expect("potion 1060 in inventory");
        assert_eq!(count_before, 5);

        let recv_opcode = |client: &mut RawClient, op: u8| -> Vec<u8> {
            for _ in 0..512 {
                let pkt = client.recv_packet();
                if pkt.first().copied() == Some(op) {
                    return pkt;
                }
            }
            panic!("did not receive opcode 0x{op:02x}");
        };

        // Negative guards: bogus item id, zero drop count -> ActionFailed (0x25).
        let mut bad1 = PacketWriter::new(0x12);
        bad1.write_d(999_999_999).write_d(1).write_d(drop_x).write_d(drop_y).write_d(drop_z);
        c1.send_packet(bad1.finish(false));
        assert_eq!(recv_opcode(&mut c1, 0x25)[0], 0x25);

        let mut bad2 = PacketWriter::new(0x12);
        bad2.write_d(potion_obj_id).write_d(0).write_d(drop_x).write_d(drop_y).write_d(drop_z);
        c1.send_packet(bad2.finish(false));
        assert_eq!(recv_opcode(&mut c1, 0x25)[0], 0x25);

        // Drop 1 Lesser Healing Potion -> expect SpawnItem (0x0b) & StatusUpdate (0x0e, curLoad) matching golden.
        let mut drop_req = PacketWriter::new(0x12);
        drop_req.write_d(potion_obj_id).write_d(1).write_d(drop_x).write_d(drop_y).write_d(drop_z);
        c1.send_packet(drop_req.finish(false));

        let mut spawn1 = None;
        let mut su1 = None;
        for _ in 0..512 {
            let pkt = c1.recv_packet();
            match pkt.first().copied() {
                Some(0x0b) => spawn1 = Some(pkt),
                Some(0x0e) => su1 = Some(pkt),
                _ => {}
            }
            if spawn1.is_some() && su1.is_some() {
                break;
            }
        }
        let spawn1 = spawn1.expect("expected SpawnItem (0x0b) on drop");
        let su1 = su1.expect("expected StatusUpdate (0x0e) on drop");
        assert_matches_inventory_golden("drop.SpawnItem.self", "SpawnItem", &spawn1);
        assert_matches_inventory_golden("drop.StatusUpdate.curLoad", "StatusUpdate", &su1);

        let mut sr = PacketReader::new(&spawn1);
        let ground_obj_id = sr.read_d().unwrap();
        assert!(ground_obj_id > 0);
        assert_eq!(sr.read_d().unwrap(), 1060);

        // Arriving peer (headless_2) enters world and receives SpawnItem (0x0b) matching golden.
        let mut c2 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c2, 656);
        assert_eq!(c2.recv_packet()[0], 0x00);
        send_auth_login(&mut c2, "headless_2", 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_char_selected(&mut c2, 0);
        assert_eq!(c2.recv_packet()[0], 0x15);
        send_enter_world(&mut c2);
        let spawn2 = recv_opcode(&mut c2, 0x0b);
        assert_matches_inventory_golden("drop.SpawnItem.arrivingPeer", "SpawnItem", &spawn2);
        let mut sr2 = PacketReader::new(&spawn2);
        assert_eq!(sr2.read_d().unwrap(), ground_obj_id);

        // c1 picks up the ground item via Action (0x04) -> receives PickupItem (0x0d) and DeleteObject (0x12).
        send_action(&mut c1, ground_obj_id, drop_x, drop_y, drop_z);
        let mut saw_pickup = false;
        let mut saw_delete = false;
        for _ in 0..512 {
            let pkt = c1.recv_packet();
            match pkt.first().copied() {
                Some(0x0d) => saw_pickup = true,
                Some(0x12) => {
                    let mut dr = PacketReader::new(&pkt);
                    if dr.read_d().unwrap() == ground_obj_id {
                        saw_delete = true;
                    }
                }
                _ => {}
            }
            if saw_pickup && saw_delete {
                break;
            }
        }
        assert!(saw_pickup, "expected PickupItem (0x0d)");
        assert!(saw_delete, "expected DeleteObject (0x12)");

        // Refresh ItemsList (0x0f) and verify potion count is conserved (5) in wire and SQLite.
        c1.send_packet(PacketWriter::new(0x0f).finish(false));
        let il_after = recv_opcode(&mut c1, 0x1b);
        let mut ir2 = PacketReader::new(&il_after);
        let _ = ir2.read_h().unwrap();
        let cnt2 = ir2.read_h().unwrap() as usize;
        let mut total_after = 0i32;
        for _ in 0..cnt2 {
            let _ = ir2.read_h().unwrap();
            let _ = ir2.read_d().unwrap();
            let sid = ir2.read_d().unwrap();
            let amt = ir2.read_d().unwrap();
            let _ = ir2.read_h().unwrap();
            let _ = ir2.read_h().unwrap();
            let _ = ir2.read_h().unwrap();
            let _ = ir2.read_d().unwrap();
            let _ = ir2.read_h().unwrap();
            let _ = ir2.read_h().unwrap();
            if sid == 1060 {
                total_after += amt;
            }
        }
        assert_eq!(total_after, count_before);
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(human_id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == 1060)
                .unwrap()
                .amount,
            5
        );

        send_logout(&mut c2);
        let _ = recv_opcode(&mut c2, 0x7e);
        send_logout(&mut c1);
        let _ = recv_opcode(&mut c1, 0x7e);
        server.close();
    }

    const GOLDEN_QUESTS_AND_DIALOGS_JSON: &str =
        include_str!("../../tests/fixtures/quests_and_dialogs_golden.json");

    fn quests_golden_entry(label: &str) -> (usize, String) {
        let root =
            crate::json::parse_json(GOLDEN_QUESTS_AND_DIALOGS_JSON).expect("parse quests golden");
        let arr = root.as_array().expect("quests golden array");
        let entry = arr
            .iter()
            .find(|e| e.get("label").and_then(|v| v.as_str()) == Some(label))
            .unwrap_or_else(|| panic!("missing golden label {label}"));
        let byte_len = entry
            .get("byteLen")
            .and_then(|v| v.as_i64())
            .expect("golden byteLen") as usize;
        let canonical_hex = entry
            .get("canonicalHex")
            .and_then(|v| v.as_str())
            .expect("golden canonicalHex")
            .to_string();
        (byte_len, canonical_hex)
    }

    fn assert_matches_quests_golden(label: &str, name: &str, raw: &[u8]) {
        let (exp_len, exp_hex) = quests_golden_entry(label);
        assert_eq!(
            raw.len(),
            exp_len,
            "{label}: byte length mismatch (actual={}, expected={exp_len})",
            raw.len()
        );
        let actual_hex = canonicalize_packet_hex(name, raw);
        assert_eq!(
            actual_hex, exp_hex,
            "{label}: canonicalHex mismatch\nactual:   {actual_hex}\nexpected: {exp_hex}"
        );
    }

    fn send_html_link(client: &mut RawClient, link: &str) {
        let mut buf = vec![0x21u8];
        for code_unit in link.encode_utf16() {
            buf.extend_from_slice(&code_unit.to_le_bytes());
        }
        buf.extend_from_slice(&[0u8, 0u8]);
        client.send_packet(buf);
    }

    fn send_purchase(client: &mut RawClient, list_id: i32, items: &[(i32, i32)]) {
        let mut buf = Vec::with_capacity(9 + items.len() * 8);
        buf.push(0x1f);
        buf.extend_from_slice(&list_id.to_le_bytes());
        buf.extend_from_slice(&(items.len() as i32).to_le_bytes());
        for &(self_id, amount) in items {
            buf.extend_from_slice(&self_id.to_le_bytes());
            buf.extend_from_slice(&amount.to_le_bytes());
        }
        client.send_packet(buf);
    }

    fn send_sell(client: &mut RawClient, items: &[(i32, i32, i32)]) {
        let mut buf = Vec::with_capacity(9 + items.len() * 12);
        buf.push(0x1e);
        buf.extend_from_slice(&0i32.to_le_bytes());
        buf.extend_from_slice(&(items.len() as i32).to_le_bytes());
        for &(obj_id, self_id, amount) in items {
            buf.extend_from_slice(&obj_id.to_le_bytes());
            buf.extend_from_slice(&self_id.to_le_bytes());
            buf.extend_from_slice(&amount.to_le_bytes());
        }
        client.send_packet(buf);
    }

    #[test]
    fn quests_and_dialogs_packets_match_golden_byte_for_byte() {
        use l2_c4_protocol::economy_responses::{encode_purchase_list, encode_sell_list};
        use l2_c4_protocol::social_responses::{encode_npc_html, encode_quest_list};

        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir");

        // 1. lector.NpcHtml
        let lector_html = world_data.html_pages.get("7001").expect("7001.html");
        let npc_html_pkt = encode_npc_html(1_000_000, lector_html);
        assert_matches_quests_golden("lector.NpcHtml", "NpcHtml", &npc_html_pkt);
        let (_, exp_html_hex) = quests_golden_entry("lector.NpcHtml");
        assert_ne!(
            canonicalize_packet_hex("NpcHtml", &encode_npc_html(1_000_000, "<html><body>x</body></html>")),
            exp_html_hex
        );

        // 2. shop.PurchaseList (Lector 7001, adena=55747, listId=1)
        let entries = l2_items_core::npc_shop_buy_lists::fetch_for_npc(7001);
        let mut buy_rows = Vec::new();
        for (idx, e) in entries.iter().enumerate() {
            let sid = e.self_id as u32;
            let w = world_data.item_wire.get(&sid).expect("shop item wire");
            let bp = if (w.class1 == 0 || w.class1 == 1) && w.slot < 31 {
                f64::from(1u32 << w.slot)
            } else {
                0.0
            };
            let price = e.base_price.unwrap_or(w.price).round().max(1.0);
            buy_rows.extend_from_slice(&[
                f64::from(w.class1),
                10_000_000.0 + (idx as f64),
                f64::from(w.self_id),
                0.0,
                f64::from(w.class2),
                bp,
                0.0,
                price,
            ]);
        }
        let purchase_pkt = encode_purchase_list(55747.0, 1.0, &buy_rows);
        assert_matches_quests_golden("shop.PurchaseList", "PurchaseList", &purchase_pkt);

        // 3. shop.SellList (adena=54864, items 10, 129, 955, 1060x14, 1835x1000, 5588, 1)
        let sell_specs: [(u32, i64, i64); 7] = [
            (10, 1, 69),
            (129, 1, 700_000),
            (955, 1, 25_000),
            (1060, 14, 45),
            (1835, 1000, 3),
            (5588, 1, 1),
            (1, 1, 384),
        ];
        let mut sell_rows = Vec::new();
        for (idx, &(sid, amt, price)) in sell_specs.iter().enumerate() {
            let w = world_data.item_wire.get(&sid).expect("sell item wire");
            let bp = if (w.class1 == 0 || w.class1 == 1) && w.slot < 31 {
                f64::from(1u32 << w.slot)
            } else {
                0.0
            };
            sell_rows.extend_from_slice(&[
                f64::from(w.class1),
                4_000_000.0 + (idx as f64),
                f64::from(w.self_id),
                amt as f64,
                f64::from(w.class2),
                bp,
                price as f64,
            ]);
        }
        let sell_pkt = encode_sell_list(54864.0, &sell_rows);
        assert_matches_quests_golden("shop.SellList", "SellList", &sell_pkt);

        // 4. quest.QuestList.active258 & quest.QuestList.afterAbort
        let ql_active = encode_quest_list(&[258, 1]);
        assert_matches_quests_golden("quest.QuestList.active258", "QuestList", &ql_active);
        let (_, exp_ql_hex) = quests_golden_entry("quest.QuestList.active258");
        assert_ne!(canonicalize_packet_hex("QuestList", &encode_quest_list(&[258, 2])), exp_ql_hex);

        let ql_after = encode_quest_list(&[]);
        assert_matches_quests_golden("quest.QuestList.afterAbort", "QuestList", &ql_after);
    }

    #[test]
    fn live_quests_and_dialogs_matches_golden_over_tcp() {
        use crate::persistence::AddItemSpec;

        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = TempDirGuard::new("quests_dialogs_tcp");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };
        let mut server = GameServer::start(
            opts,
            Arc::clone(&world_data),
            Arc::clone(&store),
            admissions,
        )
        .unwrap();
        let port = server.local_port();

        let lector_x = -86385;
        let lector_y = 243267;
        let lector_z = -3717;
        let near_x = lector_x + 25;

        // Create base character WireHuman1 via live wire.
        let mut c0 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c0, 656);
        assert_eq!(c0.recv_packet()[0], 0x00);
        send_auth_login(&mut c0, "headless_1", 0, 0);
        assert_eq!(c0.recv_packet()[0], 0x13);
        send_create_char(&mut c0, "WireHuman1", 0, 0, 0);
        assert_eq!(c0.recv_packet()[0], 0x19);
        assert_eq!(c0.recv_packet()[0], 0x13);
        send_logout(&mut c0);
        assert_eq!(c0.recv_until_opcode(0x7e)[0], 0x7e);

        // Seed character near Lector (level 5) with pre-suite inventory matching golden fixture.
        let human_id = {
            let mut st = store.lock().unwrap();
            let h = st.character_by_name("WireHuman1").unwrap();
            st.record_location(h.id, near_x, lector_y, lector_z, 0, true).unwrap();
            st.record_experience(h.id, 5, 0, 0, true).unwrap();
            for (sid, name, amt, stackable) in [
                (57u32, "Adena", 55747i64, true),
                (129, "Sword of Revolution", 1, false),
                (955, "Scroll: Enchant Weapon (D)", 1, true),
                (1060, "Lesser Healing Potion", 14, true),
            ] {
                st.add_item(
                    h.id,
                    AddItemSpec {
                        self_id: sid,
                        name: name.to_string(),
                        amount: amt,
                        enchant: 0,
                        slot: 0,
                        stackable,
                    },
                )
                .unwrap();
            }
            h.id
        };

        let recv_opcode = |client: &mut RawClient, op: u8| -> Vec<u8> {
            for _ in 0..512 {
                let pkt = client.recv_packet();
                if pkt.first().copied() == Some(op) {
                    return pkt;
                }
            }
            panic!("did not receive opcode 0x{op:02x}");
        };

        let parse_items = |pkt: &[u8]| -> (i32, Vec<(i32, i32, i32, bool)>) {
            let mut r = PacketReader::new(pkt);
            let _popup = r.read_h().unwrap();
            let count = r.read_h().unwrap() as usize;
            let mut adena = 0i32;
            let mut out = Vec::with_capacity(count);
            for _ in 0..count {
                let _c1 = r.read_h().unwrap();
                let obj_id = r.read_d().unwrap();
                let self_id = r.read_d().unwrap();
                let amount = r.read_d().unwrap();
                let _c2 = r.read_h().unwrap();
                let _u1 = r.read_h().unwrap();
                let equipped = r.read_h().unwrap() != 0;
                let _bp = r.read_d().unwrap();
                let _enc = r.read_h().unwrap();
                let _u2 = r.read_h().unwrap();
                if self_id == 57 {
                    adena += amount;
                }
                out.push((obj_id, self_id, amount, equipped));
            }
            (adena, out)
        };

        // Reconnect and EnterWorld.
        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_eq!(c1.recv_packet()[0], 0x00);
        send_auth_login(&mut c1, "headless_1", 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_char_selected(&mut c1, 0);
        assert_eq!(c1.recv_packet()[0], 0x15);
        send_enter_world(&mut c1);

        let mut lector_info: Option<(i32, i32, i32, i32)> = None;
        let mut adena0 = 0i32;
        for _ in 0..256 {
            let pkt = c1.recv_packet();
            match pkt.first().copied() {
                Some(0x1b) => {
                    adena0 = parse_items(&pkt).0;
                }
                Some(0x16) => {
                    let mut r = PacketReader::new(&pkt);
                    let id = r.read_d().unwrap();
                    let disp_id = r.read_d().unwrap();
                    let _attackable = r.read_d().unwrap();
                    let x = r.read_d().unwrap();
                    let y = r.read_d().unwrap();
                    let z = r.read_d().unwrap();
                    if disp_id == 1_007_001 {
                        lector_info = Some((id, x, y, z));
                    }
                }
                _ => {}
            }
            if lector_info.is_some() && adena0 > 0 {
                break;
            }
        }
        let (lector_obj_id, lx, ly, lz) = lector_info.expect("Lector (7001) NpcInfo");
        assert_eq!(adena0, 55747);

        // Talk to Lector: first click selects, second click opens NpcHtml matching golden.
        send_action(&mut c1, lector_obj_id, lx, ly, lz);
        let _ = recv_opcode(&mut c1, 0xa6);
        let _ = recv_opcode(&mut c1, 0x0e);
        send_action(&mut c1, lector_obj_id, lx, ly, lz);
        let lector_html_pkt = recv_opcode(&mut c1, 0x0f);
        assert_matches_quests_golden("lector.NpcHtml", "NpcHtml", &lector_html_pkt);
        let _ = recv_opcode(&mut c1, 0x25);

        // A. BuyShop -> PurchaseList (0x11) matching golden
        send_html_link(&mut c1, "buy-shop npc");
        let buy_list_pkt = recv_opcode(&mut c1, 0x11);
        assert_matches_quests_golden("shop.PurchaseList", "PurchaseList", &buy_list_pkt);
        let _ = recv_opcode(&mut c1, 0x25);

        let mut pr = PacketReader::new(&buy_list_pkt);
        let _buy_adena = pr.read_d().unwrap();
        let list_id = pr.read_d().unwrap();
        let buy_cnt = pr.read_h().unwrap() as usize;
        assert_eq!(buy_cnt, 30);
        let mut cheap_self_id = 0i32;
        let mut cheap_price = i32::MAX;
        for _ in 0..buy_cnt {
            let _c1 = pr.read_h().unwrap();
            let _obj = pr.read_d().unwrap();
            let sid = pr.read_d().unwrap();
            let _amt = pr.read_d().unwrap();
            let _c2 = pr.read_h().unwrap();
            let _u1 = pr.read_h().unwrap();
            let _bp = pr.read_d().unwrap();
            let _enc = pr.read_h().unwrap();
            let _u2 = pr.read_h().unwrap();
            let _u3 = pr.read_h().unwrap();
            let price = pr.read_d().unwrap();
            if price > 0 && price < cheap_price {
                cheap_price = price;
                cheap_self_id = sid;
            }
        }
        assert_eq!(cheap_self_id, 1);
        assert_eq!(cheap_price, 883);

        // Negative buy guard (invalid listId) -> ActionFailed (0x25)
        send_purchase(&mut c1, 999_999, &[(cheap_self_id, 1)]);
        assert_eq!(recv_opcode(&mut c1, 0x25)[0], 0x25);

        // Positive buy -> ItemsList (0x1b), Adena delta = 883, Short Sword in inventory
        send_purchase(&mut c1, list_id, &[(cheap_self_id, 1)]);
        let _ = recv_opcode(&mut c1, 0x1b);
        c1.send_packet(PacketWriter::new(0x0f).finish(false));
        let inv_after_buy_pkt = recv_opcode(&mut c1, 0x1b);
        let (adena_after_buy, inv_after_buy) = parse_items(&inv_after_buy_pkt);
        assert_eq!(adena0 - adena_after_buy, cheap_price);
        let bought = inv_after_buy
            .iter()
            .find(|&&(_, sid, _, eq)| sid == cheap_self_id && !eq)
            .copied()
            .expect("bought Short Sword in inventory");

        // B. SellShop -> SellList (0x10) matching golden, then Sell (0x1e)
        send_html_link(&mut c1, "sell-shop");
        let sell_list_pkt = recv_opcode(&mut c1, 0x10);
        assert_matches_quests_golden("shop.SellList", "SellList", &sell_list_pkt);
        let _ = recv_opcode(&mut c1, 0x25);

        send_sell(&mut c1, &[(bought.0, bought.1, 1)]);
        let _ = recv_opcode(&mut c1, 0x1b);
        c1.send_packet(PacketWriter::new(0x0f).finish(false));
        let inv_after_sell_pkt = recv_opcode(&mut c1, 0x1b);
        let (adena_after_sell, _) = parse_items(&inv_after_sell_pkt);
        assert_eq!(adena_after_sell - adena_after_buy, 384);

        // C. Quest Q258 accept -> QuestList (0x80) -> QuestAbort (0x64) -> QuestList (0x80)
        send_html_link(&mut c1, "html 7001-quest");
        let q_html_pkt = recv_opcode(&mut c1, 0x0f);
        let _ = recv_opcode(&mut c1, 0x25);
        let mut qr = PacketReader::new(&q_html_pkt);
        let _ = qr.read_d().unwrap();
        let q_html = qr.read_s().unwrap();
        assert!(q_html.contains("bypass -h quest 258 start"));

        send_html_link(&mut c1, "quest 258 start");
        let _ = recv_opcode(&mut c1, 0x80);
        let _ = recv_opcode(&mut c1, 0x0f);
        let _ = recv_opcode(&mut c1, 0x25);

        c1.send_packet(vec![0x63]);
        let ql1_pkt = recv_opcode(&mut c1, 0x80);
        assert_matches_quests_golden("quest.QuestList.active258", "QuestList", &ql1_pkt);

        let mut abort_buf = Vec::with_capacity(5);
        abort_buf.push(0x64);
        abort_buf.extend_from_slice(&258i32.to_le_bytes());
        c1.send_packet(abort_buf);
        let ql2_pkt = recv_opcode(&mut c1, 0x80);
        assert_matches_quests_golden("quest.QuestList.afterAbort", "QuestList", &ql2_pkt);

        let db_rows = store.lock().unwrap().quests_for_character(human_id).unwrap();
        assert_eq!(db_rows[0].quest_id, 258);
        assert_eq!(db_rows[0].state, "created");

        send_logout(&mut c1);
        let _ = recv_opcode(&mut c1, 0x7e);
        server.close();
    }

    #[test]
    fn tick_step_applies_discrete_3s_player_regen_preserving_dot_delta_and_first_broadcast() {
        let temp = TempDirGuard::new("discrete_regen");
        let db_path = temp.path.join("world.sqlite");
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut store, _) = WorldStore::open(&db_path).expect("open store");
        let _ = store.ensure_account("headless-account-r", "");
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless-account-r".to_string(),
                name: "HeadlessRegen1".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 10,
                hp: 500.0,
                max_hp: 1000.0,
                mp: 200.0,
                max_mp: 400.0,
                cp: 100.0,
                max_cp: 200.0,
                loc_x: 83_400,
                loc_y: 147_943,
                loc_z: -3_404,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .expect("create char");
        let (_, view) = build_user_info_and_view_with_stats(&ch, &world_data, 0, true);
        let player_id = ch.id as u32;
        let npc_id = 900_001u32;

        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 500.0,
                max_hp: 1000.0,
                mp: 200.0,
                max_mp: 400.0,
                cp: 100.0,
                max_cp: 200.0,
                hp_regen: 10.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 83_400.0,
                y: 147_943.0,
                z: -3_404.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: npc_id,
                flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                hp: 500.0,
                max_hp: 1000.0,
                mp: 0.0,
                max_mp: 100.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 10.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 83_450.0,
                y: 147_943.0,
                z: -3_404.0,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();

        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.last_regen_broadcast_ms = Some(0);
        sess.actor = Some(view);
        let mut sessions = HashMap::new();
        sessions.insert(1u64, sess);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(ch.id, 1u64);
        let mut last_committed_pos = HashMap::new();
        last_committed_pos.insert(ch.id, (ch.loc_x, ch.loc_y, ch.loc_z));

        let mut sim = WorldSim::default();
        sim.manual_now_ms = Some(0);
        let runtime = GameRuntime {
            opts: GameServerOptions {
                port: 0,
                allow_direct_zero_auth: true,
                ..GameServerOptions::default()
            },
            world_data,
            store: Arc::new(Mutex::new(store)),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(WorldState {
                sim,
                sessions,
                char_to_conn,
                hot_world,
                aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
                npc_world: NpcWorld::new(0),
                ground_items: GroundItemWorld::new(),
                geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
                arena_duel: None,
                clock: MultiRateClock::new(0),
                wall_clock: WallClock::new(),
                tick_count: 0,
                last_committed_pos,
                last_checkpoint_ms: 0,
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
            }),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };

        // Step sub-3s ticks (100..2900 ms): player stays flat, NPC keeps regenerating.
        for t in (100..=2900).step_by(100) {
            runtime.state.lock().unwrap().sim.manual_now_ms = Some(t);
            runtime.tick_step(0.1);
            if t == 2500 {
                // Simulate a -31 HP poison DoT tick at 2.5s; HP drop must remain exactly 31.
                let mut st = runtime.state.lock().unwrap();
                let before = st.hot_world.get_entity(player_id).unwrap().hp;
                assert_eq!(before, 500.0, "player must not silently regen before 3s tick");
                let _ = st.hot_world.set_vitals(player_id, before - 31.0, 1000.0, 200.0, 400.0, 100.0, 200.0);
                assert_eq!(st.hot_world.get_entity(player_id).unwrap().hp, 469.0);
            }
        }
        {
            let st = runtime.state.lock().unwrap();
            assert_eq!(st.hot_world.get_entity(player_id).unwrap().hp, 469.0);
            assert!(st.hot_world.get_entity(npc_id).unwrap().hp > 528.0);
        }

        // At t = 3000 ms the very first discrete 3s regen tick fires (469 + 10*3*1.1 = 502)
        // and updates last_regen_broadcast_ms to Some(3000) without swallowing the tick.
        runtime.state.lock().unwrap().sim.manual_now_ms = Some(3000);
        runtime.tick_step(0.1);
        {
            let st = runtime.state.lock().unwrap();
            assert_eq!(st.hot_world.get_entity(player_id).unwrap().hp, 502.0);
            assert_eq!(st.sessions.get(&1).unwrap().last_regen_broadcast_ms, Some(3000));
        }
    }

    #[test]
    fn active_summon_vitals_step_discretely_at_3s_and_sync_owner() {
        let temp = TempDirGuard::new("discrete_summon_regen");
        let db_path = temp.path.join("world.sqlite");
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let (mut store, _) = WorldStore::open(&db_path).expect("open store");
        let _ = store.ensure_account("headless-account-s", "");
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless-account-s".to_string(),
                name: "HeadlessSummon1".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 40,
                hp: 1000.0,
                max_hp: 1000.0,
                mp: 500.0,
                max_mp: 500.0,
                cp: 200.0,
                max_cp: 200.0,
                loc_x: 83_400,
                loc_y: 147_943,
                loc_z: -3_404,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .expect("create char");
        let (_, view) = build_user_info_and_view_with_stats(&ch, &world_data, 0, true);
        let player_id = ch.id as u32;
        let summon_id = 900_101u32;
        let npc_id = 900_102u32;
        let tmpl = Arc::clone(world_data.npc_templates.values().next().unwrap());

        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 1000.0,
                max_hp: 1000.0,
                mp: 500.0,
                max_mp: 500.0,
                cp: 200.0,
                max_cp: 200.0,
                hp_regen: 10.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 83_400.0,
                y: 147_943.0,
                z: -3_404.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: summon_id,
                flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC | FLAG_SUMMON,
                hp: 500.0,
                max_hp: 1000.0,
                mp: 100.0,
                max_mp: 200.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 10.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 83_430.0,
                y: 147_943.0,
                z: -3_404.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: npc_id,
                flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                hp: 500.0,
                max_hp: 1000.0,
                mp: 0.0,
                max_mp: 100.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 10.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 83_460.0,
                y: 147_943.0,
                z: -3_404.0,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();

        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.last_regen_broadcast_ms = Some(0);
        sess.known_npcs.insert(summon_id);
        sess.actor = Some(view);
        let mut sessions = HashMap::new();
        sessions.insert(1u64, sess);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(ch.id, 1u64);
        let mut last_committed_pos = HashMap::new();
        last_committed_pos.insert(ch.id, (ch.loc_x, ch.loc_y, ch.loc_z));

        let mut npc_world = NpcWorld::new(0);
        npc_world.npcs.insert(
            summon_id,
            npc_world::NpcInstance {
                id: summon_id,
                template: tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 83_430,
                home_y: 147_943,
                home_z: -3_404,
            },
        );
        let mut ss = summon::SummonState::new_servitor(
            ch.id,
            1334,
            summon::SummonControlMode::Idle,
            false,
            1_000_000,
            1_000_000,
            1000,
            1000,
            0,
            0,
            0,
            -1,
            1000,
            1000,
        );
        ss.last_regen_broadcast_ms = Some(0);
        npc_world.summons.insert(summon_id, ss);
        npc_world.owner_to_summon.insert(ch.id, summon_id);

        let mut sim = WorldSim::default();
        sim.manual_now_ms = Some(0);
        let runtime = GameRuntime {
            opts: GameServerOptions {
                port: 0,
                allow_direct_zero_auth: true,
                ..GameServerOptions::default()
            },
            world_data,
            store: Arc::new(Mutex::new(store)),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(WorldState {
                sim,
                sessions,
                char_to_conn,
                hot_world,
                aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
                npc_world,
                ground_items: GroundItemWorld::new(),
                geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
                arena_duel: None,
                clock: MultiRateClock::new(0),
                wall_clock: WallClock::new(),
                tick_count: 0,
                last_committed_pos,
                last_checkpoint_ms: 0,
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
            }),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };

        // Sub-3s: summon stays flat while normal NPC keeps regenerating continuously.
        for t in (100..=2900).step_by(100) {
            runtime.state.lock().unwrap().sim.manual_now_ms = Some(t);
            runtime.tick_step(0.1);
            if t == 2500 {
                let mut st = runtime.state.lock().unwrap();
                let before = st.hot_world.get_entity(summon_id).unwrap().hp;
                assert_eq!(before, 500.0, "summon must not silently regen before 3s tick");
                let _ = st
                    .hot_world
                    .set_vitals(summon_id, before - 31.0, 1000.0, 100.0, 200.0, 0.0, 0.0);
                assert_eq!(st.hot_world.get_entity(summon_id).unwrap().hp, 469.0);
            }
        }
        {
            let st = runtime.state.lock().unwrap();
            assert_eq!(st.hot_world.get_entity(summon_id).unwrap().hp, 469.0);
            assert!(st.hot_world.get_entity(npc_id).unwrap().hp > 528.0);
            assert_eq!(
                st.npc_world.summons.get(&summon_id).unwrap().last_regen_broadcast_ms,
                Some(0)
            );
        }

        // At t = 3000 ms, discrete summon regen fires with NPC x1.0 scaling (469 + 10*3 = 499).
        runtime.state.lock().unwrap().sim.manual_now_ms = Some(3000);
        runtime.tick_step(0.1);
        {
            let st = runtime.state.lock().unwrap();
            assert_eq!(st.hot_world.get_entity(summon_id).unwrap().hp, 499.0);
            assert_eq!(
                st.npc_world.summons.get(&summon_id).unwrap().last_regen_broadcast_ms,
                Some(3000)
            );
        }

        // Verify the owner receives both StatusUpdate (0x0e) and PetStatusUpdate (0xb5)
        // when the next discrete 3s tick changes summon vitals, and nothing sub-3s.
        let mut st = runtime.state.lock().unwrap();
        let mut sub_out = Vec::new();
        GameRuntime::step_discrete_summon_regen(&mut st, 5999, 3000, &mut sub_out);
        assert!(sub_out.is_empty(), "sub-3s call must emit no summon regen packets");
        assert_eq!(st.hot_world.get_entity(summon_id).unwrap().hp, 499.0);

        let mut due_out = Vec::new();
        GameRuntime::step_discrete_summon_regen(&mut st, 6000, 3000, &mut due_out);
        assert_eq!(st.hot_world.get_entity(summon_id).unwrap().hp, 529.0);
        let opcodes: Vec<u8> = due_out
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(1, framed) => {
                    let body = unframe_body(framed).ok()?;
                    body.first().copied()
                }
                _ => None,
            })
            .collect();
        assert!(opcodes.contains(&0x0e), "expected StatusUpdate (0x0e), got {opcodes:?}");
        assert!(opcodes.contains(&0xb5), "expected PetStatusUpdate (0xb5), got {opcodes:?}");
        assert!(!opcodes.contains(&0xb1), "vital-only regen must not emit PetInfo (0xb1), got {opcodes:?}");
    }

    #[test]
    fn collect_ending_siege_clans_includes_displaced_former_and_original_owners() {
        let mk_castle = |id: u32, owner: Option<i64>, regs: Vec<(i64, String)>| siege::CastleState {
            id,
            name: format!("Castle{id}"),
            starts_at: 0,
            ends_at: 100,
            active: true,
            owner_clan_id: owner,
            attacker_clan_id: None,
            tax_percent: 0,
            treasury: 0,
            registrations: regs,
            score: 0.0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            interval_ms: 86_400_000,
            lead_ms: 3_600_000,
            duration_ms: 7_200_000,
            route: None,
            route_requested: false,
        };
        let sieges = vec![
            mk_castle(
                1,
                Some(200),
                vec![
                    (300, "attack".to_string()),
                    (0, "invalid".to_string()),
                    (200, "attack".to_string()),
                ],
            ),
            mk_castle(2, Some(888), vec![(777, "attack".to_string())]),
        ];
        let mut siege_runtime = siege::SiegeRuntimeState::default();
        siege_runtime.former_owners.insert(1, vec![400, 401, 0, -5, 200]);
        siege_runtime.former_owners.insert(2, vec![998]);
        siege_runtime.original_owners.insert(1, 500);
        siege_runtime.original_owners.insert(2, 997);
        let owner_changes = vec![(1, 100, 200), (1, 0, 200), (2, 999, 888)];

        assert!(collect_ending_siege_clans(&sieges, &siege_runtime, &[], &owner_changes).is_empty());
        assert_eq!(
            collect_ending_siege_clans(&sieges, &siege_runtime, &[1], &owner_changes),
            vec![100, 200, 300, 400, 401, 500]
        );
    }
}
