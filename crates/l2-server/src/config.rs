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
    pub game_host: Option<String>,
    pub game_port: Option<u16>,
    pub advertised_ip: Option<[u8; 4]>,
    pub data_dir: Option<PathBuf>,
    pub db_path: Option<PathBuf>,
    pub auto_create: Option<bool>,
    pub allow_direct_zero_auth: Option<bool>,
    pub exit_on_stdin_eof: Option<bool>,
    pub ready_file: Option<PathBuf>,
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
    /// `[General] newbieRewardPolicy`: `strict` (default), `grant` or `always`.
    pub newbie_reward_policy: String,
    /// `[General] showMonsterLevel`: appends `Lv <n> [@]` to untitled attackable NPCs.
    pub show_monster_level: bool,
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
            newbie_reward_policy: "strict".to_string(),
            show_monster_level: true,
        }
    }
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeConfig {
    pub data_dir: PathBuf,
    pub ready_file: Option<PathBuf>,
    pub exit_on_stdin_eof: bool,
    pub tick_hz: u32,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            data_dir: PathBuf::from("data"),
            ready_file: None,
            exit_on_stdin_eof: false,
            tick_hz: DEFAULT_TICK_HZ,
        }
    }
}

/// Complete typed server configuration.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ServerConfig {
    pub auth: AuthConfig,
    pub game: GameConfig,
    pub general: GeneralConfig,
    pub storage: StorageConfig,
    pub runtime: RuntimeConfig,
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
    load_config_with_env(
        base_ini,
        shared_env.as_deref(),
        config_env.as_deref(),
        overrides,
    )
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
    if let Some(v) = get_opt(ini, "General", "showMonsterLevel") {
        cfg.general.show_monster_level = parse_bool("General", "showMonsterLevel", v)?;
    }

    // [Database]
    if let Some(v) = get_opt(ini, "Database", "path") {
        cfg.storage.db_path = PathBuf::from(v);
    }
    if let Some(v) = get_opt(ini, "Database", "checkpointIntervalMs") {
        cfg.storage.checkpoint_interval_ms = parse_u64("Database", "checkpointIntervalMs", v)?;
    }

    // Apply CLI overrides last
    if let Some(host) = &overrides.auth_host {
        cfg.auth.hostname = host.clone();
    }
    if let Some(port) = overrides.auth_port {
        cfg.auth.port = port;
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
        let cfg = load_config_with_env(Some(&default_ini), None, None, &CliOverrides::default())
            .expect("load real default.ini");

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

        assert_eq!(cfg.general.max_level, 78);
        assert_eq!(cfg.general.progression_preset, "x1");
        assert_eq!(cfg.general.exp_rate, 1.0);
        assert_eq!(cfg.general.sp_rate, 1.0);
        assert_eq!(cfg.general.adena_rate, 1.0);
        assert_eq!(cfg.general.drop_rate, 1.0);
        assert_eq!(cfg.general.spoil_rate, 1.0);

        assert_eq!(
            cfg.storage.db_path,
            PathBuf::from("tmp/nodel2.sqlite")
        );
        assert_eq!(cfg.storage.checkpoint_interval_ms, 5000);
        assert_eq!(cfg.runtime.tick_hz, 32);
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
