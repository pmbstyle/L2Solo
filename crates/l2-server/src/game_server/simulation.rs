//! Configuration and state for the native living-world simulation
//! (Seven Signs, bots, clans, sieges). The player-facing game loop owns one
//! `WorldSim` inside `WorldState`.

use crate::config::{
    BotPopulationConfig, ClanSimulationConfig, ClanWarsConfig, GeneralConfig, OlympiadConfig, RiftConfig, SevenSignsConfig,
    SiegesConfig, ServerConfig, ProgressionConfig,
};
use crate::observer::ObserverShared;
use std::path::PathBuf;
use std::sync::Arc;

use super::bots::BotsRuntime;
use super::seven_signs::SevenSignsState;
use super::siege::CastleState;

/// Simulation options derived from the layered server configuration.
#[derive(Clone)]
pub struct SimulationConfig {
    pub general: GeneralConfig,
    pub progression: ProgressionConfig,
    pub seven_signs: SevenSignsConfig,
    pub olympiad: OlympiadConfig,
    pub rift: RiftConfig,
    pub bot_population: BotPopulationConfig,
    pub clan_simulation: ClanSimulationConfig,
    pub sieges: SiegesConfig,
    pub clan_wars: ClanWarsConfig,
    pub enchant: l2_items_core::enchant_rules::EnchantConfig,
    /// Observer instance (when enabled) that receives the live world projection.
    pub observer: Option<Arc<ObserverShared>>,
    /// Data directory (used for on-demand geodata region loading).
    pub data_dir: PathBuf,
    /// Geodata directory (`.l2j` region files); the launcher may install it
    /// outside the checkout and pass it via `L2NODE_GEODATA_DIR`.
    pub geodata_dir: PathBuf,
    /// Optional launcher status file refreshed by the game loop.
    pub status_file: Option<PathBuf>,
    /// Bounded world time acceleration factor (`1.0` = real time / off).
    /// Wired into `WallClock` so accelerated QA runs advance living-world time
    /// without changing the default real-time behavior.
    pub world_time_scale: f64,
    /// Optional legacy `[GameServer] playerWarehouseSlots` flat personal
    /// warehouse capacity override (1..=1000). `None` keeps the C4
    /// race/Expand Storage (1371) capacity policy.
    pub player_warehouse_slots: Option<u16>,
    /// Normalized `[GameServer]` active-effect slot pool limits (`buffLimit`,
    /// `debuffReservedSlots`), defaulting to canonical C4 `(20, 0)`.
    pub effect_slot_limits: l2_hot_combat_core::EffectSlotLimits,
}

impl std::fmt::Debug for SimulationConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SimulationConfig")
            .field("general", &self.general)
            .field("seven_signs", &self.seven_signs)
            .field("olympiad", &self.olympiad)
            .field("bot_population", &self.bot_population)
            .field("clan_simulation", &self.clan_simulation)
            .field("sieges", &self.sieges)
            .field("clan_wars", &self.clan_wars)
            .field("enchant", &self.enchant)
            .field("observer", &self.observer.is_some())
            .field("world_time_scale", &self.world_time_scale)
            .field("player_warehouse_slots", &self.player_warehouse_slots)
            .field("effect_slot_limits", &self.effect_slot_limits)
            .finish()
    }
}

impl Default for SimulationConfig {
    fn default() -> Self {
        // Legacy in-process tests boot `GameServer::start` without parsed INI
        // features; every optional living-world subsystem stays off until the
        // runtime configuration enables it.
        Self {
            general: GeneralConfig::default(),
            progression: ProgressionConfig::default(),
            seven_signs: SevenSignsConfig {
                enabled: false,
                ..SevenSignsConfig::default()
            },
            olympiad: OlympiadConfig::default(),
            rift: RiftConfig::default(),
            bot_population: BotPopulationConfig {
                enabled: false,
                ..BotPopulationConfig::default()
            },
            clan_simulation: ClanSimulationConfig {
                enabled: false,
                ..ClanSimulationConfig::default()
            },
            sieges: SiegesConfig {
                enabled: false,
                ..SiegesConfig::default()
            },
            clan_wars: ClanWarsConfig { enabled: false, ..Default::default() },
            enchant: l2_items_core::enchant_rules::EnchantConfig::default(),
            observer: None,
            data_dir: PathBuf::from("data"),
            geodata_dir: PathBuf::from("data/Geodata"),
            status_file: None,
            world_time_scale: l2_sim_clock::MIN_WALL_TIME_SCALE,
            player_warehouse_slots: None,
            effect_slot_limits: l2_hot_combat_core::EffectSlotLimits::CANONICAL_C4,
        }
    }
}

impl SimulationConfig {
    /// Build the simulation configuration from the parsed INI configuration.
    pub fn from_server(config: &ServerConfig) -> Self {
        Self {
            general: config.general.clone(),
            progression: config.progression.clone(),
            seven_signs: config.seven_signs.clone(),
            olympiad: config.olympiad.clone(),
            rift: config.rift.clone(),
            bot_population: config.bot_population.clone(),
            clan_simulation: config.clan_simulation.clone(),
            sieges: config.sieges.clone(),
            clan_wars: config.clan_wars.clone(),
            enchant: config.enchant.clone(),
            observer: None,
            data_dir: config.runtime.data_dir.clone(),
            geodata_dir: std::env::var_os("L2NODE_GEODATA_DIR")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| config.runtime.data_dir.join("Geodata")),
            status_file: config.runtime.status_file.clone(),
            world_time_scale: config.runtime.world_time_scale,
            player_warehouse_slots: config.game.player_warehouse_slots,
            effect_slot_limits: config.game.effect_slot_limits(),
        }
    }

    /// Effective character level cap from the configured `General.maxLevel` and
    /// optional `Progression.contentCap` stage cap.
    pub fn effective_max_level(&self) -> u32 {
        self.general
            .max_level
            .min(self.progression.content_cap.unwrap_or(self.general.max_level))
    }
}

/// Mutable simulation state stored alongside the hot world.
#[derive(Default)]
pub(super) struct WorldSim {
    pub config: SimulationConfig,
    pub seven_signs: SevenSignsState,
    pub olympiad: super::olympiad::OlympiadState,
    pub sieges: Vec<CastleState>,
    #[cfg(feature = "bots")]
    pub siege_fields: super::siege::field_state::Journal,
    pub sieges_initialized: bool,
    pub last_siege_tick_ms: i64,
    pub cleared_siege_registrations: Vec<u32>,
    pub living: BotsRuntime,
    #[cfg(feature = "bots")]
    pub inference: Option<Box<super::bots::inference::Gateway<super::bots::inference::Work>>>,
    pub alliance: super::alliance::Board,
    pub inventory_reader: Option<crate::persistence::InventoryReader>,
    pub wal_worker: Option<super::wal_worker::WalWorker>,
    pub last_status_write_ms: i64,
    pub last_manor_tick_ms: i64,
    /// Epoch milliseconds at simulation start; `WallClock` is monotonic, so
    /// wall-clock timestamps add this origin.
    pub epoch_origin_ms: i64,
    /// Player party registry (runtime-only; C4 does not persist party membership).
    pub parties: super::party::PartyRegistry,
    /// Active Dimensional Rift room registry (runtime-only).
    pub rift: super::rift::RiftState,
    /// Active Four Sepulchers wing run registry (runtime-only).
    pub sepulchers: super::sepulchers::SepulcherState,
    /// Scheduled C4 boats & ferries (Layer 1, runtime-only).
    pub vehicles: super::vehicles::VehicleManager,
    /// Scheduled C4 Monster Derby Track state (Layer 1, runtime-only).
    pub monrace: super::monrace::MonRaceManager,
    /// Active persisted clan wars (player and autonomous declarations) `(attacker_clan_id, defender_clan_id)`.
    pub player_clan_wars: std::collections::HashSet<(i64, i64)>,
    pub next_clan_hall_tick_ms: i64,
    /// Owned clan-hall HP/MP regen zones keyed by `owner_clan_id` for lock-free
    /// movement/restart regen updates.
    pub clan_hall_regen_zones: std::collections::HashMap<i64, ClanHallRegenZone>,
    /// Active castle HP/MP recovery rates keyed by `castle_id` for lock-free regen updates.
    pub castle_regen_cache: std::collections::HashMap<u32, CastleRegenCache>,
    /// Active SA procs, Cheap Shot, and Miser tables loaded from `config.data_dir`.
    pub weapon_sa_procs: Arc<super::combat::WeaponSaProcCatalog>,
    /// Optional deterministic clock override used by manual tick benchmarks.
    pub manual_now_ms: Option<u64>,
}

/// Cached owned clan-hall bounds and HP/MP regen percentages for one owning clan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ClanHallRegenZone {
    pub hall_id: i64,
    pub spawn: (i32, i32, i32),
    pub bounds: Option<(i32, i32, i32, i32, i32, i32)>,
    pub support_level: i64,
    pub exp_restore_pct: i64,
    pub hp_pct: f64,
    pub mp_pct: f64,
    pub service_due_at: i64,
}

/// Cached castle HP/MP recovery percentages and expiry timestamps (`0` = unset).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct CastleRegenCache {
    pub hp_pct: i64,
    pub hp_end_ms: i64,
    pub mp_pct: i64,
    pub mp_end_ms: i64,
}

impl WorldSim {
    pub(super) fn new(config: SimulationConfig, wall_clock_elapsed_ms: u64) -> Self {
        let now_epoch_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let epoch_origin_ms = now_epoch_ms
            .saturating_add(config.general.epoch_offset_ms)
            .saturating_sub(wall_clock_elapsed_ms as i64);
        let weapon_sa_procs = Arc::new(super::combat::load_weapon_sa_proc_catalog(&config.data_dir));
        Self {
            config,
            seven_signs: SevenSignsState::default(),
            olympiad: super::olympiad::OlympiadState::default(),
            sieges: Vec::new(),
            #[cfg(feature = "bots")]
            siege_fields: Default::default(),
            sieges_initialized: false,
            last_siege_tick_ms: 0,
            cleared_siege_registrations: Vec::new(),
            living: BotsRuntime::default(),
            #[cfg(feature = "bots")]
            inference: None,
            alliance: Default::default(),
            inventory_reader: None,
            wal_worker: None,
            last_status_write_ms: 0,
            last_manor_tick_ms: 0,
            epoch_origin_ms,
            parties: Default::default(),
            rift: Default::default(),
            sepulchers: Default::default(),
            vehicles: Default::default(),
            monrace: Default::default(),
            player_clan_wars: std::collections::HashSet::new(),
            next_clan_hall_tick_ms: 0,
            clan_hall_regen_zones: std::collections::HashMap::new(),
            castle_regen_cache: std::collections::HashMap::new(),
            weapon_sa_procs,
            manual_now_ms: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_server_threads_progression_content_cap() {
        let mut cfg = ServerConfig::default();
        cfg.general.max_level = 60;
        cfg.progression.content_cap = Some(40);
        let sim = SimulationConfig::from_server(&cfg);
        assert_eq!(sim.progression.content_cap, Some(40));
        assert_eq!(sim.effective_max_level(), 40);
    }

    #[test]
    fn from_server_threads_effect_slot_limits() {
        let mut cfg = ServerConfig::default();
        assert_eq!(
            SimulationConfig::from_server(&cfg).effect_slot_limits,
            l2_hot_combat_core::EffectSlotLimits::CANONICAL_C4
        );
        cfg.game.buff_limit = 20;
        cfg.game.debuff_reserved_slots = 10;
        assert_eq!(
            SimulationConfig::from_server(&cfg).effect_slot_limits,
            l2_hot_combat_core::EffectSlotLimits::clamped(20, 10)
        );
    }
}
