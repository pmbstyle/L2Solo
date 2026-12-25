#![forbid(unsafe_code)]
//! Unified LoginServer (`AuthServer`) + GameServer lifecycle for `l2-server`.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::auth_server::{
    AccountAuth, AuthCheckResult, AuthServer, AuthServerOptions, SessionAdmissionBook,
};
use crate::config::{ConfigError, ServerConfig};
use crate::data_loader::{DataLoadError, LoadedWorldData};
use crate::game_server::{GameServer, GameServerOptions, GameServerStats, SimulationConfig};
use crate::observer::{ObserverServer, ObserverShared};
use crate::persistence::{AccountAuthOutcome, StoreRecoveryStats, WorldStore};
use crate::rsa_raw::is_valid_account_name;

const DEFAULT_AOI_RADIUS: f64 = 2000.0;

/// [`AccountAuth`] adapter backed by a shared [`WorldStore`].
pub struct StoreAccountAuth(pub Arc<Mutex<WorldStore>>);

impl AccountAuth for StoreAccountAuth {
    fn authenticate(&self, username: &str, password: &str, auto_create: bool) -> AuthCheckResult {
        if !is_valid_account_name(username) {
            return AuthCheckResult::InvalidUsername;
        }
        let Ok(mut store) = self.0.lock() else {
            return AuthCheckResult::InternalError("world store lock poisoned".to_string());
        };
        match store.authenticate_account(username, password, auto_create) {
            Ok(AccountAuthOutcome::Authenticated(canonical_username)) => {
                AuthCheckResult::Authenticated { canonical_username }
            }
            Ok(AccountAuthOutcome::WrongPassword) => AuthCheckResult::WrongPassword,
            Ok(AccountAuthOutcome::NotFound) => AuthCheckResult::AccountNotFound,
            Err(err) => AuthCheckResult::InternalError(err.to_string()),
        }
    }
}

/// Error returned while initializing or running [`ServerRuntime`].
#[derive(Debug)]
pub enum ServerError {
    Config(ConfigError),
    Data(DataLoadError),
    Io(io::Error),
}

impl fmt::Display for ServerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(err) => write!(f, "configuration error: {err}"),
            Self::Data(err) => write!(f, "world data error: {err}"),
            Self::Io(err) => write!(f, "server I/O error: {err}"),
        }
    }
}

impl std::error::Error for ServerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Config(err) => Some(err),
            Self::Data(err) => Some(err),
            Self::Io(err) => Some(err),
        }
    }
}

impl From<ConfigError> for ServerError {
    fn from(err: ConfigError) -> Self {
        Self::Config(err)
    }
}

impl From<DataLoadError> for ServerError {
    fn from(err: DataLoadError) -> Self {
        Self::Data(err)
    }
}

impl From<io::Error> for ServerError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// Summary of bound ports, loaded catalog counts, and persistence recovery stats.
#[derive(Clone, Debug)]
pub struct ServerStartSummary {
    pub auth_port: u16,
    pub game_port: u16,
    pub observer_port: Option<u16>,
    pub items_loaded: usize,
    pub classes_loaded: usize,
    pub recovery: StoreRecoveryStats,
}

/// Owns the running `GameServer`, `AuthServer`, `LoadedWorldData`, and `WorldStore`.
pub struct ServerRuntime {
    config: ServerConfig,
    world_data: Arc<LoadedWorldData>,
    store: Arc<Mutex<WorldStore>>,
    admissions: SessionAdmissionBook,
    auth_server: Option<AuthServer>,
    game_server: Option<GameServer>,
    observer_server: Option<ObserverServer>,
    summary: ServerStartSummary,
    shut_down: bool,
}

fn shutdown_store(store: &Arc<Mutex<WorldStore>>) {
    if let Ok(mut guard) = store.lock() {
        let _ = guard.shutdown();
    }
}

fn write_file_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut f = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

fn write_ready_file(
    path: &Path,
    auth_port: u16,
    game_port: u16,
    observer_port: Option<u16>,
    recovery: &StoreRecoveryStats,
) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(format!(".tmp.{}", std::process::id()));
    let tmp_path = PathBuf::from(tmp_os);

    let observer_json = observer_port
        .map(|port| port.to_string())
        .unwrap_or_else(|| "null".to_string());
    let payload = format!(
        "{{\"authPort\":{},\"gamePort\":{},\"observerPort\":{},\"pid\":{},\"accounts\":{},\"characters\":{}}}\n",
        auth_port,
        game_port,
        observer_json,
        std::process::id(),
        recovery.accounts,
        recovery.characters,
    );

    if let Err(err) = write_file_synced(&tmp_path, payload.as_bytes()) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    const MAX_RENAME_ATTEMPTS: usize = 5;
    let mut attempt = 0;
    loop {
        match fs::rename(&tmp_path, path) {
            Ok(()) => return Ok(()),
            Err(err)
                if err.kind() == io::ErrorKind::PermissionDenied
                    && attempt + 1 < MAX_RENAME_ATTEMPTS =>
            {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(err) => {
                let _ = fs::remove_file(&tmp_path);
                return Err(err);
            }
        }
    }
}

impl ServerRuntime {
    /// Boots world data, crash-safe persistence, `GameServer`, and `AuthServer`.
    pub fn start(config: ServerConfig) -> Result<Self, ServerError> {
        let world_data = if config.runtime.data_dir.exists() {
            let mut loaded = LoadedWorldData::load_from_dir(&config.runtime.data_dir)?;
            if config.general.raid_boss_balance {
                loaded.apply_raid_boss_balance();
            }
            Arc::new(loaded)
        } else {
            eprintln!(
                "l2-server: data directory '{}' not found, using built-in minimal C4 dataset",
                config.runtime.data_dir.display()
            );
            Arc::new(LoadedWorldData::minimal_builtin())
        };

        let (mut store, recovery) = WorldStore::open(&config.storage.db_path)?;
        store.set_world_data(Arc::clone(&world_data));
        store.set_newbie_policy(l2_quest_core::beginner_reward::NewbiePolicy::parse(
            &config.general.newbie_reward_policy,
        ));
        let store = Arc::new(Mutex::new(store));
        let admissions = SessionAdmissionBook::new();

        // Start GameServer first so an ephemeral port (0) resolves before AuthServer
        // starts advertising ServerList (0x04) records.
        let game_opts = GameServerOptions {
            hostname: config.game.hostname.clone(),
            port: config.game.port,
            protocol: config.game.protocol,
            xor_key: config.game.xor_key,
            auto_create: config.auth.auto_create,
            allow_direct_zero_auth: config.game.allow_direct_zero_auth,
            tick_hz: config.runtime.tick_hz,
            aoi_radius: DEFAULT_AOI_RADIUS,
            checkpoint_interval_ms: config.storage.checkpoint_interval_ms,
            show_monster_level: config.general.show_monster_level,
        };
        let observer_start_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let mut observer_shared: Option<Arc<ObserverShared>> = if config.observer.enabled {
            Some(ObserverShared::with_world_time_scale(
                Arc::clone(&world_data),
                Arc::clone(&store),
                config.observer.clone(),
                observer_start_ms,
                config.runtime.world_time_scale,
            ))
        } else {
            None
        };
        let mut observer_server = match observer_shared.clone() {
            Some(shared) => match ObserverServer::start(shared) {
                Ok(server) => Some(server),
                Err(err) => {
                    // The JS server treats the observer as best-effort; a busy
                    // observer port must never prevent the game from starting,
                    // and the runtime must stop publishing into an orphan.
                    eprintln!("l2-server: world observer failed to start: {err}");
                    observer_shared = None;
                    None
                }
            },
            None => None,
        };
        let mut sim_config = SimulationConfig::from_server(&config);
        sim_config.observer = observer_shared;
        let mut game_server = match GameServer::start_with_sim(
            game_opts,
            Arc::clone(&world_data),
            Arc::clone(&store),
            admissions.clone(),
            sim_config,
        ) {
            Ok(gs) => gs,
            Err(err) => {
                if let Some(obs) = observer_server.as_mut() {
                    obs.close();
                }
                shutdown_store(&store);
                return Err(ServerError::Io(err));
            }
        };
        let game_port = game_server.local_port();
        let observer_port = observer_server.as_ref().map(ObserverServer::local_port);

        let auth_opts = AuthServerOptions {
            hostname: config.auth.hostname.clone(),
            port: config.auth.port,
            protocol: config.auth.protocol,
            blowfish_key: config.auth.blowfish_key.clone(),
            auto_create: config.auth.auto_create,
            game_server_id: config.game.server_id,
            advertised_ip: config.game.advertised_ip,
            game_port,
            game_pvp: config.game.pvp,
            game_max_online: config.game.max_online,
        };
        let auth_provider: Arc<dyn AccountAuth> = Arc::new(StoreAccountAuth(Arc::clone(&store)));
        let mut auth_server =
            match AuthServer::start(auth_opts, auth_provider, admissions.clone()) {
                Ok(auth) => auth,
                Err(err) => {
                    if let Some(obs) = observer_server.as_mut() {
                        obs.close();
                    }
                    game_server.close();
                    shutdown_store(&store);
                    return Err(ServerError::Io(err));
                }
            };
        let auth_port = auth_server.local_port();

        if let Some(ready_path) = &config.runtime.ready_file {
            if let Err(err) = write_ready_file(ready_path, auth_port, game_port, observer_port, &recovery) {
                auth_server.close();
                if let Some(obs) = observer_server.as_mut() {
                    obs.close();
                }
                game_server.close();
                shutdown_store(&store);
                return Err(ServerError::Io(err));
            }
        }

        let summary = ServerStartSummary {
            auth_port,
            game_port,
            observer_port,
            items_loaded: world_data.static_world.items_len(),
            classes_loaded: world_data.static_world.class_templates_len(),
            recovery,
        };

        Ok(Self {
            config,
            world_data,
            store,
            admissions,
            auth_server: Some(auth_server),
            game_server: Some(game_server),
            observer_server,
            summary,
            shut_down: false,
        })
    }

    pub fn auth_port(&self) -> u16 {
        self.summary.auth_port
    }

    pub fn game_port(&self) -> u16 {
        self.summary.game_port
    }

    pub fn observer_port(&self) -> Option<u16> {
        self.summary.observer_port
    }

    pub fn summary(&self) -> &ServerStartSummary {
        &self.summary
    }

    pub fn config(&self) -> &ServerConfig {
        &self.config
    }

    pub fn admissions(&self) -> &SessionAdmissionBook {
        &self.admissions
    }

    pub fn game_stats(&self) -> GameServerStats {
        self.game_server
            .as_ref()
            .map(GameServer::stats)
            .unwrap_or_default()
    }

    pub fn world_data(&self) -> &Arc<LoadedWorldData> {
        &self.world_data
    }

    pub fn checkpoint(&self) -> io::Result<u64> {
        let mut guard = self
            .store
            .lock()
            .map_err(|_| io::Error::other("world store lock poisoned"))?;
        guard.checkpoint()
    }

    /// Idempotently closes AuthServer, GameServer, and flushes/compacts WorldStore.
    pub fn shutdown(&mut self) -> io::Result<()> {
        if self.shut_down {
            return Ok(());
        }
        self.shut_down = true;
        if let Some(mut auth) = self.auth_server.take() {
            auth.close();
        }
        if let Some(mut game) = self.game_server.take() {
            game.close();
        }
        if let Some(mut observer) = self.observer_server.take() {
            observer.close();
        }
        let mut guard = self
            .store
            .lock()
            .map_err(|_| io::Error::other("world store lock poisoned"))?;
        guard.shutdown()
    }
}

impl Drop for ServerRuntime {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse_json;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let path = std::env::temp_dir().join(format!(
                "l2_server_runtime_{tag}_{}_{nanos}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn store_account_auth_maps_validation_and_credentials() {
        let dir = TempDirGuard::new("auth");
        let (store, _) = WorldStore::open(&dir.path().join("world.sqlite")).unwrap();
        let auth = StoreAccountAuth(Arc::new(Mutex::new(store)));

        assert_eq!(
            auth.authenticate("bad-name", "pw", true),
            AuthCheckResult::InvalidUsername
        );
        assert_eq!(
            auth.authenticate("headless_1", "secret", false),
            AuthCheckResult::AccountNotFound
        );
        assert_eq!(
            auth.authenticate("Headless_1", "secret", true),
            AuthCheckResult::Authenticated {
                canonical_username: "headless_1".to_string()
            }
        );
        assert_eq!(
            auth.authenticate("headless_1", "wrong", true),
            AuthCheckResult::WrongPassword
        );
    }

    #[test]
    fn runtime_starts_with_ephemeral_ports_writes_ready_file_and_shuts_down_idempotently() {
        use crate::config::{AuthConfig, GameConfig, RuntimeConfig, StorageConfig};

        let dir = TempDirGuard::new("boot");
        let ready_file = dir.path().join("nested").join("ready.json");

        let cfg = ServerConfig {
            auth: AuthConfig {
                hostname: "127.0.0.1".to_string(),
                port: 0,
                ..AuthConfig::default()
            },
            game: GameConfig {
                hostname: "127.0.0.1".to_string(),
                port: 0,
                ..GameConfig::default()
            },
            storage: StorageConfig {
                db_path: dir.path().join("persist.sqlite"),
                ..StorageConfig::default()
            },
            runtime: RuntimeConfig {
                data_dir: dir.path().join("missing_data_dir"),
                ready_file: Some(ready_file.clone()),
                ..RuntimeConfig::default()
            },
            ..ServerConfig::default()
        };

        let mut rt = ServerRuntime::start(cfg).expect("start ServerRuntime");
        assert!(rt.auth_port() > 0);
        assert!(rt.game_port() > 0);
        assert_eq!(rt.summary().auth_port, rt.auth_port());
        assert_eq!(rt.summary().game_port, rt.game_port());
        assert!(rt.summary().items_loaded > 0);
        assert!(rt.summary().classes_loaded > 0);

        let ready_raw = fs::read_to_string(&ready_file).expect("read ready file");
        let parsed = parse_json(&ready_raw).expect("valid ready JSON");
        assert_eq!(
            parsed.get("authPort").and_then(|v| v.as_u32()),
            Some(u32::from(rt.auth_port()))
        );
        assert_eq!(
            parsed.get("gamePort").and_then(|v| v.as_u32()),
            Some(u32::from(rt.game_port()))
        );
        assert_eq!(
            parsed.get("pid").and_then(|v| v.as_u32()),
            Some(std::process::id())
        );

        let _ = rt.game_stats();
        let _ = rt.world_data().static_world.items_len();
        rt.checkpoint().expect("checkpoint");
        rt.shutdown().expect("first shutdown");
        rt.shutdown().expect("idempotent second shutdown");
    }

    #[test]
    fn default_server_config_disables_direct_zero_auth() {
        let cfg = ServerConfig::default();
        assert!(!cfg.game.allow_direct_zero_auth);
    }

    #[test]
    fn write_ready_file_overwrites_existing_and_cleans_pid_temp_file() {
        let dir = TempDirGuard::new("ready_overwrite");
        let ready = dir.path().join("sub").join("ready.json");
        let recovery = StoreRecoveryStats::default();

        write_ready_file(&ready, 2106, 7777, Some(8088), &recovery).expect("initial ready write");
        write_ready_file(&ready, 2107, 7778, Some(8089), &recovery).expect("overwrite ready write");

        let raw = fs::read_to_string(&ready).expect("read overwritten ready file");
        let parsed = parse_json(&raw).expect("valid JSON");
        assert_eq!(parsed.get("authPort").and_then(|v| v.as_u32()), Some(2107));
        assert_eq!(parsed.get("gamePort").and_then(|v| v.as_u32()), Some(7778));
        assert_eq!(
            parsed.get("observerPort").and_then(|v| v.as_u32()),
            Some(8089)
        );

        let mut tmp_os = ready.as_os_str().to_os_string();
        tmp_os.push(format!(".tmp.{}", std::process::id()));
        assert!(!PathBuf::from(tmp_os).exists());
    }

    #[test]
    fn failed_game_bind_leaves_observer_detached() {
        let occupied = std::net::TcpListener::bind("127.0.0.1:0").expect("occupy port");
        let port = occupied.local_addr().expect("local addr").port();
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let (store, _) = WorldStore::open(Path::new(":memory:")).expect("in-memory store");
        let store = Arc::new(Mutex::new(store));
        let shared = ObserverShared::new(
            Arc::clone(&world_data),
            Arc::clone(&store),
            crate::config::ObserverConfig::default(),
            1_000,
        );
        let mut opts = GameServerOptions::default();
        opts.hostname = "127.0.0.1".to_string();
        opts.port = port;
        let mut sim_cfg = SimulationConfig::default();
        sim_cfg.observer = Some(Arc::clone(&shared));
        let err = GameServer::start_with_sim(
            opts,
            world_data,
            store,
            SessionAdmissionBook::new(),
            sim_cfg,
        );
        assert!(err.is_err(), "bind on occupied port must fail");
        assert!(
            !shared.is_publisher_attached_for_test(),
            "failed start_with_sim must leave observer detached"
        );
        let start = std::time::Instant::now();
        let _ = shared.live_snapshot_for_request();
        assert!(
            start.elapsed() < std::time::Duration::from_millis(100),
            "detached observer must not stall waiting for wakeup"
        );
        drop(occupied);
    }
}
