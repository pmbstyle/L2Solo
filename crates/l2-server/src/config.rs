#![forbid(unsafe_code)]
//! Pure-std INI parser and layered server configuration for `l2-server`.
//!
//! Mirrors the layering order in `src/Global.js`:
//! 1. Base `default.ini`
//! 2. `L2NODE_SHARED_CONFIG_FILE` (when set and non-empty)
//! 3. `local.ini` next to `default.ini` (only when `L2NODE_CONFIG_FILE` is unset/empty)
//! 4. `L2NODE_CONFIG_FILE` (when set and non-empty)
//! 5. Explicit [`CliOverrides`]

use std::collections::BTreeMap;
use std::env;
use std::fmt;
use std::fs;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

/// Maximum player level permitted in Chronicle 4.
pub const C4_MAX_LEVEL: u32 = 78;

/// Default simulation tick rate matching `l2_hot_world_core::BASE_HZ`.
pub const DEFAULT_TICK_HZ: u32 = 32;

/// Environment variable enabling bounded accelerated world time for QA/living-world runs.
///
/// Unset or `1` keeps the server in real time (the default); values are clamped to
/// `[1.0, 100.0]` by `l2_sim_clock`.
pub const WORLD_TIME_SCALE_ENV: &str = "L2NODE_WORLD_TIME_SCALE";

/// Resolve a raw `L2NODE_WORLD_TIME_SCALE` value.
///
/// Unset, empty, non-numeric, or non-finite values disable acceleration (1.0);
/// valid values are clamped to the supported `[1.0, 100.0]` range.
pub fn parse_world_time_scale(raw: Option<&str>) -> f64 {
    let Some(raw) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return l2_sim_clock::MIN_WALL_TIME_SCALE;
    };
    match raw.parse::<f64>() {
        Ok(value) => l2_sim_clock::clamp_wall_time_scale(value),
        Err(_) => l2_sim_clock::MIN_WALL_TIME_SCALE,
    }
}

/// Error returned while reading, parsing, or validating server configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    Io {
        path: PathBuf,
        message: String,
    },
    InvalidValue {
        section: String,
        key: String,
        value: String,
        reason: String,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, message } => {
                write!(f, "failed to read config '{}': {}", path.display(), message)
            }
            Self::InvalidValue {
                section,
                key,
                value,
                reason,
            } => {
                write!(
                    f,
                    "invalid config [{}] {} = {:?}: {}",
                    section, key, value, reason
                )
            }
        }
    }
}

impl std::error::Error for ConfigError {}

/// Explicit CLI overrides applied after all INI layers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CliOverrides {
    pub auth_host: Option<String>,
    pub auth_port: Option<u16>,
    pub observer_port: Option<u16>,
    pub game_host: Option<String>,
    pub game_port: Option<u16>,
    pub advertised_ip: Option<[u8; 4]>,
    pub data_dir: Option<PathBuf>,
    pub db_path: Option<PathBuf>,
    pub auto_create: Option<bool>,
    pub allow_direct_zero_auth: Option<bool>,
    pub exit_on_stdin_eof: Option<bool>,
    pub ready_file: Option<PathBuf>,
    pub status_file: Option<PathBuf>,
}

/// Login/Auth server configuration (`[AuthServer]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthConfig {
    pub hostname: String,
    pub port: u16,
    pub protocol: i32,
    pub blowfish_key: String,
    pub auto_create: bool,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            hostname: "127.0.0.1".to_string(),
            port: 2106,
            protocol: 0xc621,
            blowfish_key: "_;5.]94-31==-%xT!^[$".to_string(),
            auto_create: true,
        }
    }
}

/// Game server configuration (`[GameServer]` + `[General] protocol`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameConfig {
    pub hostname: String,
    pub advertised_ip: [u8; 4],
    pub port: u16,
    pub server_id: u8,
    pub max_online: i16,
    pub pvp: bool,
    pub protocol: i32,
    pub xor_key: [u8; 8],
    pub allow_direct_zero_auth: bool,
    /// `[GameServer] playerWarehouseSlots`: optional legacy flat personal
    /// warehouse capacity override (1..=1000, matching pre-cutover JS).
    /// `None` (blank/unset in INI) uses the C4 race/Expand Storage formula.
    pub player_warehouse_slots: Option<u16>,
    /// `[GameServer] buffLimit`: maximum counted buffs (default `20`).
    /// Canonical C4 protocol 656 uses `buffLimit = 20`, `debuffReservedSlots = 0`;
    /// valid integers are clamped to `1..=30` with `buffLimit + debuffReservedSlots <= 30`
    /// (`SELF_PACKET_LIMIT`). The C4 party UI window (`PARTY_PACKET_LIMIT`) stays `20`.
    pub buff_limit: usize,
    /// `[GameServer] debuffReservedSlots`: debuff slots reserved beyond
    /// `buffLimit` inside the 30-slot self packet (default `0`).
    pub debuff_reserved_slots: usize,
}

impl GameConfig {
    /// Returns the normalized [`l2_hot_combat_core::EffectSlotLimits`].
    #[inline]
    pub fn effect_slot_limits(&self) -> l2_hot_combat_core::EffectSlotLimits {
        l2_hot_combat_core::EffectSlotLimits::clamped(self.buff_limit, self.debuff_reserved_slots)
    }
}

impl Default for GameConfig {
    fn default() -> Self {
        Self {
            hostname: "127.0.0.1".to_string(),
            advertised_ip: [127, 0, 0, 1],
            port: 7777,
            server_id: 1,
            max_online: 1000,
            pvp: false,
            protocol: 656,
            xor_key: [0u8; 8],
            allow_direct_zero_auth: false,
            player_warehouse_slots: None,
            buff_limit: l2_hot_combat_core::BUFF_LIMIT,
            debuff_reserved_slots: l2_hot_combat_core::DEBUFF_RESERVED_SLOTS,
        }
    }
}

/// General gameplay and rate settings (`[General]`).
#[derive(Debug, Clone, PartialEq)]
pub struct GeneralConfig {
    pub max_level: u32,
    pub progression_preset: String,
    pub exp_rate: f64,
    pub sp_rate: f64,
    pub adena_rate: f64,
    pub drop_rate: f64,
    pub spoil_rate: f64,
    /// `[General] epicDropChanceRate`: independent rate for epic jewelry drops
    /// (C4 base chance 30%); not scaled by the progression preset.
    pub epic_drop_rate: f64,
    /// `[General] questRewardRate`: base multiplier for quest EXP/SP/Adena
    /// rewards (scaled by the progression preset like `ProgressionRates`).
    /// Per-type overrides (`questExpRate`, `questSpRate`, `questAdenaRate`)
    /// fall back to this value when unset; blank INI values are treated as
    /// absent by `get_opt`, so the default 1.0 applies.
    pub quest_reward_rate: f64,
    /// `[General] questExpRate`: overrides `questRewardRate` for quest EXP.
    pub quest_exp_rate: Option<f64>,
    /// `[General] questSpRate`: overrides `questRewardRate` for quest SP.
    pub quest_sp_rate: Option<f64>,
    /// `[General] questAdenaRate`: overrides `questRewardRate` for quest
    /// Adena (item 57); when absent the shared `questRewardRate` applies
    /// (JS `questAdenaRate ?? questRewardRate`). A blank INI value is treated
    /// as absent and falls back to `questRewardRate` (pre-cutover JS
    /// `numberOr('')` instead falls back to 1; see the gap report).
    pub quest_adena_rate: Option<f64>,
    /// `[General] pkDeathDropChance`: C4 global PK death-drop gate (0..=1, default 1.0;
    /// each eligible item rolls its own karma-scaled C4 rate).
    pub pk_death_drop_chance: f64,
    /// `[General] playerRateDrop`: non-karma NPC-kill item drop chance % (0..=100, default 1).
    pub player_rate_drop: f64,
    /// `[General] playerDropLimit`: max items dropped per non-karma NPC death (default 5).
    pub player_drop_limit: usize,
    /// `[General] newbieRewardPolicy`: `strict` (default), `grant` or `always`.
    pub newbie_reward_policy: String,
    /// `[General] showMonsterLevel`: appends `Lv <n> [@]` to untitled attackable NPCs.
    pub show_monster_level: bool,
    /// `[General] raidBossBalance`: optional 0.75x scaling for raid boss and minion templates
    /// (default `false` preserves raw C4 overlay stats).
    pub raid_boss_balance: bool,
    /// `[General] raidMinionRespawnSec`: respawn delay (seconds) for slain raid-boss minions
    /// while their boss stays alive (default `300` seconds = 5 minutes).
    pub raid_minion_respawn_sec: u32,
    /// `[General] autoLearnSkills`: temporary opt-in shortcut that auto-grants eligible C4
    /// class skills on level-up, class change, and EnterWorld (default `false` = canonical C4).
    pub auto_learn_skills: bool,
    /// `[General] autoClassMaster`: temporary opt-in shortcut exposing `.class` and the
    /// `auto-class-master` menu at Lv 20/40/76 without quests (default `false` = canonical C4).
    pub auto_class_master: bool,
    /// `[General] petFeedIntervalMs`: C4 pet hunger tick cadence (default `10_000` ms).
    pub pet_feed_interval_ms: u64,
    /// `[General] petStarvationGraceMs`: grace duration at `fed == 0` before pet leaves (default `60_000` ms).
    pub pet_starvation_grace_ms: u64,
    /// `[General] petCorpseVanishMs`: C4 dead pet corpse persistence window before permanent vanish
    /// (default `1_200_000` ms = 20 minutes).
    pub pet_corpse_vanish_ms: u64,
    /// `[General] epochOffsetMs`: optional signed epoch offset in ms (default `0`).
    /// Used by isolated tests to position the wall clock inside C4 UTC windows without altering rules.
    pub epoch_offset_ms: i64,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            max_level: C4_MAX_LEVEL,
            progression_preset: "x1".to_string(),
            exp_rate: 1.0,
            sp_rate: 1.0,
            adena_rate: 1.0,
            drop_rate: 1.0,
            spoil_rate: 1.0,
            epic_drop_rate: 1.0,
            quest_reward_rate: 1.0,
            quest_exp_rate: None,
            quest_sp_rate: None,
            quest_adena_rate: None,
            pk_death_drop_chance: l2_cold_world_core::pk_drop::C4_PK_DROP_DEFAULT_CHANCE,
            player_rate_drop: l2_c4_rules_core::DEFAULT_PLAYER_RATE_DROP_PCT,
            player_drop_limit: l2_c4_rules_core::DEFAULT_PLAYER_DROP_LIMIT,
            newbie_reward_policy: "strict".to_string(),
            show_monster_level: true,
            raid_boss_balance: false,
            raid_minion_respawn_sec: 300,
            auto_learn_skills: false,
            auto_class_master: false,
            pet_feed_interval_ms: 10_000,
            pet_starvation_grace_ms: 300_000,
            pet_corpse_vanish_ms: l2_c4_rules_core::pet_rules::PET_CORPSE_VANISH_MS,
            epoch_offset_ms: 0,
        }
    }
}

impl GeneralConfig {
    /// Effective quest EXP rate (`ProgressionRates.questExp` base before preset):
    /// `questExpRate ?? questRewardRate`.
    #[inline]
    pub fn resolved_quest_exp_rate(&self) -> f64 {
        self.quest_exp_rate.unwrap_or(self.quest_reward_rate)
    }

    /// Effective quest SP rate (`ProgressionRates.questSp` base before preset):
    /// `questSpRate ?? questRewardRate`.
    #[inline]
    pub fn resolved_quest_sp_rate(&self) -> f64 {
        self.quest_sp_rate.unwrap_or(self.quest_reward_rate)
    }

    /// Effective quest Adena rate (`ProgressionRates.questAdena` base before
    /// preset): `questAdenaRate ?? questRewardRate`.
    #[inline]
    pub fn resolved_quest_adena_rate(&self) -> f64 {
        self.quest_adena_rate.unwrap_or(self.quest_reward_rate)
    }
}

/// Staged progression settings (`[Progression]`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProgressionConfig {
    /// Optional stage cap; when omitted the effective cap is `General.maxLevel`.
    pub content_cap: Option<u32>,
}

/// Persistence storage settings (`[Database]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageConfig {
    pub db_path: PathBuf,
    pub checkpoint_interval_ms: u64,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            db_path: PathBuf::from("tmp/nodel2.sqlite"),
            checkpoint_interval_ms: 5000,
        }
    }
}

/// Process runtime parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeConfig {
    pub data_dir: PathBuf,
    pub ready_file: Option<PathBuf>,
    /// Optional atomic launcher status file (`--status-file`):
    /// `{bots, players, capacity, updatedAt}` refreshed every ~2 s.
    pub status_file: Option<PathBuf>,
    pub exit_on_stdin_eof: bool,
    pub tick_hz: u32,
    /// Bounded world time acceleration factor (`1.0` = real time / off).
    ///
    /// Set from `L2NODE_WORLD_TIME_SCALE` (or `[General] worldTimeScale`) for
    /// accelerated living-world QA runs; the default keeps tests and live play in
    /// real time.
    pub world_time_scale: f64,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            data_dir: PathBuf::from("data"),
            ready_file: None,
            status_file: None,
            exit_on_stdin_eof: false,
            tick_hz: DEFAULT_TICK_HZ,
            world_time_scale: l2_sim_clock::MIN_WALL_TIME_SCALE,
        }
    }
}

/// WorldObserver HTTP settings (`[WorldObserver]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObserverConfig {
    pub enabled: bool,
    pub hostname: String,
    pub port: u16,
    /// Directory containing the observer static front-end assets (`src/WorldObserver/public`).
    pub static_dir: PathBuf,
}

impl Default for ObserverConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hostname: "127.0.0.1".to_string(),
            port: 8088,
            static_dir: PathBuf::from("src/WorldObserver/public"),
        }
    }
}

#[cfg(feature = "bots")]
pub(crate) mod open_router;
#[cfg(feature = "bots")]
pub(crate) mod management;

/// Autonomous bot population settings (`[BotPopulation]`).
#[derive(Debug, Clone, PartialEq)]
pub struct BotPopulationConfig {
    #[cfg(feature = "bots")]
    pub inference: Option<std::sync::Arc<open_router::Settings>>,
    pub enabled: bool,
    pub speech_language: String,
    pub global_chat_enabled: bool,
    pub chat_reactions_enabled: bool,
    pub chat_reaction_chance: f64,
    pub global_chat_chance: f64,
    pub global_chat_important_chance: f64,
    pub global_chat_min_interval_ms: u64,
    pub global_chat_topic_interval_ms: u64,
    pub market_trade_chat_enabled: bool,
    pub market_trade_chat_interval_ms: u64,
    pub market_trade_chat_global_min_interval_ms: u64,
    pub clan_chat_enabled: bool,
    pub clan_chat_min_interval_ms: u64,
    pub background_resolver_enabled: bool,
    pub background_party_enabled: bool,
    /// Formation target. Existing C4 rosters can have up to nine members.
    pub party_max_size: u8,
    pub opportunistic_raids_enabled: bool,
    pub opportunistic_raid_alive_fraction: f64,
    pub opportunistic_raid_interval_ms: u64,
    pub opportunistic_raid_member_cooldown_ms: u64,
    pub opportunistic_raid_max_parties: u32,
    pub opportunistic_raid_max_fight_seconds: f64,
    pub opportunistic_raid_shot_reserve: f64,
    pub opportunistic_raid_expedition_ms: u64,
    pub static_shots_disabled: bool,
    pub static_buyers_disabled: bool,
    pub developer_diagnostics: bool,
    pub decision_trace: bool,
    pub knowledge_errors_enabled: bool,
    pub pvp_aggression: f64,
    pub cold_competition_actions_enabled: bool,
    pub cold_competition_conflicts_enabled: bool,
    pub cold_competition_pvp_enabled: bool,
    /// Optional cap on how many bots the native population may create from the seed plan.
    pub max_bots: u32,
    /// Bots seeded per starting race in each population wave (`starterBotsPerRace`).
    pub starter_bots_per_race: u32,
    /// Hard ceiling on live bot actors (`maxPlayingPopulation`).
    pub max_playing_population: u32,
    /// Player proximity that promotes cold bots into hot actors.
    pub activation_radius: f64,
    pub cooldown_radius: f64,
    pub cooldown_grace_ms: u64,
    /// Maximum births queued at once within an admitted wave (`generatedColdBatchSize`).
    pub generated_cold_batch_size: u32,
    /// Weighted base-class mix (`classMix`, e.g. `humanFighter:18,dwarf:12`).
    pub class_mix: String,
}

impl BotPopulationConfig {
    /// The launcher sets maxPlayingPopulation. Some lab scenarios also reserve
    /// slots by explicitly limiting the number of generated characters.
    pub(crate) fn seed_limit(&self) -> u32 {
        self.max_playing_population.min(self.max_bots)
    }
}

impl Default for BotPopulationConfig {
    fn default() -> Self {
        Self {
            #[cfg(feature = "bots")]
            inference: None,
            enabled: true,
            speech_language: "en".into(),
            global_chat_enabled: true,
            chat_reactions_enabled: true,
            chat_reaction_chance: 0.45,
            global_chat_chance: 0.015,
            global_chat_important_chance: 0.25,
            global_chat_min_interval_ms: 18_000,
            global_chat_topic_interval_ms: 120_000,
            market_trade_chat_enabled: true,
            market_trade_chat_interval_ms: 480_000,
            market_trade_chat_global_min_interval_ms: 100_000,
            clan_chat_enabled: true,
            clan_chat_min_interval_ms: 15_000,
            background_resolver_enabled: true,
            background_party_enabled: true,
            party_max_size: 5,
            opportunistic_raids_enabled: true,
            opportunistic_raid_alive_fraction: 0.5,
            opportunistic_raid_interval_ms: 900_000,
            opportunistic_raid_member_cooldown_ms: 1_800_000,
            opportunistic_raid_max_parties: 2,
            opportunistic_raid_max_fight_seconds: 720.0,
            opportunistic_raid_shot_reserve: 1.3,
            opportunistic_raid_expedition_ms: 2_700_000,
            static_shots_disabled: false,
            static_buyers_disabled: false,
            developer_diagnostics: false,
            decision_trace: false,
            knowledge_errors_enabled: true,
            pvp_aggression: 0.5,
            cold_competition_actions_enabled: true,
            cold_competition_conflicts_enabled: true,
            cold_competition_pvp_enabled: true,
            max_bots: u32::MAX,
            starter_bots_per_race: 30,
            max_playing_population: 1700,
            activation_radius: 7600.0,
            cooldown_radius: 9000.0,
            cooldown_grace_ms: 120_000,
            generated_cold_batch_size: 50,
            class_mix: "humanFighter:18,humanMystic:4,elfFighter:16,elfMystic:6,darkFighter:17,darkMystic:6,orcFighter:16,orcMystic:5,dwarf:12".to_string(),
        }
    }
}

/// Autonomous clan simulation settings (`[ClanSimulation]`).
#[derive(Debug, Clone, PartialEq)]
pub struct ClanSimulationConfig {
    #[cfg(feature = "bots")]
    pub management: management::Management,
    pub enabled: bool,
    pub operation_min_members: u8,
    pub operation_max_members: u8,
    pub operation_max_target_level_gap: i32,
    pub founder_min_level: u32,
    pub founder_top_share: f64,
    pub founder_min_party_history: u32,
    pub existing_clan_suitability_threshold: f64,
    pub resolve_batch_size: u32,
    pub founder_quorum: u32,
    pub max_bot_clans: u32,
    pub max_bot_member_share: f64,
    pub resolve_interval_ms: u64,
}

impl Default for ClanSimulationConfig {
    fn default() -> Self {
        Self {
            #[cfg(feature = "bots")]
            management: management::Management::default(),
            enabled: true,
            operation_min_members: 3,
            operation_max_members: 9,
            operation_max_target_level_gap: 5,
            founder_min_level: 20,
            founder_top_share: 0.05,
            founder_min_party_history: 1,
            existing_clan_suitability_threshold: 0.55,
            resolve_batch_size: 16,
            founder_quorum: 5,
            max_bot_clans: 40,
            max_bot_member_share: 0.70,
            resolve_interval_ms: 60_000,
        }
    }
}

/// Castle siege settings (`[Sieges]`).
#[derive(Debug, Clone, PartialEq)]
pub struct SiegesConfig {
    pub enabled: bool,
    pub bot_sieges: bool,
    pub first_start_at: String,
    pub interval_days: f64,
    pub registration_lead_minutes: f64,
    pub duration_minutes: f64,
    /// Per-castle `*FirstStartAt` overrides keyed by lowercase castle name.
    pub castle_first_start_at: BTreeMap<String, String>,
    /// `[Sieges] doorHpScale`: multiplier applied when initializing castle doors (default `1.0`).
    pub door_hp_scale: f64,
    /// `[Sieges] sealCastMs`: optional override for Seal of Ruler (246) cast time in ms
    /// (`0` = canonical C4 180,000 ms static cast).
    pub seal_cast_ms: u64,
}

impl Default for SiegesConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            bot_sieges: true,
            first_start_at: String::new(),
            interval_days: 14.0,
            registration_lead_minutes: 1440.0,
            duration_minutes: 120.0,
            castle_first_start_at: BTreeMap::new(),
            door_hp_scale: l2_siege_core::rules::DEFAULT_SIEGE_DOOR_HP_SCALE,
            seal_cast_ms: 0,
        }
    }
}

/// Clan war settings (`[ClanWars]`).
#[derive(Debug, Clone, PartialEq)]
pub struct ClanWarsConfig {
    pub enabled: bool,
    pub hostility_threshold: f64,
    pub min_harm_episodes: u32,
    pub review_ms: i64,
    pub intel_ttl_ms: i64,
    pub operation_ms: i64,
    pub operation_cooldown_ms: i64,
    pub quiet_withdraw_ms: i64,
    pub redeclare_cooldown_ms: i64,
    pub loss_window_ms: i64,
    pub counterattack_cooldown_ms: i64,
    pub min_members: usize,
    pub max_members: usize,
    pub max_active_operations: usize,
}

impl Default for ClanWarsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hostility_threshold: 25.0,
            min_harm_episodes: 3,
            review_ms: 60_000,
            intel_ttl_ms: 900_000,
            operation_ms: 900_000,
            operation_cooldown_ms: 600_000,
            quiet_withdraw_ms: 3_600_000,
            redeclare_cooldown_ms: 21_600_000,
            loss_window_ms: 3_600_000,
            counterattack_cooldown_ms: 120_000,
            min_members: 3,
            max_members: 9,
            max_active_operations: 4,
        }
    }
}

/// Seven Signs settings (`[SevenSigns]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SevenSignsConfig {
    pub enabled: bool,
    pub bot_participation: bool,
    pub restrict_dungeons: bool,
    pub castle_rules: bool,
    pub change_hour: u8,
    pub phase_minutes: u32,
    pub dawn_fee: i64,
    pub max_contribution: i64,
    pub festival_min_players: u8,
    pub mammon_minutes: u32,
}

impl Default for SevenSignsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            bot_participation: true,
            restrict_dungeons: true,
            castle_rules: true,
            change_hour: 18,
            phase_minutes: 0,
            dawn_fee: 50000,
            max_contribution: 1_000_000,
            festival_min_players: 5,
            mammon_minutes: 30,
        }
    }
}

/// Grand Olympiad settings (`[Olympiad]`, canonical C4 defaults).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OlympiadConfig {
    pub window_start_hour: i64,
    pub window_end_hour: i64,
    pub pre_notice_seconds: i64,
    pub prep_seconds: i64,
    pub match_seconds: i64,
    pub min_participants: usize,
    /// When `0` (default), weekly `+3` bonus fires every `7` calendar days.
    /// When `> 0`, accelerates each weekly bonus step for isolated tests.
    pub week_seconds: i64,
    /// When `0` (default), Olympiad cycles use real UTC monthly boundaries.
    /// When `> 0`, accelerates cycle rollover duration for isolated tests.
    pub cycle_seconds: i64,
}

impl Default for OlympiadConfig {
    fn default() -> Self {
        Self {
            window_start_hour: 20,
            window_end_hour: 24,
            pre_notice_seconds: l2_siege_core::olympiad::OLYMPIAD_PRE_NOTICE_SECONDS,
            prep_seconds: l2_siege_core::olympiad::OLYMPIAD_PREP_SECONDS,
            match_seconds: l2_siege_core::olympiad::OLYMPIAD_MATCH_SECONDS,
            min_participants: l2_siege_core::olympiad::OLYMPIAD_MIN_PARTICIPANTS,
            week_seconds: 0,
            cycle_seconds: 0,
        }
    }
}

/// Complete typed server configuration./// Optional `[Rift]` settings with C4 defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiftConfig {
    pub room_duration_seconds: i64,
    pub max_rotations: u32,
}

impl Default for RiftConfig {
    fn default() -> Self {
        Self {
            room_duration_seconds: l2_siege_core::rift::RIFT_ROOM_DURATION_MS / 1_000,
            max_rotations: l2_siege_core::rift::RIFT_MAX_ROTATIONS,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ServerConfig {
    pub auth: AuthConfig,
    pub game: GameConfig,
    pub general: GeneralConfig,
    pub progression: ProgressionConfig,
    pub storage: StorageConfig,
    pub runtime: RuntimeConfig,
    pub observer: ObserverConfig,
    pub bot_population: BotPopulationConfig,
    pub clan_simulation: ClanSimulationConfig,
    pub sieges: SiegesConfig,
    pub clan_wars: ClanWarsConfig,
    pub seven_signs: SevenSignsConfig,
    pub olympiad: OlympiadConfig,
    pub rift: RiftConfig,
    pub enchant: l2_items_core::enchant_rules::EnchantConfig,
}

impl ServerConfig {
    /// Effective character level cap: `min(General.maxLevel, Progression.contentCap)`
    /// (the content cap defaults to `General.maxLevel` when absent).
    pub fn effective_max_level(&self) -> u32 {
        self.general
            .max_level
            .min(self.progression.content_cap.unwrap_or(self.general.max_level))
    }
}

/// Parse an INI document into `section -> (key -> value)`.
///
/// Supports `[Section]` headers, `key = value` pairs, standalone `;` and `#`
/// comment lines, blank lines, whitespace trimming, and optional matching
/// surrounding `'...'` or `"..."` quotes. Inline `;` inside values is preserved
/// verbatim (required by keys like `blowfishKey`).
pub fn parse_ini(input: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current_section = String::new();
    let cleaned = input.strip_prefix('\u{FEFF}').unwrap_or(input);

    for raw_line in cleaned.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
            current_section = line[1..line.len() - 1].trim().to_string();
            sections.entry(current_section.clone()).or_default();
            continue;
        }
        if let Some((raw_key, raw_val)) = line.split_once('=') {
            let key = raw_key.trim();
            if key.is_empty() {
                continue;
            }
            let val = strip_optional_quotes(raw_val.trim());
            sections
                .entry(current_section.clone())
                .or_default()
                .insert(key.to_string(), val.to_string());
        }
    }

    sections
}

fn strip_optional_quotes(val: &str) -> &str {
    if val.len() >= 2 {
        let bytes = val.as_bytes();
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            return &val[1..val.len() - 1];
        }
    }
    val
}

/// Parse an IPv4 dotted-quad string into `[u8; 4]`.
pub fn parse_ipv4(input: &str) -> Result<[u8; 4], ConfigError> {
    let trimmed = input.trim();
    trimmed
        .parse::<Ipv4Addr>()
        .map(|addr| addr.octets())
        .map_err(|err| ConfigError::InvalidValue {
            section: "GameServer".to_string(),
            key: "advertisedHostname".to_string(),
            value: input.to_string(),
            reason: err.to_string(),
        })
}

/// Load [`ServerConfig`] using process environment variables (`L2NODE_SHARED_CONFIG_FILE`,
/// `L2NODE_CONFIG_FILE`) and explicit [`CliOverrides`].
pub fn load_config(
    base_ini: Option<&Path>,
    overrides: &CliOverrides,
) -> Result<ServerConfig, ConfigError> {
    let shared_env = env::var_os("L2NODE_SHARED_CONFIG_FILE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let config_env = env::var_os("L2NODE_CONFIG_FILE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let mut cfg = load_config_with_env(
        base_ini,
        shared_env.as_deref(),
        config_env.as_deref(),
        overrides,
    )?;
    #[cfg(feature = "bots")]
    if let Some(settings) = cfg.bot_population.inference.as_mut() {
        std::sync::Arc::make_mut(settings).apply_env(|name| env::var(name).ok());
    }
    #[cfg(feature = "bots")]
    cfg.clan_simulation.management.apply_env(|name| env::var(name).ok())?;
    if let Ok(raw) = env::var("BOT_DEVELOPER_DIAGNOSTICS") {
        cfg.bot_population.developer_diagnostics = parse_bool("BotPopulation", "developerDiagnostics", &raw)?;
    }
    if let Ok(raw) = env::var("BOT_KNOWLEDGE_ERRORS_ENABLED") {
        cfg.bot_population.knowledge_errors_enabled =
            parse_bool("BotPopulation", "knowledgeErrorsEnabled", &raw)?;
    }
    if let Ok(raw) = env::var("BOT_PVP_AGGRESSION") {
        cfg.bot_population.pvp_aggression = parse_aggression(&raw);
    }
    // QA-only world time acceleration: environment beats INI/default. Unset keeps
    // whatever the INI layer configured (real time unless `[General] worldTimeScale`
    // was set); empty/invalid values explicitly turn acceleration off.
    if let Ok(raw) = env::var(WORLD_TIME_SCALE_ENV) {
        cfg.runtime.world_time_scale = parse_world_time_scale(Some(&raw));
    }
    Ok(cfg)
}

fn parse_aggression(raw: &str) -> f64 {
    raw.trim().parse::<f64>().ok().filter(|n| n.is_finite()).unwrap_or(0.5).clamp(0., 1.)
}

/// Load [`ServerConfig`] with explicit environment layer paths (useful for
/// deterministic testing without mutating process-global environment variables).
pub fn load_config_with_env(
    base_ini: Option<&Path>,
    shared_config_file: Option<&Path>,
    config_file: Option<&Path>,
    overrides: &CliOverrides,
) -> Result<ServerConfig, ConfigError> {
    let mut merged: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();

    let config_dir: PathBuf = match base_ini {
        Some(path) => {
            let resolved = if path.is_dir() {
                path.join("default.ini")
            } else {
                path.to_path_buf()
            };
            merge_ini_file(&mut merged, &resolved)?;
            resolved
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."))
        }
        None => {
            let fallback = Path::new("config/default.ini");
            if fallback.exists() {
                merge_ini_file(&mut merged, fallback)?;
            }
            PathBuf::from("config")
        }
    };

    if let Some(shared_path) = shared_config_file {
        if !shared_path.as_os_str().is_empty() && shared_path.exists() {
            merge_ini_file(&mut merged, shared_path)?;
        }
    }

    let has_config_override = config_file.is_some_and(|p| !p.as_os_str().is_empty());
    if !has_config_override {
        let local_path = config_dir.join("local.ini");
        if local_path.exists() {
            merge_ini_file(&mut merged, &local_path)?;
        }
    }

    if let Some(override_path) = config_file {
        if !override_path.as_os_str().is_empty() && override_path.exists() {
            merge_ini_file(&mut merged, override_path)?;
        }
    }

    build_server_config(&merged, overrides)
}

fn merge_ini_file(
    dst: &mut BTreeMap<String, BTreeMap<String, String>>,
    path: &Path,
) -> Result<(), ConfigError> {
    let raw = fs::read_to_string(path).map_err(|err| ConfigError::Io {
        path: path.to_path_buf(),
        message: err.to_string(),
    })?;
    let parsed = parse_ini(&raw);
    for (section, entries) in parsed {
        let target = dst.entry(section).or_default();
        for (k, v) in entries {
            target.insert(k, v);
        }
    }
    Ok(())
}

fn get_opt<'a>(
    ini: &'a BTreeMap<String, BTreeMap<String, String>>,
    section: &str,
    key: &str,
) -> Option<&'a str> {
    ini.get(section)
        .and_then(|sec| sec.get(key))
        .map(String::as_str)
        .filter(|v| !v.is_empty())
}

fn parse_bool(section: &str, key: &str, raw: &str) -> Result<bool, ConfigError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(ConfigError::InvalidValue {
            section: section.to_string(),
            key: key.to_string(),
            value: raw.to_string(),
            reason: "expected boolean (true/false/1/0)".to_string(),
        }),
    }
}

fn parse_i32_auto(section: &str, key: &str, raw: &str) -> Result<i32, ConfigError> {
    let trimmed = raw.trim();
    let parsed = if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        i32::from_str_radix(hex, 16)
    } else {
        trimmed.parse::<i32>()
    };
    parsed.map_err(|err| ConfigError::InvalidValue {
        section: section.to_string(),
        key: key.to_string(),
        value: raw.to_string(),
        reason: err.to_string(),
    })
}

fn parse_u16(section: &str, key: &str, raw: &str) -> Result<u16, ConfigError> {
    raw.trim()
        .parse::<u16>()
        .map_err(|err| ConfigError::InvalidValue {
            section: section.to_string(),
            key: key.to_string(),
            value: raw.to_string(),
            reason: err.to_string(),
        })
}

fn parse_u8(section: &str, key: &str, raw: &str) -> Result<u8, ConfigError> {
    raw.trim()
        .parse::<u8>()
        .map_err(|err| ConfigError::InvalidValue {
            section: section.to_string(),
            key: key.to_string(),
            value: raw.to_string(),
            reason: err.to_string(),
        })
}

fn parse_i16(section: &str, key: &str, raw: &str) -> Result<i16, ConfigError> {
    raw.trim()
        .parse::<i16>()
        .map_err(|err| ConfigError::InvalidValue {
            section: section.to_string(),
            key: key.to_string(),
            value: raw.to_string(),
            reason: err.to_string(),
        })
}

fn parse_u32(section: &str, key: &str, raw: &str) -> Result<u32, ConfigError> {
    raw.trim()
        .parse::<u32>()
        .map_err(|err| ConfigError::InvalidValue {
            section: section.to_string(),
            key: key.to_string(),
            value: raw.to_string(),
            reason: err.to_string(),
        })
}

fn parse_usize(section: &str, key: &str, raw: &str) -> Result<usize, ConfigError> {
    raw.trim()
        .parse::<usize>()
        .map_err(|err| ConfigError::InvalidValue {
            section: section.to_string(),
            key: key.to_string(),
            value: raw.to_string(),
            reason: err.to_string(),
        })
}

fn parse_i64(section: &str, key: &str, raw: &str) -> Result<i64, ConfigError> {
    raw.trim()
        .parse::<i64>()
        .map_err(|err| ConfigError::InvalidValue {
            section: section.to_string(),
            key: key.to_string(),
            value: raw.to_string(),
            reason: err.to_string(),
        })
}

fn parse_u64(section: &str, key: &str, raw: &str) -> Result<u64, ConfigError> {
    raw.trim()
        .parse::<u64>()
        .map_err(|err| ConfigError::InvalidValue {
            section: section.to_string(),
            key: key.to_string(),
            value: raw.to_string(),
            reason: err.to_string(),
        })
}

fn parse_nonneg_f64(section: &str, key: &str, raw: &str) -> Result<f64, ConfigError> {
    let val = raw
        .trim()
        .parse::<f64>()
        .map_err(|err| ConfigError::InvalidValue {
            section: section.to_string(),
            key: key.to_string(),
            value: raw.to_string(),
            reason: err.to_string(),
        })?;
    if !val.is_finite() || val < 0.0 {
        return Err(ConfigError::InvalidValue {
            section: section.to_string(),
            key: key.to_string(),
            value: raw.to_string(),
            reason: "expected finite non-negative number".to_string(),
        });
    }
    Ok(val)
}

fn parse_i64_nonneg(section: &str, key: &str, raw: &str) -> Result<i64, ConfigError> {
    let val = raw
        .trim()
        .parse::<i64>()
        .map_err(|err| ConfigError::InvalidValue {
            section: section.to_string(),
            key: key.to_string(),
            value: raw.to_string(),
            reason: err.to_string(),
        })?;
    if val < 0 {
        return Err(ConfigError::InvalidValue {
            section: section.to_string(),
            key: key.to_string(),
            value: raw.to_string(),
            reason: "expected non-negative integer".to_string(),
        });
    }
    Ok(val)
}

fn parse_chance_pct(section: &str, key: &str, raw: &str) -> Result<f64, ConfigError> {
    let val = parse_nonneg_f64(section, key, raw)?;
    if val > 100.0 {
        return Err(ConfigError::InvalidValue {
            section: section.to_string(),
            key: key.to_string(),
            value: raw.to_string(),
            reason: "expected chance percentage in [0, 100]".to_string(),
        });
    }
    Ok(val)
}

fn parse_i32_nonneg(section: &str, key: &str, raw: &str) -> Result<i32, ConfigError> {
    let val = parse_i32_auto(section, key, raw)?;
    if val < 0 {
        return Err(ConfigError::InvalidValue {
            section: section.to_string(),
            key: key.to_string(),
            value: raw.to_string(),
            reason: "expected non-negative integer".to_string(),
        });
    }
    Ok(val)
}

fn build_server_config(
    ini: &BTreeMap<String, BTreeMap<String, String>>,
    overrides: &CliOverrides,
) -> Result<ServerConfig, ConfigError> {
    let mut cfg = ServerConfig::default();

    // [AuthServer]
    if let Some(v) = get_opt(ini, "AuthServer", "hostname") {
        cfg.auth.hostname = v.to_string();
    }
    if let Some(v) = get_opt(ini, "AuthServer", "port") {
        cfg.auth.port = parse_u16("AuthServer", "port", v)?;
    }
    if let Some(v) = get_opt(ini, "AuthServer", "protocol") {
        cfg.auth.protocol = parse_i32_auto("AuthServer", "protocol", v)?;
    }
    if let Some(v) = get_opt(ini, "AuthServer", "blowfishKey") {
        cfg.auth.blowfish_key = v.to_string();
    }
    if let Some(v) = get_opt(ini, "AuthServer", "autoCreate") {
        cfg.auth.auto_create = parse_bool("AuthServer", "autoCreate", v)?;
    }

    // [GameServer]
    if let Some(v) = get_opt(ini, "GameServer", "hostname") {
        cfg.game.hostname = v.to_string();
    }
    if let Some(v) = get_opt(ini, "GameServer", "advertisedHostname") {
        cfg.game.advertised_ip = parse_ipv4(v)?;
    }
    if let Some(v) = get_opt(ini, "GameServer", "port") {
        cfg.game.port = parse_u16("GameServer", "port", v)?;
    }
    if let Some(v) = get_opt(ini, "GameServer", "id") {
        cfg.game.server_id = parse_u8("GameServer", "id", v)?;
    }
    if let Some(v) = get_opt(ini, "GameServer", "maxOnline") {
        cfg.game.max_online = parse_i16("GameServer", "maxOnline", v)?;
    }
    if let Some(v) = get_opt(ini, "GameServer", "pvp") {
        cfg.game.pvp = parse_bool("GameServer", "pvp", v)?;
    }
    // Blank/unset keeps the C4 race/Expand Storage formula (None); an explicit
    // 1..=1000 value keeps the legacy flat per-account capacity (pre-cutover JS
    // accepted the same range and silently fell back to 300 on invalid values;
    // native startup rejects invalid configuration instead).
    if let Some(v) = get_opt(ini, "GameServer", "playerWarehouseSlots") {
        let slots = parse_u16("GameServer", "playerWarehouseSlots", v)?;
        if !crate::warehouse_limits::legacy_player_warehouse_slots_valid(slots) {
            return Err(ConfigError::InvalidValue {
                section: "GameServer".to_string(),
                key: "playerWarehouseSlots".to_string(),
                value: v.to_string(),
                reason: "must be in 1..=1000; leave blank to use the C4 race/Expand Storage formula"
                    .to_string(),
            });
        }
        cfg.game.player_warehouse_slots = Some(slots);
    }
    if let Some(v) = get_opt(ini, "GameServer", "buffLimit") {
        cfg.game.buff_limit = parse_usize("GameServer", "buffLimit", v)?;
    }
    if let Some(v) = get_opt(ini, "GameServer", "debuffReservedSlots") {
        cfg.game.debuff_reserved_slots = parse_usize("GameServer", "debuffReservedSlots", v)?;
    }
    let clamped_slots = l2_hot_combat_core::EffectSlotLimits::clamped(
        cfg.game.buff_limit,
        cfg.game.debuff_reserved_slots,
    );
    cfg.game.buff_limit = clamped_slots.buff_limit;
    cfg.game.debuff_reserved_slots = clamped_slots.debuff_reserved_slots;
    if let Some(v) = get_opt(ini, "GameServer", "allowDirectZeroAuth") {
        cfg.game.allow_direct_zero_auth = parse_bool("GameServer", "allowDirectZeroAuth", v)?;
    }
    if let Some(v) = get_opt(ini, "GameServer", "protocol") {
        cfg.game.protocol = parse_i32_auto("GameServer", "protocol", v)?;
    } else if let Some(v) = get_opt(ini, "General", "protocol") {
        cfg.game.protocol = parse_i32_auto("General", "protocol", v)?;
    }

    // [General]
    if let Some(v) = get_opt(ini, "General", "maxLevel") {
        let lv = parse_u32("General", "maxLevel", v)?;
        if !(1..=C4_MAX_LEVEL).contains(&lv) {
            return Err(ConfigError::InvalidValue {
                section: "General".to_string(),
                key: "maxLevel".to_string(),
                value: v.to_string(),
                reason: format!("must be in 1..={C4_MAX_LEVEL} (Chronicle 4 cap)"),
            });
        }
        cfg.general.max_level = lv;
    }
    if let Some(v) = get_opt(ini, "General", "newbieRewardPolicy") {
        cfg.general.newbie_reward_policy = v.trim().to_ascii_lowercase();
    }
    if let Some(v) = get_opt(ini, "General", "progressionPreset") {
        cfg.general.progression_preset = v.to_string();
    }
    if let Some(v) = get_opt(ini, "General", "worldTimeScale") {
        let parsed = v.trim().parse::<f64>().map_err(|err| ConfigError::InvalidValue {
            section: "General".to_string(),
            key: "worldTimeScale".to_string(),
            value: v.to_string(),
            reason: err.to_string(),
        })?;
        if !parsed.is_finite() {
            return Err(ConfigError::InvalidValue {
                section: "General".to_string(),
                key: "worldTimeScale".to_string(),
                value: v.to_string(),
                reason: "must be a finite number in [1, 100]".to_string(),
            });
        }
        cfg.runtime.world_time_scale = l2_sim_clock::clamp_wall_time_scale(parsed);
    }
    if let Some(v) = get_opt(ini, "General", "expRate") {
        cfg.general.exp_rate = parse_nonneg_f64("General", "expRate", v)?;
        cfg.general.sp_rate = cfg.general.exp_rate;
    }
    if let Some(v) = get_opt(ini, "General", "spRate") {
        cfg.general.sp_rate = parse_nonneg_f64("General", "spRate", v)?;
    }
    if let Some(v) = get_opt(ini, "General", "adenaRate") {
        cfg.general.adena_rate = parse_nonneg_f64("General", "adenaRate", v)?;
    }
    if let Some(v) = get_opt(ini, "General", "dropChanceRate") {
        cfg.general.drop_rate = parse_nonneg_f64("General", "dropChanceRate", v)?;
        cfg.general.spoil_rate = cfg.general.drop_rate;
    }
    if let Some(v) = get_opt(ini, "General", "spoilRate") {
        cfg.general.spoil_rate = parse_nonneg_f64("General", "spoilRate", v)?;
    }
    if let Some(v) = get_opt(ini, "General", "epicDropChanceRate") {
        cfg.general.epic_drop_rate = parse_nonneg_f64("General", "epicDropChanceRate", v)?;
    }
    if let Some(v) = get_opt(ini, "General", "questRewardRate") {
        cfg.general.quest_reward_rate = parse_nonneg_f64("General", "questRewardRate", v)?;
    }
    if let Some(v) = get_opt(ini, "General", "questExpRate") {
        cfg.general.quest_exp_rate =
            Some(parse_nonneg_f64("General", "questExpRate", v)?);
    }
    if let Some(v) = get_opt(ini, "General", "questSpRate") {
        cfg.general.quest_sp_rate = Some(parse_nonneg_f64("General", "questSpRate", v)?);
    }
    if let Some(v) = get_opt(ini, "General", "questAdenaRate") {
        cfg.general.quest_adena_rate =
            Some(parse_nonneg_f64("General", "questAdenaRate", v)?);
    }
    if let Some(v) = get_opt(ini, "General", "pkDeathDropChance") {
        let parsed = v.trim().parse::<f64>().map_err(|err| ConfigError::InvalidValue {
            section: "General".to_string(),
            key: "pkDeathDropChance".to_string(),
            value: v.to_string(),
            reason: err.to_string(),
        })?;
        // Canonical C4: out-of-range/non-finite values fall back to 1.0 so each
        // eligible item rolls its own karma-scaled C4 rate.
        cfg.general.pk_death_drop_chance =
            l2_cold_world_core::pk_drop::c4_pk_drop_configured_chance(parsed);
    }
    if let Some(v) = get_opt(ini, "General", "showMonsterLevel") {
        cfg.general.show_monster_level = parse_bool("General", "showMonsterLevel", v)?;
    }
    if let Some(v) = get_opt(ini, "General", "raidBossBalance") {
        cfg.general.raid_boss_balance = parse_bool("General", "raidBossBalance", v)?;
    }
    if let Some(v) = get_opt(ini, "General", "raidMinionRespawnSec") {
        let secs = parse_u64("General", "raidMinionRespawnSec", v)?;
        cfg.general.raid_minion_respawn_sec = secs.clamp(1, u64::from(u32::MAX)) as u32;
    }
    if let Some(v) = get_opt(ini, "General", "epochOffsetMs") {
        cfg.general.epoch_offset_ms = parse_i64("General", "epochOffsetMs", v)?;
    }
    if let Some(v) = get_opt(ini, "General", "playerRateDrop") {
        cfg.general.player_rate_drop = parse_nonneg_f64("General", "playerRateDrop", v)?.clamp(0.0, 100.0);
    }
    if let Some(v) = get_opt(ini, "General", "playerDropLimit") {
        cfg.general.player_drop_limit = parse_u32("General", "playerDropLimit", v)? as usize;
    }
    if let Some(v) = get_opt(ini, "General", "petFeedIntervalMs") {
        cfg.general.pet_feed_interval_ms = u64::from(parse_u32("General", "petFeedIntervalMs", v)?).max(10);
    }
    if let Some(v) = get_opt(ini, "General", "petStarvationGraceMs") {
        cfg.general.pet_starvation_grace_ms = u64::from(parse_u32("General", "petStarvationGraceMs", v)?);
    }
    if let Some(v) = get_opt(ini, "General", "petCorpseVanishMs") {
        cfg.general.pet_corpse_vanish_ms =
            u64::from(parse_u32("General", "petCorpseVanishMs", v)?).max(10);
    }
    if let Some(v) = get_opt(ini, "General", "autoLearnSkills")
        .or_else(|| get_opt(ini, "General", "auto_learn_skills"))
    {
        cfg.general.auto_learn_skills = parse_bool("General", "autoLearnSkills", v)?;
    }
    if let Some(v) = get_opt(ini, "General", "autoClassMaster")
        .or_else(|| get_opt(ini, "General", "auto_class_master"))
    {
        cfg.general.auto_class_master = parse_bool("General", "autoClassMaster", v)?;
    }

    // [Progression]
    if let Some(v) = get_opt(ini, "Progression", "contentCap") {
        let cap = parse_u32("Progression", "contentCap", v)?;
        if cap == 0 {
            return Err(ConfigError::InvalidValue {
                section: "Progression".to_string(),
                key: "contentCap".to_string(),
                value: v.to_string(),
                reason: "must be a positive integer".to_string(),
            });
        }
        if cap > cfg.general.max_level {
            return Err(ConfigError::InvalidValue {
                section: "Progression".to_string(),
                key: "contentCap".to_string(),
                value: v.to_string(),
                reason: format!("must be <= General.maxLevel ({})", cfg.general.max_level),
            });
        }
        cfg.progression.content_cap = Some(cap);
    }

    // [Database]
    if let Some(v) = get_opt(ini, "Database", "path") {
        cfg.storage.db_path = PathBuf::from(v);
    }
    if let Some(v) = get_opt(ini, "Database", "checkpointIntervalMs") {
        cfg.storage.checkpoint_interval_ms = parse_u64("Database", "checkpointIntervalMs", v)?;
    }

    // [WorldObserver]
    if let Some(v) = get_opt(ini, "WorldObserver", "enabled") {
        cfg.observer.enabled = parse_bool("WorldObserver", "enabled", v)?;
    }
    if let Some(v) = get_opt(ini, "WorldObserver", "hostname") {
        cfg.observer.hostname = v.to_string();
    }
    if let Some(v) = get_opt(ini, "WorldObserver", "port") {
        cfg.observer.port = parse_u16("WorldObserver", "port", v)?;
    }

    #[cfg(feature = "bots")]
    {
        cfg.bot_population.inference = open_router::settings(ini)?.map(std::sync::Arc::new);
    }
    // [BotPopulation]
    if let Some(v) = get_opt(ini, "BotPopulation", "enabled") {
        cfg.bot_population.enabled = parse_bool("BotPopulation", "enabled", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "backgroundResolverEnabled") {
        cfg.bot_population.background_resolver_enabled =
            parse_bool("BotPopulation", "backgroundResolverEnabled", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "backgroundPartyEnabled") {
        cfg.bot_population.background_party_enabled =
            parse_bool("BotPopulation", "backgroundPartyEnabled", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "partyMaxSize") {
        let size = parse_u8("BotPopulation", "partyMaxSize", v)?;
        if !(2..=9).contains(&size) {
            return Err(ConfigError::InvalidValue {
                section: "BotPopulation".to_string(),
                key: "partyMaxSize".to_string(),
                value: v.to_string(),
                reason: "expected a C4 party size between 2 and 9".to_string(),
            });
        }
        cfg.bot_population.party_max_size = size;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "opportunisticRaidsEnabled") {
        cfg.bot_population.opportunistic_raids_enabled =
            parse_bool("BotPopulation", "opportunisticRaidsEnabled", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "opportunisticRaidAliveFraction") {
        cfg.bot_population.opportunistic_raid_alive_fraction =
            parse_nonneg_f64("BotPopulation", "opportunisticRaidAliveFraction", v)?.clamp(0., 1.);
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "opportunisticRaidIntervalMs") {
        cfg.bot_population.opportunistic_raid_interval_ms =
            parse_u64("BotPopulation", "opportunisticRaidIntervalMs", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "opportunisticRaidMemberCooldownMs") {
        cfg.bot_population.opportunistic_raid_member_cooldown_ms =
            parse_u64("BotPopulation", "opportunisticRaidMemberCooldownMs", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "opportunisticRaidMaxParties") {
        cfg.bot_population.opportunistic_raid_max_parties =
            parse_u32("BotPopulation", "opportunisticRaidMaxParties", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "opportunisticRaidMaxFightSeconds") {
        cfg.bot_population.opportunistic_raid_max_fight_seconds =
            parse_nonneg_f64("BotPopulation", "opportunisticRaidMaxFightSeconds", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "opportunisticRaidShotReserve") {
        cfg.bot_population.opportunistic_raid_shot_reserve =
            parse_nonneg_f64("BotPopulation", "opportunisticRaidShotReserve", v)?.max(1.);
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "opportunisticRaidExpeditionMs") {
        cfg.bot_population.opportunistic_raid_expedition_ms =
            parse_u64("BotPopulation", "opportunisticRaidExpeditionMs", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "staticBuyersDisabled") {
        cfg.bot_population.static_buyers_disabled = parse_bool("BotPopulation", "staticBuyersDisabled", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "staticShotsDisabled") {
        cfg.bot_population.static_shots_disabled = parse_bool("BotPopulation", "staticShotsDisabled", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "coldCompetitionActionsEnabled") {
        cfg.bot_population.cold_competition_actions_enabled =
            parse_bool("BotPopulation", "coldCompetitionActionsEnabled", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "coldCompetitionConflictsEnabled") {
        cfg.bot_population.cold_competition_conflicts_enabled =
            parse_bool("BotPopulation", "coldCompetitionConflictsEnabled", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "coldCompetitionPvpEnabled") {
        cfg.bot_population.cold_competition_pvp_enabled =
            parse_bool("BotPopulation", "coldCompetitionPvpEnabled", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "decisionTrace") {
        cfg.bot_population.decision_trace = parse_bool("BotPopulation", "decisionTrace", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "developerDiagnostics") {
        cfg.bot_population.developer_diagnostics = parse_bool("BotPopulation", "developerDiagnostics", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "knowledgeErrorsEnabled") {
        cfg.bot_population.knowledge_errors_enabled =
            parse_bool("BotPopulation", "knowledgeErrorsEnabled", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "pvpAggression") {
        cfg.bot_population.pvp_aggression = parse_aggression(v);
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "maxBots") {
        let raw = parse_u32("BotPopulation", "maxBots", v)?;
        cfg.bot_population.max_bots = raw;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "starterBotsPerRace") {
        cfg.bot_population.starter_bots_per_race =
            parse_u32("BotPopulation", "starterBotsPerRace", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "maxPlayingPopulation") {
        let raw = parse_u32("BotPopulation", "maxPlayingPopulation", v)?;
        cfg.bot_population.max_playing_population =
            raw;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "cooldownRadius") {
        cfg.bot_population.cooldown_radius = parse_nonneg_f64("BotPopulation", "cooldownRadius", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "cooldownGraceMs") {
        cfg.bot_population.cooldown_grace_ms = parse_u64("BotPopulation", "cooldownGraceMs", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "activationRadius") {
        cfg.bot_population.activation_radius =
            parse_nonneg_f64("BotPopulation", "activationRadius", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "globalChatEnabled") {
        cfg.bot_population.global_chat_enabled =
            parse_bool("BotPopulation", "globalChatEnabled", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "chatReactionsEnabled") {
        cfg.bot_population.chat_reactions_enabled =
            parse_bool("BotPopulation", "chatReactionsEnabled", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "chatReactionChance") {
        cfg.bot_population.chat_reaction_chance =
            parse_nonneg_f64("BotPopulation", "chatReactionChance", v)?.min(1.0);
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "globalChatChance") {
        cfg.bot_population.global_chat_chance =
            parse_nonneg_f64("BotPopulation", "globalChatChance", v)?.min(1.0);
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "globalChatImportantChance") {
        cfg.bot_population.global_chat_important_chance =
            parse_nonneg_f64("BotPopulation", "globalChatImportantChance", v)?.min(1.0);
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "globalChatMinIntervalMs") {
        cfg.bot_population.global_chat_min_interval_ms =
            parse_u64("BotPopulation", "globalChatMinIntervalMs", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "globalChatTopicIntervalMs") {
        cfg.bot_population.global_chat_topic_interval_ms =
            parse_u64("BotPopulation", "globalChatTopicIntervalMs", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "marketTradeChatEnabled") {
        cfg.bot_population.market_trade_chat_enabled =
            parse_bool("BotPopulation", "marketTradeChatEnabled", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "marketTradeChatIntervalMs") {
        cfg.bot_population.market_trade_chat_interval_ms =
            parse_u64("BotPopulation", "marketTradeChatIntervalMs", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "marketTradeChatGlobalMinIntervalMs") {
        cfg.bot_population.market_trade_chat_global_min_interval_ms =
            parse_u64("BotPopulation", "marketTradeChatGlobalMinIntervalMs", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "clanChatEnabled") {
        cfg.bot_population.clan_chat_enabled = parse_bool("BotPopulation", "clanChatEnabled", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "clanChatMinIntervalMs") {
        cfg.bot_population.clan_chat_min_interval_ms = parse_u64("BotPopulation", "clanChatMinIntervalMs", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "speechLanguage") {
        cfg.bot_population.speech_language = match v.trim().to_ascii_lowercase().as_str() {
            lang @ ("pt" | "fr" | "es" | "ru") => lang.into(),
            _ => "en".into(),
        };
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "generatedColdBatchSize") {
        cfg.bot_population.generated_cold_batch_size =
            parse_u32("BotPopulation", "generatedColdBatchSize", v)?;
    }
    if let Some(v) = get_opt(ini, "BotPopulation", "classMix") {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            cfg.bot_population.class_mix = trimmed.to_string();
        }
    }

    // [ClanSimulation]
    #[cfg(feature = "bots")]
    {
        cfg.clan_simulation.management = management::Management::parse(ini)?;
    }
    if let Some(v) = get_opt(ini, "ClanSimulation", "enabled") {
        cfg.clan_simulation.enabled = parse_bool("ClanSimulation", "enabled", v)?;
    }
    if let Some(v) = get_opt(ini, "ClanSimulation", "operationMinMembers") {
        cfg.clan_simulation.operation_min_members =
            parse_u32("ClanSimulation", "operationMinMembers", v)?.clamp(2, 9) as u8;
    }
    if let Some(v) = get_opt(ini, "ClanSimulation", "operationMaxMembers") {
        cfg.clan_simulation.operation_max_members =
            parse_u32("ClanSimulation", "operationMaxMembers", v)?.clamp(2, 9) as u8;
    }
    cfg.clan_simulation.operation_max_members = cfg.clan_simulation.operation_max_members
        .max(cfg.clan_simulation.operation_min_members);
    if let Some(v) = get_opt(ini, "ClanSimulation", "operationMaxTargetLevelGap") {
        cfg.clan_simulation.operation_max_target_level_gap =
            parse_u32("ClanSimulation", "operationMaxTargetLevelGap", v)?.min(255) as i32;
    }
    if let Some(v) = get_opt(ini, "ClanSimulation", "founderMinLevel") {
        cfg.clan_simulation.founder_min_level =
            parse_u32("ClanSimulation", "founderMinLevel", v)?;
    }
    if let Some(v) = get_opt(ini, "ClanSimulation", "founderTopShare") {
        cfg.clan_simulation.founder_top_share =
            parse_nonneg_f64("ClanSimulation", "founderTopShare", v)?.min(1.0);
    }
    if let Some(v) = get_opt(ini, "ClanSimulation", "founderMinPartyHistory") {
        cfg.clan_simulation.founder_min_party_history =
            parse_u32("ClanSimulation", "founderMinPartyHistory", v)?;
    }
    if let Some(v) = get_opt(ini, "ClanSimulation", "existingClanSuitabilityThreshold") {
        cfg.clan_simulation.existing_clan_suitability_threshold =
            parse_nonneg_f64("ClanSimulation", "existingClanSuitabilityThreshold", v)?.min(1.0);
    }
    if let Some(v) = get_opt(ini, "ClanSimulation", "resolveBatchSize") {
        cfg.clan_simulation.resolve_batch_size =
            parse_u32("ClanSimulation", "resolveBatchSize", v)?.clamp(1, 2000);
    }
    if let Some(v) = get_opt(ini, "ClanSimulation", "founderQuorum") {
        cfg.clan_simulation.founder_quorum = parse_u32("ClanSimulation", "founderQuorum", v)?;
    }
    if let Some(v) = get_opt(ini, "ClanSimulation", "maxBotClans") {
        cfg.clan_simulation.max_bot_clans = parse_u32("ClanSimulation", "maxBotClans", v)?;
    }
    if let Some(v) = get_opt(ini, "ClanSimulation", "maxBotMemberShare") {
        cfg.clan_simulation.max_bot_member_share =
            parse_nonneg_f64("ClanSimulation", "maxBotMemberShare", v)?.clamp(0.0, 1.0);
    }
    if let Some(v) = get_opt(ini, "ClanSimulation", "resolveIntervalMs") {
        cfg.clan_simulation.resolve_interval_ms =
            parse_u64("ClanSimulation", "resolveIntervalMs", v)?;
    }

    // [Sieges]
    if let Some(v) = get_opt(ini, "Sieges", "enabled") {
        cfg.sieges.enabled = parse_bool("Sieges", "enabled", v)?;
    }
    if let Some(v) = get_opt(ini, "Sieges", "botSieges") {
        cfg.sieges.bot_sieges = parse_bool("Sieges", "botSieges", v)?;
    }
    if let Some(v) = get_opt(ini, "Sieges", "firstStartAt") {
        cfg.sieges.first_start_at = v.to_string();
    }
    if let Some(section) = ini.get("Sieges") {
        for (key, value) in section {
            if key == "firstStartAt" || !key.ends_with("FirstStartAt") || value.is_empty() {
                continue;
            }
            let prefix = key[..key.len() - "FirstStartAt".len()].to_ascii_lowercase();
            if !prefix.is_empty() {
                cfg.sieges.castle_first_start_at.insert(prefix, value.clone());
            }
        }
    }
    if let Some(v) = get_opt(ini, "Sieges", "intervalDays") {
        cfg.sieges.interval_days = parse_nonneg_f64("Sieges", "intervalDays", v)?;
    }
    if let Some(v) = get_opt(ini, "Sieges", "registrationLeadMinutes") {
        cfg.sieges.registration_lead_minutes =
            parse_nonneg_f64("Sieges", "registrationLeadMinutes", v)?;
    }
    if let Some(v) = get_opt(ini, "Sieges", "durationMinutes") {
        cfg.sieges.duration_minutes =
            parse_nonneg_f64("Sieges", "durationMinutes", v)?;
    }
    if let Some(v) = get_opt(ini, "Sieges", "doorHpScale") {
        let scale = parse_nonneg_f64("Sieges", "doorHpScale", v)?;
        if scale <= 0.0 {
            return Err(ConfigError::InvalidValue {
                section: "Sieges".to_string(),
                key: "doorHpScale".to_string(),
                value: v.to_string(),
                reason: "must be > 0".to_string(),
            });
        }
        cfg.sieges.door_hp_scale = scale;
    }
    if let Some(v) = get_opt(ini, "Sieges", "sealCastMs") {
        cfg.sieges.seal_cast_ms = parse_u64("Sieges", "sealCastMs", v)?;
    }

    // [ClanWars]
    if let Some(v) = get_opt(ini, "ClanWars", "enabled") {
        cfg.clan_wars.enabled = parse_bool("ClanWars", "enabled", v)?;
    }

    let war = &mut cfg.clan_wars;
    if let Some(v) = get_opt(ini, "ClanWars", "hostilityThreshold") {
        let n=parse_nonneg_f64("ClanWars", "hostilityThreshold", v)?;
        if n>0.0 { war.hostility_threshold = n.clamp(20.0,90.0); }
    }
    // Non-positive durations keep the JS policy default.
    for (key, field) in [
        ("reviewMs", &mut war.review_ms),
        ("intelTtlMs", &mut war.intel_ttl_ms),
        ("operationMs", &mut war.operation_ms),
        ("operationCooldownMs", &mut war.operation_cooldown_ms),
        ("quietWithdrawMs", &mut war.quiet_withdraw_ms),
        ("redeclareCooldownMs", &mut war.redeclare_cooldown_ms),
        ("lossWindowMs", &mut war.loss_window_ms),
        ("counterattackCooldownMs", &mut war.counterattack_cooldown_ms),
    ] {
        if let Some(v) = get_opt(ini, "ClanWars", key) {
            let n = parse_u64("ClanWars", key, v)?;
            if n>0 { *field = n.min(i64::MAX as u64) as i64; }
        }
    }
    if let Some(v) = get_opt(ini, "ClanWars", "minHarmEpisodes") {
        let n=parse_u32("ClanWars", "minHarmEpisodes", v)?;
        if n>0 { war.min_harm_episodes=n; }
    }
    for (key, field) in [
        ("minMembers", &mut war.min_members),
        ("maxMembers", &mut war.max_members),
        ("maxActiveOperations", &mut war.max_active_operations),
    ] {
        if let Some(v) = get_opt(ini, "ClanWars", key) {
            let n=parse_u32("ClanWars", key, v)?;
            if n>0 { *field=n as usize; }
        }
    }
    war.min_members=war.min_members.clamp(3,9);
    war.max_members=war.max_members.clamp(war.min_members,9);

    // [SevenSigns]
    if let Some(v) = get_opt(ini, "SevenSigns", "enabled") {
        cfg.seven_signs.enabled = parse_bool("SevenSigns", "enabled", v)?;
    }
    if let Some(v) = get_opt(ini, "SevenSigns", "botParticipation") {
        cfg.seven_signs.bot_participation = parse_bool("SevenSigns", "botParticipation", v)?;
    }
    if let Some(v) = get_opt(ini, "SevenSigns", "restrictDungeons") {
        cfg.seven_signs.restrict_dungeons = parse_bool("SevenSigns", "restrictDungeons", v)?;
    }
    if let Some(v) = get_opt(ini, "SevenSigns", "castleRules") {
        cfg.seven_signs.castle_rules = parse_bool("SevenSigns", "castleRules", v)?;
    }
    if let Some(v) = get_opt(ini, "SevenSigns", "changeHour") {
        let hour = parse_u8("SevenSigns", "changeHour", v)?;
        if hour > 23 {
            return Err(ConfigError::InvalidValue {
                section: "SevenSigns".to_string(),
                key: "changeHour".to_string(),
                value: v.to_string(),
                reason: "must be in 0..=23".to_string(),
            });
        }
        cfg.seven_signs.change_hour = hour;
    }
    if let Some(v) = get_opt(ini, "SevenSigns", "phaseMinutes") {
        cfg.seven_signs.phase_minutes = parse_u32("SevenSigns", "phaseMinutes", v)?;
    }
    if let Some(v) = get_opt(ini, "SevenSigns", "dawnFee") {
        cfg.seven_signs.dawn_fee = parse_i64_nonneg("SevenSigns", "dawnFee", v)?;
    }
    if let Some(v) = get_opt(ini, "SevenSigns", "maxContribution") {
        cfg.seven_signs.max_contribution =
            parse_i64_nonneg("SevenSigns", "maxContribution", v)?;
    }
    if let Some(v) = get_opt(ini, "SevenSigns", "festivalMinPlayers") {
        cfg.seven_signs.festival_min_players =
            parse_u8("SevenSigns", "festivalMinPlayers", v)?;
    }
    if let Some(v) = get_opt(ini, "SevenSigns", "mammonMinutes") {
        cfg.seven_signs.mammon_minutes = parse_u32("SevenSigns", "mammonMinutes", v)?;
    }

    // [Olympiad]
    if let Some(v) = get_opt(ini, "Olympiad", "windowStartHour") {
        let h = parse_i64_nonneg("Olympiad", "windowStartHour", v)?;
        if h > 23 {
            return Err(ConfigError::InvalidValue {
                section: "Olympiad".to_string(),
                key: "windowStartHour".to_string(),
                value: v.to_string(),
                reason: "must be in 0..=23".to_string(),
            });
        }
        cfg.olympiad.window_start_hour = h;
    }
    if let Some(v) = get_opt(ini, "Olympiad", "windowEndHour") {
        let h = parse_i64_nonneg("Olympiad", "windowEndHour", v)?;
        if !(1..=24).contains(&h) {
            return Err(ConfigError::InvalidValue {
                section: "Olympiad".to_string(),
                key: "windowEndHour".to_string(),
                value: v.to_string(),
                reason: "must be in 1..=24".to_string(),
            });
        }
        cfg.olympiad.window_end_hour = h;
    }
    if cfg.olympiad.window_start_hour >= cfg.olympiad.window_end_hour {
        return Err(ConfigError::InvalidValue {
            section: "Olympiad".to_string(),
            key: "windowEndHour".to_string(),
            value: cfg.olympiad.window_end_hour.to_string(),
            reason: format!(
                "must be greater than windowStartHour ({})",
                cfg.olympiad.window_start_hour
            ),
        });
    }
    if let Some(v) = get_opt(ini, "Olympiad", "preNoticeSeconds") {
        cfg.olympiad.pre_notice_seconds = parse_i64_nonneg("Olympiad", "preNoticeSeconds", v)?;
    }
    if let Some(v) = get_opt(ini, "Olympiad", "prepSeconds") {
        let s = parse_i64_nonneg("Olympiad", "prepSeconds", v)?;
        if !(1..=300).contains(&s) {
            return Err(ConfigError::InvalidValue {
                section: "Olympiad".to_string(),
                key: "prepSeconds".to_string(),
                value: v.to_string(),
                reason: "must be in 1..=300".to_string(),
            });
        }
        cfg.olympiad.prep_seconds = s;
    }
    if let Some(v) = get_opt(ini, "Olympiad", "matchSeconds") {
        let s = parse_i64_nonneg("Olympiad", "matchSeconds", v)?;
        if !(5..=600).contains(&s) {
            return Err(ConfigError::InvalidValue {
                section: "Olympiad".to_string(),
                key: "matchSeconds".to_string(),
                value: v.to_string(),
                reason: "must be in 5..=600".to_string(),
            });
        }
        cfg.olympiad.match_seconds = s;
    }
    if let Some(v) = get_opt(ini, "Olympiad", "minParticipants") {
        let m = parse_u32("Olympiad", "minParticipants", v)? as usize;
        if m < 2 {
            return Err(ConfigError::InvalidValue {
                section: "Olympiad".to_string(),
                key: "minParticipants".to_string(),
                value: v.to_string(),
                reason: "must be >= 2".to_string(),
            });
        }
        cfg.olympiad.min_participants = m;
    }
    if let Some(v) = get_opt(ini, "Olympiad", "weekSeconds") {
        cfg.olympiad.week_seconds = parse_i64_nonneg("Olympiad", "weekSeconds", v)?;
    }
    if let Some(v) = get_opt(ini, "Olympiad", "cycleSeconds") {
        cfg.olympiad.cycle_seconds = parse_i64_nonneg("Olympiad", "cycleSeconds", v)?;
    }

    // [Rift]
    if let Some(v) = get_opt(ini, "Rift", "roomDurationSeconds") {
        let s = parse_i64_nonneg("Rift", "roomDurationSeconds", v)?;
        if !(1..=3600).contains(&s) {
            return Err(ConfigError::InvalidValue {
                section: "Rift".to_string(),
                key: "roomDurationSeconds".to_string(),
                value: v.to_string(),
                reason: "must be in 1..=3600".to_string(),
            });
        }
        cfg.rift.room_duration_seconds = s;
    }
    if let Some(v) = get_opt(ini, "Rift", "maxRotations") {
        let r = parse_u32("Rift", "maxRotations", v)?;
        if !(1..=20).contains(&r) {
            return Err(ConfigError::InvalidValue {
                section: "Rift".to_string(),
                key: "maxRotations".to_string(),
                value: v.to_string(),
                reason: "must be in 1..=20".to_string(),
            });
        }
        cfg.rift.max_rotations = r;
    }
    if let Some(v) = get_opt(ini, "Enchant", "weaponChance") {
        cfg.enchant.weapon_chance = parse_chance_pct("Enchant", "weaponChance", v)?;
    }
    if let Some(v) = get_opt(ini, "Enchant", "mageWeaponChance") {
        cfg.enchant.mage_weapon_chance = parse_chance_pct("Enchant", "mageWeaponChance", v)?;
    }
    if let Some(v) = get_opt(ini, "Enchant", "armorChance") {
        cfg.enchant.armor_chance = parse_chance_pct("Enchant", "armorChance", v)?;
    }
    if let Some(v) = get_opt(ini, "Enchant", "accessoryChance") {
        cfg.enchant.accessory_chance = parse_chance_pct("Enchant", "accessoryChance", v)?;
    }
    if let Some(v) = get_opt(ini, "Enchant", "blessedWeaponChance") {
        cfg.enchant.blessed_weapon_chance =
            parse_chance_pct("Enchant", "blessedWeaponChance", v)?;
    }
    if let Some(v) = get_opt(ini, "Enchant", "blessedMageWeaponChance") {
        cfg.enchant.blessed_mage_weapon_chance =
            parse_chance_pct("Enchant", "blessedMageWeaponChance", v)?;
    }
    if let Some(v) = get_opt(ini, "Enchant", "blessedArmorChance") {
        cfg.enchant.blessed_armor_chance =
            parse_chance_pct("Enchant", "blessedArmorChance", v)?;
    }
    if let Some(v) = get_opt(ini, "Enchant", "blessedAccessoryChance") {
        cfg.enchant.blessed_accessory_chance =
            parse_chance_pct("Enchant", "blessedAccessoryChance", v)?;
    }
    if let Some(v) = get_opt(ini, "Enchant", "crystalWeaponChance") {
        cfg.enchant.crystal_weapon_chance =
            parse_chance_pct("Enchant", "crystalWeaponChance", v)?;
    }
    if let Some(v) = get_opt(ini, "Enchant", "crystalMageWeaponChance") {
        cfg.enchant.crystal_mage_weapon_chance =
            parse_chance_pct("Enchant", "crystalMageWeaponChance", v)?;
    }
    if let Some(v) = get_opt(ini, "Enchant", "crystalArmorChance") {
        cfg.enchant.crystal_armor_chance =
            parse_chance_pct("Enchant", "crystalArmorChance", v)?;
    }
    if let Some(v) = get_opt(ini, "Enchant", "crystalAccessoryChance") {
        cfg.enchant.crystal_accessory_chance =
            parse_chance_pct("Enchant", "crystalAccessoryChance", v)?;
    }
    if let Some(v) = get_opt(ini, "Enchant", "maxWeapon") {
        cfg.enchant.max_weapon = parse_i32_nonneg("Enchant", "maxWeapon", v)?;
    }
    if let Some(v) = get_opt(ini, "Enchant", "maxArmor") {
        cfg.enchant.max_armor = parse_i32_nonneg("Enchant", "maxArmor", v)?;
    }
    if let Some(v) = get_opt(ini, "Enchant", "maxAccessory") {
        cfg.enchant.max_accessory = parse_i32_nonneg("Enchant", "maxAccessory", v)?;
    }
    if let Some(v) = get_opt(ini, "Enchant", "safeMax") {
        cfg.enchant.safe_max = parse_i32_nonneg("Enchant", "safeMax", v)?;
    }
    if let Some(v) = get_opt(ini, "Enchant", "safeMaxFull") {
        cfg.enchant.safe_max_full = parse_i32_nonneg("Enchant", "safeMaxFull", v)?;
    }

    // Apply CLI overrides last
    if let Some(host) = &overrides.auth_host {
        cfg.auth.hostname = host.clone();
    }
    if let Some(port) = overrides.auth_port {
        cfg.auth.port = port;
    }
    if let Some(port) = overrides.observer_port {
        cfg.observer.port = port;
    }
    if let Some(host) = &overrides.game_host {
        cfg.game.hostname = host.clone();
    }
    if let Some(port) = overrides.game_port {
        cfg.game.port = port;
    }
    if let Some(ip) = overrides.advertised_ip {
        cfg.game.advertised_ip = ip;
    }
    if let Some(data_dir) = &overrides.data_dir {
        cfg.runtime.data_dir = data_dir.clone();
    }
    if let Some(db_path) = &overrides.db_path {
        cfg.storage.db_path = db_path.clone();
    }
    if let Some(auto_create) = overrides.auto_create {
        cfg.auth.auto_create = auto_create;
    }
    if let Some(allow_direct_zero_auth) = overrides.allow_direct_zero_auth {
        cfg.game.allow_direct_zero_auth = allow_direct_zero_auth;
    }
    if let Some(exit_eof) = overrides.exit_on_stdin_eof {
        cfg.runtime.exit_on_stdin_eof = exit_eof;
    }
    if let Some(ready_file) = &overrides.ready_file {
        cfg.runtime.ready_file = Some(ready_file.clone());
    }
    if let Some(status_file) = &overrides.status_file {
        cfg.runtime.status_file = Some(status_file.clone());
    }

    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = env::temp_dir().join(format!("l2_server_cfg_{label}_{}_{nanos}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn parses_real_default_ini_from_worktree() {
        let default_ini = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/default.ini");
        // A developer's config/local.ini can override rates in a live checkout.
        let mut defaults = BTreeMap::new();
        merge_ini_file(&mut defaults, &default_ini).expect("load real default.ini");
        let cfg = build_server_config(&defaults, &CliOverrides::default()).expect("parse defaults");

        assert_eq!(cfg.auth.hostname, "0.0.0.0");
        assert_eq!(cfg.auth.port, 2106);
        assert_eq!(cfg.auth.protocol, 0xc621);
        assert_eq!(cfg.auth.blowfish_key, "_;5.]94-31==-%xT!^[$");
        assert!(cfg.auth.auto_create);

        assert_eq!(cfg.game.hostname, "0.0.0.0");
        assert_eq!(cfg.game.advertised_ip, [127, 0, 0, 1]);
        assert_eq!(cfg.game.port, 7777);
        assert_eq!(cfg.game.server_id, 1);
        assert_eq!(cfg.game.max_online, 1000);
        assert!(!cfg.game.pvp);
        assert_eq!(cfg.game.protocol, 656);
        assert_eq!(cfg.game.xor_key, [0u8; 8]);
        assert!(!cfg.game.allow_direct_zero_auth);
        assert_eq!(cfg.game.player_warehouse_slots, None);
        assert_eq!(cfg.game.buff_limit, 20);
        assert_eq!(cfg.game.debuff_reserved_slots, 0);
        assert_eq!(
            cfg.game.effect_slot_limits(),
            l2_hot_combat_core::EffectSlotLimits::CANONICAL_C4
        );

        assert_eq!(cfg.general.max_level, 78);
        assert_eq!(cfg.general.progression_preset, "x1");
        assert_eq!(cfg.general.exp_rate, 1.0);
        assert_eq!(cfg.general.sp_rate, 1.0);
        assert_eq!(cfg.general.adena_rate, 1.0);
        assert_eq!(cfg.general.drop_rate, 1.0);
        assert_eq!(cfg.general.spoil_rate, 1.0);
        assert_eq!(cfg.general.epic_drop_rate, 1.0);
        assert_eq!(cfg.general.quest_reward_rate, 1.0);
        assert_eq!(cfg.general.resolved_quest_exp_rate(), 1.0);
        assert_eq!(cfg.general.resolved_quest_sp_rate(), 1.0);
        assert_eq!(cfg.general.quest_adena_rate, None);
        assert_eq!(cfg.general.resolved_quest_adena_rate(), 1.0);
        assert_eq!(cfg.general.pk_death_drop_chance, 1.0);

        assert_eq!(
            cfg.storage.db_path,
            PathBuf::from("tmp/nodel2.sqlite")
        );
        assert_eq!(cfg.storage.checkpoint_interval_ms, 5000);
        assert_eq!(cfg.runtime.tick_hz, 32);
        assert_eq!(cfg.runtime.world_time_scale, 1.0);
    }

    #[test]
    fn parses_buff_limit_and_debuff_reserved_slots_policy() {
        let dir = make_temp_dir("effect_slot_limits");
        let ini = dir.join("slots.ini");

        // Unset keeps canonical C4 (20, 0).
        fs::write(&ini, "[GameServer]\n").expect("write ini");
        let cfg = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
            .expect("load default effect slot limits");
        assert_eq!(cfg.game.buff_limit, 20);
        assert_eq!(cfg.game.debuff_reserved_slots, 0);
        assert_eq!(
            cfg.game.effect_slot_limits(),
            l2_hot_combat_core::EffectSlotLimits::CANONICAL_C4
        );

        // Custom (20, 10) and out-of-range clamping.
        for (body, expected) in [
            ("buffLimit = 20\ndebuffReservedSlots = 10\n", (20, 10)),
            ("buffLimit = 99\n", (30, 0)),
            ("buffLimit = 25\ndebuffReservedSlots = 20\n", (25, 5)),
            ("buffLimit = 0\n", (1, 0)),
        ] {
            fs::write(&ini, format!("[GameServer]\n{body}")).expect("write ini");
            let cfg = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
                .expect("load clamped effect slot limits");
            assert_eq!(
                (cfg.game.buff_limit, cfg.game.debuff_reserved_slots),
                expected,
                "body {body:?}"
            );
            assert_eq!(
                (
                    cfg.game.effect_slot_limits().buff_limit,
                    cfg.game.effect_slot_limits().debuff_reserved_slots,
                ),
                expected,
                "helper mismatch for {body:?}"
            );
        }

        // Invalid non-integer / negative strings are rejected with ConfigError::InvalidValue.
        for (key, value) in [
            ("buffLimit", "-1"),
            ("buffLimit", "abc"),
            ("buffLimit", "20.5"),
            ("debuffReservedSlots", "-1"),
            ("debuffReservedSlots", "xyz"),
            ("debuffReservedSlots", "10.5"),
        ] {
            fs::write(&ini, format!("[GameServer]\n{key} = {value}\n")).expect("write ini");
            let err = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
                .expect_err("invalid effect slot limit must be rejected");
            match err {
                ConfigError::InvalidValue {
                    section,
                    key: err_key,
                    ..
                } => {
                    assert_eq!(section, "GameServer");
                    assert_eq!(err_key, key);
                }
                other => panic!("unexpected error for {key}={value:?}: {other:?}"),
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_player_warehouse_slots_override_policy() {
        let dir = make_temp_dir("warehouse_slots");
        for (value, expected) in [
            ("", None),
            ("1", Some(1)),
            ("300", Some(300)),
            ("1000", Some(1000)),
        ] {
            let ini = dir.join("slots.ini");
            fs::write(&ini, format!("[GameServer]\nplayerWarehouseSlots = {value}\n"))
                .expect("write ini");
            let cfg = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
                .expect("load config");
            assert_eq!(cfg.game.player_warehouse_slots, expected, "value {value:?}");
        }
        for value in ["0", "1001", "-1", "abc", "300.5"] {
            let ini = dir.join("slots-invalid.ini");
            fs::write(&ini, format!("[GameServer]\nplayerWarehouseSlots = {value}\n"))
                .expect("write ini");
            let err = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
                .expect_err("invalid legacy override must be rejected");
            match err {
                ConfigError::InvalidValue { section, key, .. } => {
                    assert_eq!(section, "GameServer");
                    assert_eq!(key, "playerWarehouseSlots");
                }
                other => panic!("unexpected error for {value:?}: {other:?}"),
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_epic_drop_chance_rate_override() {
        let dir = make_temp_dir("epic_rate");
        let ini = dir.join("epic.ini");
        fs::write(&ini, "[General]\nepicDropChanceRate = 2.5\n").expect("write ini");
        let cfg = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
            .expect("load config");
        assert_eq!(cfg.general.epic_drop_rate, 2.5);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_quest_rates_and_pk_death_drop_chance() {
        let dir = make_temp_dir("quest_rates");
        let ini = dir.join("rates.ini");
        // questRewardRate is the fallback for quest EXP, SP and Adena.
        fs::write(
            &ini,
            "[General]\nquestRewardRate = 2.5\npkDeathDropChance = 0.4\n",
        )
        .expect("write ini");
        let cfg = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
            .expect("load config");
        assert_eq!(cfg.general.quest_reward_rate, 2.5);
        assert_eq!(cfg.general.resolved_quest_exp_rate(), 2.5);
        assert_eq!(cfg.general.resolved_quest_sp_rate(), 2.5);
        assert_eq!(cfg.general.resolved_quest_adena_rate(), 2.5);
        assert_eq!(cfg.general.pk_death_drop_chance, 0.4);

        // Specific questExpRate/questSpRate/questAdenaRate win over
        // questRewardRate regardless of INI key order (JS: rate ?? questRewardRate).
        fs::write(
            &ini,
            "[General]\nquestAdenaRate = 5.0\nquestExpRate = 3.0\nquestRewardRate = 2.0\n\
             questSpRate = 4.0\npkDeathDropChance = 1.5\n",
        )
        .expect("write ini");
        let cfg = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
            .expect("load config");
        assert_eq!(cfg.general.quest_reward_rate, 2.0);
        assert_eq!(cfg.general.resolved_quest_exp_rate(), 3.0);
        assert_eq!(cfg.general.resolved_quest_sp_rate(), 4.0);
        assert_eq!(cfg.general.quest_adena_rate, Some(5.0));
        assert_eq!(cfg.general.resolved_quest_adena_rate(), 5.0);
        // Canonical C4: out-of-range config falls back to 1.0.
        assert_eq!(cfg.general.pk_death_drop_chance, 1.0);

        // Blank questAdenaRate is treated as absent by get_opt and falls back
        // to questRewardRate (JS numberOr('') would fall back to 1 instead;
        // documented in the gap report and quest-adena-scaling vectors).
        fs::write(
            &ini,
            "[General]\nquestRewardRate = 3.0\nquestAdenaRate =\n",
        )
        .expect("write ini");
        let cfg = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
            .expect("load config with blank questAdenaRate");
        assert_eq!(cfg.general.quest_adena_rate, None);
        assert_eq!(cfg.general.resolved_quest_adena_rate(), 3.0);

        // Negative control: defaults keep every quest rate at x1 and the C4
        // KarmaRateDrop at 70%.
        let default_cfg = GeneralConfig::default();
        assert_eq!(default_cfg.quest_reward_rate, 1.0);
        assert_eq!(default_cfg.resolved_quest_exp_rate(), 1.0);
        assert_eq!(default_cfg.resolved_quest_sp_rate(), 1.0);
        assert_eq!(default_cfg.resolved_quest_adena_rate(), 1.0);
        assert_eq!(default_cfg.pk_death_drop_chance, 1.0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn world_time_scale_defaults_off_and_is_bounded() {
        // Default off: real time.
        assert_eq!(parse_world_time_scale(None), 1.0);
        assert_eq!(parse_world_time_scale(Some("")), 1.0);
        assert_eq!(parse_world_time_scale(Some("  ")), 1.0);
        assert_eq!(parse_world_time_scale(Some("not-a-number")), 1.0);
        assert_eq!(parse_world_time_scale(Some("0")), 1.0);
        assert_eq!(parse_world_time_scale(Some("-8")), 1.0);
        assert_eq!(parse_world_time_scale(Some("NaN")), 1.0);
        assert_eq!(parse_world_time_scale(Some("inf")), 1.0);
        // Valid factors are preserved; oversized factors are capped at 100x.
        assert_eq!(parse_world_time_scale(Some("8")), 8.0);
        assert_eq!(parse_world_time_scale(Some("2.5")), 2.5);
        assert_eq!(parse_world_time_scale(Some("100")), 100.0);
        assert_eq!(parse_world_time_scale(Some("5000")), 100.0);
    }

    #[test]
    fn world_time_scale_ini_key_is_clamped_and_validated() {
        let dir = make_temp_dir("timescale");
        let ini = dir.join("timescale.ini");
        fs::write(&ini, "[General]\nworldTimeScale = 8\n").expect("write");
        let cfg = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
            .expect("load 8x");
        assert_eq!(cfg.runtime.world_time_scale, 8.0);

        fs::write(&ini, "[General]\nworldTimeScale = 0.25\n").expect("write");
        let cfg = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
            .expect("load <1x");
        assert_eq!(cfg.runtime.world_time_scale, 1.0);

        fs::write(&ini, "[General]\nworldTimeScale = 1000\n").expect("write");
        let cfg = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
            .expect("load capped");
        assert_eq!(cfg.runtime.world_time_scale, 100.0);

        fs::write(&ini, "[General]\nworldTimeScale = fast\n").expect("write");
        let err = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
            .expect_err("non-numeric scale must be rejected");
        assert!(matches!(err, ConfigError::InvalidValue { .. }));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn decision_trace_does_not_require_developer_diagnostics() {
        let dir = make_temp_dir("bot-trace");
        let path = dir.join("overrides.ini");
        assert!(!super::BotPopulationConfig::default().decision_trace);
        assert!(!super::BotPopulationConfig::default().developer_diagnostics);
        for (trace, counters) in [(true, false), (false, true)] {
            fs::write(&path, format!("[BotPopulation]\ndecisionTrace={trace}\ndeveloperDiagnostics={counters}\n")).unwrap();
            let cfg = load_config_with_env(Some(&path), None, None, &CliOverrides::default()).unwrap();
            assert_eq!(cfg.bot_population.decision_trace, trace);
            if std::env::var("BOT_DEVELOPER_DIAGNOSTICS").is_err() {
                assert_eq!(cfg.bot_population.developer_diagnostics, counters);
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cold_competition_switches_can_be_set_independently() {
        let dir = make_temp_dir("cold-competition");
        let path = dir.join("overrides.ini");
        fs::write(&path, "[BotPopulation]\ncoldCompetitionActionsEnabled=true\ncoldCompetitionConflictsEnabled=false\ncoldCompetitionPvpEnabled=false\nknowledgeErrorsEnabled=false\n").unwrap();
        let cfg = load_config_with_env(Some(&path), None, None, &CliOverrides::default()).unwrap();
        assert!(cfg.bot_population.cold_competition_actions_enabled);
        assert!(!cfg.bot_population.cold_competition_conflicts_enabled);
        assert!(!cfg.bot_population.cold_competition_pvp_enabled);
        assert!(!cfg.bot_population.knowledge_errors_enabled);
        assert!(super::BotPopulationConfig::default().knowledge_errors_enabled);
        assert!(super::BotPopulationConfig::default().cold_competition_pvp_enabled);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn supports_ini_layering_and_cli_overrides() {
        let dir = make_temp_dir("layering");
        let base = dir.join("default.ini");
        let shared = dir.join("shared.ini");
        let local = dir.join("local.ini");
        let explicit = dir.join("override.ini");

        fs::write(
            &base,
            "[AuthServer]\nport = 2106\nprotocol = 0xc621\n[GameServer]\nport = 7777\n[Database]\npath = tmp/base.sqlite\n",
        )
        .expect("write base");
        fs::write(
            &shared,
            "[GameServer]\nadvertisedHostname = 10.20.30.40\nmaxOnline = 250\nallowDirectZeroAuth = true\n[General]\nexpRate = 3.5\n",
        )
        .expect("write shared");
        fs::write(&local, "[AuthServer]\nport = 3106\nautoCreate = false\n").expect("write local");
        fs::write(
            &explicit,
            "[AuthServer]\nport = 4106\n[GameServer]\npvp = true\nallowDirectZeroAuth = false\n",
        )
        .expect("write explicit");

        // Without L2NODE_CONFIG_FILE: base -> shared -> local
        let cfg_local = load_config_with_env(
            Some(&base),
            Some(&shared),
            None,
            &CliOverrides::default(),
        )
        .expect("load with local.ini");
        assert_eq!(cfg_local.auth.port, 3106);
        assert!(!cfg_local.auth.auto_create);
        assert_eq!(cfg_local.game.advertised_ip, [10, 20, 30, 40]);
        assert_eq!(cfg_local.game.max_online, 250);
        assert!(cfg_local.game.allow_direct_zero_auth);
        assert_eq!(cfg_local.general.exp_rate, 3.5);
        assert_eq!(cfg_local.general.sp_rate, 3.5);
        assert_eq!(
            cfg_local.storage.db_path,
            PathBuf::from("tmp/base.sqlite")
        );

        // With L2NODE_CONFIG_FILE: local.ini is skipped, explicit override applied, plus CLI overrides
        let cli = CliOverrides {
            auth_port: Some(0),
            game_port: Some(0),
            advertised_ip: Some([192, 168, 1, 55]),
            auto_create: Some(true),
            allow_direct_zero_auth: Some(true),
            exit_on_stdin_eof: Some(true),
            db_path: Some(dir.join("custom_persist")),
            data_dir: Some(dir.join("custom_data")),
            ready_file: Some(dir.join("ready.txt")),
            ..CliOverrides::default()
        };
        let cfg_override = load_config_with_env(
            Some(&base),
            Some(&shared),
            Some(&explicit),
            &cli,
        )
        .expect("load with L2NODE_CONFIG_FILE");
        // local.ini's autoCreate = false was skipped, and CLI set auto_create = true
        assert!(cfg_override.auth.auto_create);
        // Ephemeral bind port 0 works for both auth and game
        assert_eq!(cfg_override.auth.port, 0);
        assert_eq!(cfg_override.game.port, 0);
        assert!(cfg_override.game.pvp);
        assert!(cfg_override.game.allow_direct_zero_auth);
        assert_eq!(cfg_override.game.advertised_ip, [192, 168, 1, 55]);
        assert!(cfg_override.runtime.exit_on_stdin_eof);
        assert_eq!(cfg_override.storage.db_path, dir.join("custom_persist"));
        assert_eq!(cfg_override.runtime.data_dir, dir.join("custom_data"));
        assert_eq!(cfg_override.runtime.ready_file, Some(dir.join("ready.txt")));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_max_level_above_c4_cap_and_bad_ipv4() {
        let dir = make_temp_dir("validation");
        let high_level_ini = dir.join("high_level.ini");
        fs::write(&high_level_ini, "[General]\nmaxLevel = 79\n").expect("write");
        let err = load_config_with_env(
            Some(&high_level_ini),
            None,
            None,
            &CliOverrides::default(),
        )
        .expect_err("maxLevel > 78 must be rejected");
        assert!(matches!(err, ConfigError::InvalidValue { .. }));

        let zero_level_ini = dir.join("zero_level.ini");
        fs::write(&zero_level_ini, "[General]\nmaxLevel = 0\n").expect("write");
        assert!(load_config_with_env(
            Some(&zero_level_ini),
            None,
            None,
            &CliOverrides::default(),
        )
        .is_err());

        let bad_ip_ini = dir.join("bad_ip.ini");
        fs::write(&bad_ip_ini, "[GameServer]\nadvertisedHostname = 999.1.2.3\n").expect("write");
        assert!(load_config_with_env(
            Some(&bad_ip_ini),
            None,
            None,
            &CliOverrides::default(),
        )
        .is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn progression_content_cap_is_validated_and_clamps_effective_max_level() {
        let dir = make_temp_dir("progression");
        let ini = dir.join("progression.ini");

        fs::write(
            &ini,
            "[General]\nmaxLevel = 60\n[Progression]\ncontentCap = 40\n",
        )
        .expect("write");
        let cfg = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
            .expect("load progression config");
        assert_eq!(cfg.general.max_level, 60);
        assert_eq!(cfg.progression.content_cap, Some(40));
        assert_eq!(cfg.effective_max_level(), 40);

        // No [Progression] section: the effective cap is General.maxLevel.
        fs::write(&ini, "[General]\nmaxLevel = 60\n").expect("write");
        let cfg = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
            .expect("load config without contentCap");
        assert_eq!(cfg.progression.content_cap, None);
        assert_eq!(cfg.effective_max_level(), 60);
        assert_eq!(ServerConfig::default().effective_max_level(), C4_MAX_LEVEL);

        // contentCap above General.maxLevel is rejected.
        fs::write(
            &ini,
            "[General]\nmaxLevel = 60\n[Progression]\ncontentCap = 61\n",
        )
        .expect("write");
        let err = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
            .expect_err("contentCap > maxLevel must be rejected");
        assert!(matches!(err, ConfigError::InvalidValue { .. }));

        // contentCap must be a positive integer.
        for bad in ["0", "-1", "abc"] {
            fs::write(&ini, format!("[Progression]\ncontentCap = {bad}\n")).expect("write");
            let err = load_config_with_env(Some(&ini), None, None, &CliOverrides::default())
                .expect_err("invalid contentCap must be rejected");
            assert!(
                matches!(err, ConfigError::InvalidValue { .. }),
                "contentCap={bad} produced {err:?}"
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_ini_preserves_semicolons_and_strips_quotes() {
        let map = parse_ini(
            "; comment line\n# hash comment\n[AuthServer]\nblowfishKey = \"_;5.]94-31==-%xT!^[$\"\nprotocol = '0xc621'\n",
        );
        assert_eq!(
            map["AuthServer"]["blowfishKey"],
            "_;5.]94-31==-%xT!^[$"
        );
        assert_eq!(map["AuthServer"]["protocol"], "0xc621");
    }
}

#[cfg(test)]
mod native_section_tests {
    use super::*;

    #[test]
    fn parses_living_world_sections_and_fractional_siege_interval() {
        let mut ini = BTreeMap::new();
        let section = |ini: &mut BTreeMap<String, BTreeMap<String, String>>, name: &str, pairs: &[(&str, &str)]| {
            let mut map = BTreeMap::new();
            for (k, v) in pairs {
                map.insert(k.to_string(), v.to_string());
            }
            ini.insert(name.to_string(), map);
        };
        section(
            &mut ini,
            "WorldObserver",
            &[("enabled", "true"), ("hostname", "127.0.0.1"), ("port", "18088")],
        );
        section(
            &mut ini,
            "BotPopulation",
            &[
                ("enabled", "false"),
                ("starterBotsPerRace", "7"),
                ("partyMaxSize", "9"),
                ("globalChatChance", "0.42"),
                ("globalChatMinIntervalMs", "19000"),
                ("marketTradeChatEnabled", "false"),
                ("chatReactionChance", "1.7"),
                ("clanChatEnabled", "false"),
                ("clanChatMinIntervalMs", "32000"),
                ("staticShotsDisabled", "true"),
                ("staticBuyersDisabled", "true"),
                ("opportunisticRaidIntervalMs", "4000"),
                ("opportunisticRaidMemberCooldownMs", "8000"),
                ("opportunisticRaidMaxParties", "4"),
                ("opportunisticRaidAliveFraction", "0.75"),
                ("opportunisticRaidMaxFightSeconds", "480"),
                ("opportunisticRaidShotReserve", "1.75"),
                ("opportunisticRaidExpeditionMs", "1200000"),
                ("maxPlayingPopulation", "123"),
                ("activationRadius", "4000"),
                ("cooldownRadius", "8000"),
                ("cooldownGraceMs", "40000"),
                ("generatedColdBatchSize", "9"),
            ],
        );
        section(
            &mut ini,
            "ClanSimulation",
            &[
                ("enabled", "false"),
                ("founderMinLevel", "12"),
                ("founderTopShare", "0.12"),
                ("founderMinPartyHistory", "2"),
                ("existingClanSuitabilityThreshold", "0.64"),
                ("resolveBatchSize", "19"),
                ("operationMinMembers", "4"),
                ("operationMaxMembers", "3"),
                ("operationMaxTargetLevelGap", "7"),
                ("founderQuorum", "4"),
                ("maxBotClans", "6"),
                ("resolveIntervalMs", "5000"),
            ],
        );
        section(
            &mut ini,
            "Sieges",
            &[
                ("enabled", "true"),
                ("botSieges", "false"),
                ("intervalDays", "0.125"),
                ("registrationLeadMinutes", "15"),
                ("durationMinutes", "60"),
            ],
        );
        section(&mut ini, "ClanWars", &[("enabled", "false")]);
        section(
            &mut ini,
            "SevenSigns",
            &[
                ("enabled", "true"),
                ("botParticipation", "false"),
                ("restrictDungeons", "true"),
                ("changeHour", "19"),
                ("castling", "ignored"),
            ],
        );
        let cfg = build_server_config(&ini, &CliOverrides::default()).unwrap();
        assert!(cfg.observer.enabled);
        assert_eq!(cfg.observer.port, 18088);
        assert!(!cfg.bot_population.enabled);
        assert_eq!(cfg.bot_population.starter_bots_per_race, 7);
        assert_eq!(BotPopulationConfig::default().party_max_size, 5);
        assert_eq!(cfg.bot_population.party_max_size, 9);
        for invalid in ["1", "10"] {
            section(&mut ini, "BotPopulation", &[("partyMaxSize", invalid)]);
            assert!(build_server_config(&ini, &CliOverrides::default()).is_err());
        }
        assert_eq!(cfg.bot_population.max_playing_population, 123);
        let population = &cfg.bot_population;
        assert_eq!(population.global_chat_chance, 0.42);
        assert_eq!(population.global_chat_min_interval_ms, 19000);
        assert!(!population.market_trade_chat_enabled);
        assert_eq!(population.chat_reaction_chance, 1.0);
        assert!(!population.clan_chat_enabled);
        assert_eq!(population.clan_chat_min_interval_ms, 32000);
        assert!(population.static_shots_disabled);
        assert!(population.static_buyers_disabled);
        assert_eq!(population.opportunistic_raid_interval_ms, 4000);
        assert_eq!(population.opportunistic_raid_member_cooldown_ms, 8000);
        assert_eq!(population.opportunistic_raid_max_parties, 4);
        assert_eq!(population.opportunistic_raid_alive_fraction, 0.75);
        assert_eq!(population.opportunistic_raid_max_fight_seconds, 480.);
        assert_eq!(population.opportunistic_raid_shot_reserve, 1.75);
        assert_eq!(population.opportunistic_raid_expedition_ms, 1200000);
        assert_eq!(cfg.bot_population.activation_radius, 4000.0);
        assert_eq!(cfg.bot_population.cooldown_radius, 8000.0);
        assert_eq!(cfg.bot_population.cooldown_grace_ms, 40000);
        assert_eq!(cfg.bot_population.generated_cold_batch_size, 9);
        assert!(!cfg.clan_simulation.enabled);
        assert_eq!(cfg.clan_simulation.founder_min_level, 12);
        assert_eq!(cfg.clan_simulation.founder_top_share, 0.12);
        assert_eq!(cfg.clan_simulation.founder_min_party_history, 2);
        assert_eq!(cfg.clan_simulation.existing_clan_suitability_threshold, 0.64);
        assert_eq!(cfg.clan_simulation.resolve_batch_size, 19);
        assert_eq!(cfg.clan_simulation.operation_min_members, 4);
        assert_eq!(cfg.clan_simulation.operation_max_members, 4);
        assert_eq!(cfg.clan_simulation.operation_max_target_level_gap, 7);
        assert_eq!(cfg.clan_simulation.founder_quorum, 4);
        assert_eq!(cfg.clan_simulation.max_bot_clans, 6);
        assert!(cfg.sieges.enabled);
        assert!(!cfg.sieges.bot_sieges);
        assert_eq!(cfg.sieges.interval_days, 0.125);
        assert_eq!(cfg.sieges.registration_lead_minutes, 15.0);
        assert_eq!(cfg.sieges.duration_minutes, 60.0);
        assert!(!cfg.clan_wars.enabled);
        assert!(cfg.seven_signs.enabled);
        assert!(!cfg.seven_signs.bot_participation);
        assert_eq!(cfg.seven_signs.change_hour, 19);
    }

    #[test]
    fn bot_population_respects_explicit_limits() {
        let ini = parse_ini(
            "[BotPopulation]\nmaxBots = 9999\nmaxPlayingPopulation = 5000\n",
        );
        let cfg = build_server_config(&ini, &CliOverrides::default()).unwrap();
        assert_eq!(cfg.bot_population.max_bots, 9999);
        assert_eq!(
            cfg.bot_population.max_playing_population,
            5000
        );

        let ini_exact = parse_ini(
            "[BotPopulation]\nmaxBots = 2000\nmaxPlayingPopulation = 2000\n",
        );
        let cfg_exact = build_server_config(&ini_exact, &CliOverrides::default()).unwrap();
        assert_eq!(cfg_exact.bot_population.max_bots, 2000);
        assert_eq!(cfg_exact.bot_population.max_playing_population, 2000);
    }

    #[test]
    fn tracked_c4_player_profile_disables_every_bot_subsystem() {
        let profile = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../config/profiles/c4-player.ini");
        let cfg = load_config_with_env(Some(&profile), None, None, &CliOverrides::default())
            .expect("load tracked c4-player profile");
        assert!(!cfg.bot_population.enabled, "[BotPopulation] enabled must be false");
        assert!(!cfg.bot_population.background_resolver_enabled);
        assert!(!cfg.bot_population.background_party_enabled);
        assert!(!cfg.bot_population.opportunistic_raids_enabled);
        assert!(!cfg.clan_simulation.enabled, "[ClanSimulation] enabled must be false");
        assert!(!cfg.clan_wars.enabled, "[ClanWars] enabled must be false");
        assert!(!cfg.sieges.enabled, "[Sieges] enabled must be false");
        assert!(!cfg.sieges.bot_sieges, "[Sieges] botSieges must be false");
        assert!(!cfg.seven_signs.bot_participation, "[SevenSigns] botParticipation must be false");
        assert_eq!(cfg.storage.db_path, PathBuf::from("tmp/no-bots/nodel2.sqlite"));
        assert_eq!(cfg.auth.port, 21106);
        assert_eq!(cfg.game.port, 27777);
        assert!(cfg.observer.enabled);
        assert_eq!(cfg.observer.port, 28088);
        assert!(cfg.game.allow_direct_zero_auth);
        assert_eq!(cfg.general.epoch_offset_ms, 0);
        assert_eq!(cfg.sieges.door_hp_scale, 1.0);
        assert_eq!(cfg.sieges.seal_cast_ms, 0);
    }

    #[test]
    fn parses_enchant_section_and_rejects_out_of_range_chance() {
        let dir = std::env::temp_dir().join(format!(
            "l2_enchant_cfg_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("enchant.ini");
        std::fs::write(
            &path,
            "[Enchant]\nweaponChance = 75\nmageWeaponChance = 45\narmorChance = 60\naccessoryChance = 55\nblessedWeaponChance = 80\nblessedMageWeaponChance = 50\nblessedArmorChance = 62\nblessedAccessoryChance = 58\ncrystalWeaponChance = 90\ncrystalMageWeaponChance = 48\ncrystalArmorChance = 65\ncrystalAccessoryChance = 59\nmaxWeapon = 16\nmaxArmor = 12\nmaxAccessory = 10\nsafeMax = 4\nsafeMaxFull = 5\n",
        )
        .unwrap();
        let cfg = load_config_with_env(Some(&path), None, None, &CliOverrides::default())
            .expect("parse valid [Enchant]");
        assert_eq!(cfg.enchant.weapon_chance, 75.0);
        assert_eq!(cfg.enchant.mage_weapon_chance, 45.0);
        assert_eq!(cfg.enchant.armor_chance, 60.0);
        assert_eq!(cfg.enchant.accessory_chance, 55.0);
        assert_eq!(cfg.enchant.blessed_weapon_chance, 80.0);
        assert_eq!(cfg.enchant.blessed_mage_weapon_chance, 50.0);
        assert_eq!(cfg.enchant.blessed_armor_chance, 62.0);
        assert_eq!(cfg.enchant.blessed_accessory_chance, 58.0);
        assert_eq!(cfg.enchant.crystal_weapon_chance, 90.0);
        assert_eq!(cfg.enchant.crystal_mage_weapon_chance, 48.0);
        assert_eq!(cfg.enchant.crystal_armor_chance, 65.0);
        assert_eq!(cfg.enchant.crystal_accessory_chance, 59.0);
        assert_eq!(cfg.enchant.max_weapon, 16);
        assert_eq!(cfg.enchant.max_armor, 12);
        assert_eq!(cfg.enchant.max_accessory, 10);
        assert_eq!(cfg.enchant.safe_max, 4);
        assert_eq!(cfg.enchant.safe_max_full, 5);

        for bad in [
            "[Enchant]\nweaponChance = 101\n",
            "[Enchant]\nweaponChance = -1\n",
            "[Enchant]\nweaponChance = NaN\n",
            "[Enchant]\nmaxWeapon = -1\n",
        ] {
            std::fs::write(&path, bad).unwrap();
            assert!(
                load_config_with_env(Some(&path), None, None, &CliOverrides::default()).is_err(),
                "invalid [Enchant] config must be rejected: {bad}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_general_raid_boss_balance_flag() {
        let dir = std::env::temp_dir().join(format!(
            "l2_cfg_rbb_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.ini");

        std::fs::write(&path, "[General]\n").unwrap();
        let cfg = load_config_with_env(Some(&path), None, None, &CliOverrides::default()).unwrap();
        assert!(!cfg.general.raid_boss_balance, "default must be false");

        std::fs::write(&path, "[General]\nraidBossBalance = true\n").unwrap();
        let cfg = load_config_with_env(Some(&path), None, None, &CliOverrides::default()).unwrap();
        assert!(cfg.general.raid_boss_balance, "true must enable flag");

        std::fs::write(&path, "[General]\nraidBossBalance = false\n").unwrap();
        let cfg = load_config_with_env(Some(&path), None, None, &CliOverrides::default()).unwrap();
        assert!(!cfg.general.raid_boss_balance, "explicit false must keep flag off");

        std::fs::write(&path, "[General]\nraidBossBalance = maybe\n").unwrap();
        assert!(
            load_config_with_env(Some(&path), None, None, &CliOverrides::default()).is_err(),
            "invalid boolean must be rejected"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_general_auto_shortcut_flags() {
        let dir = std::env::temp_dir().join(format!(
            "l2_cfg_auto_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.ini");

        std::fs::write(&path, "[General]\n").unwrap();
        let cfg = load_config_with_env(Some(&path), None, None, &CliOverrides::default()).unwrap();
        assert!(!cfg.general.auto_learn_skills);
        assert!(!cfg.general.auto_class_master);

        std::fs::write(&path, "[General]\nautoLearnSkills = true\nautoClassMaster = true\n").unwrap();
        let cfg = load_config_with_env(Some(&path), None, None, &CliOverrides::default()).unwrap();
        assert!(cfg.general.auto_learn_skills);
        assert!(cfg.general.auto_class_master);

        std::fs::write(&path, "[General]\nauto_learn_skills = true\nauto_class_master = false\n").unwrap();
        let cfg = load_config_with_env(Some(&path), None, None, &CliOverrides::default()).unwrap();
        assert!(cfg.general.auto_learn_skills);
        assert!(!cfg.general.auto_class_master);

        std::fs::write(&path, "[General]\nautoLearnSkills = invalid\n").unwrap();
        assert!(load_config_with_env(Some(&path), None, None, &CliOverrides::default()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_player_rate_drop_and_limit() {
        let dir = std::env::temp_dir().join(format!(
            "l2_cfg_drop_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.ini");

        std::fs::write(&path, "[General]\n").unwrap();
        let cfg = load_config_with_env(Some(&path), None, None, &CliOverrides::default()).unwrap();
        assert_eq!(cfg.general.player_rate_drop, 1.0);
        assert_eq!(cfg.general.player_drop_limit, 5);

        std::fs::write(&path, "[General]\nplayerRateDrop = 100\nplayerDropLimit = 5\n").unwrap();
        let cfg = load_config_with_env(Some(&path), None, None, &CliOverrides::default()).unwrap();
        assert_eq!(cfg.general.player_rate_drop, 100.0);
        assert_eq!(cfg.general.player_drop_limit, 5);

        std::fs::write(&path, "[General]\nplayerRateDrop = 250\n").unwrap();
        let cfg = load_config_with_env(Some(&path), None, None, &CliOverrides::default()).unwrap();
        assert_eq!(cfg.general.player_rate_drop, 100.0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_reversed_or_empty_olympiad_window() {
        let dir = std::env::temp_dir().join(format!(
            "l2_cfg_oly_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.ini");

        for bad in [
            "[Olympiad]\nwindowStartHour = 22\nwindowEndHour = 20\n",
            "[Olympiad]\nwindowStartHour = 20\nwindowEndHour = 20\n",
        ] {
            std::fs::write(&path, bad).unwrap();
            let err = load_config_with_env(Some(&path), None, None, &CliOverrides::default())
                .expect_err("reversed/empty Olympiad window must fail");
            assert!(err.to_string().contains("windowEndHour"), "unexpected err: {err}");
        }

        std::fs::write(&path, "[Olympiad]\nwindowStartHour = 0\nwindowEndHour = 24\n").unwrap();
        let ok = load_config_with_env(Some(&path), None, None, &CliOverrides::default()).unwrap();
        assert_eq!((ok.olympiad.window_start_hour, ok.olympiad.window_end_hour), (0, 24));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn raid_minion_respawn_sec_defaults_and_clamps() {
        let dir = std::env::temp_dir().join(format!("l2_cfg_raid_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.ini");
        std::fs::write(&path, "[General]\n").unwrap();
        let cfg = load_config_with_env(Some(&path), None, None, &CliOverrides::default()).unwrap();
        assert_eq!(cfg.general.raid_minion_respawn_sec, 300);

        std::fs::write(&path, "[General]\nraidMinionRespawnSec = 3\n").unwrap();
        let cfg = load_config_with_env(Some(&path), None, None, &CliOverrides::default()).unwrap();
        assert_eq!(cfg.general.raid_minion_respawn_sec, 3);

        std::fs::write(&path, "[General]\nraidMinionRespawnSec = 0\n").unwrap();
        let cfg = load_config_with_env(Some(&path), None, None, &CliOverrides::default()).unwrap();
        assert_eq!(cfg.general.raid_minion_respawn_sec, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
