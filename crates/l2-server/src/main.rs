#![forbid(unsafe_code)]
//! Pure-std CLI entrypoint for the standalone `l2-server` binary.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process;
use std::sync::mpsc;
use std::time::Duration;

use l2_server::config::{load_config, parse_ipv4, CliOverrides};
use l2_server::ServerRuntime;

#[derive(Debug, Clone, PartialEq, Eq)]
enum CliAction {
    Help,
    Run {
        config_path: Option<PathBuf>,
        overrides: CliOverrides,
    },
}

fn take_flag_value<I, S>(
    flag: &str,
    inline_val: Option<&str>,
    iter: &mut I,
) -> Result<String, String>
where
    I: Iterator<Item = S>,
    S: AsRef<str>,
{
    match inline_val {
        Some(v) => Ok(v.to_string()),
        None => iter
            .next()
            .map(|s| s.as_ref().to_string())
            .ok_or_else(|| format!("missing value for {flag}")),
    }
}

fn parse_bool_flag(flag: &str, raw: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(format!("invalid boolean for {flag}: {raw:?}")),
    }
}

fn parse_port_flag(flag: &str, raw: &str) -> Result<u16, String> {
    raw.trim()
        .parse::<u16>()
        .map_err(|err| format!("invalid port for {flag} ({raw:?}): {err}"))
}

fn parse_cli_args<I, S>(args: I) -> Result<CliAction, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut iter = args.into_iter();
    let mut config_path: Option<PathBuf> = None;
    let mut overrides = CliOverrides::default();

    while let Some(raw_arg) = iter.next() {
        let arg = raw_arg.as_ref();
        let (flag, inline_val) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v)),
            _ => (arg, None),
        };

        match flag {
            "-h" | "--help" => {
                if inline_val.is_some() {
                    return Err(format!("{flag} does not take a value"));
                }
                return Ok(CliAction::Help);
            }
            "--exit-on-stdin-eof" => {
                if inline_val.is_some() {
                    return Err(format!("{flag} does not take a value"));
                }
                overrides.exit_on_stdin_eof = Some(true);
            }
            "--allow-direct-zero-auth" => {
                if inline_val.is_some() {
                    return Err(format!("{flag} does not take a value"));
                }
                overrides.allow_direct_zero_auth = Some(true);
            }
            "--config" => {
                let val = take_flag_value(flag, inline_val, &mut iter)?;
                config_path = Some(PathBuf::from(val));
            }
            "--data-dir" => {
                let val = take_flag_value(flag, inline_val, &mut iter)?;
                overrides.data_dir = Some(PathBuf::from(val));
            }
            "--db-path" | "--persist-dir" => {
                let val = take_flag_value(flag, inline_val, &mut iter)?;
                overrides.db_path = Some(PathBuf::from(val));
            }
            "--bind" => {
                let host = take_flag_value(flag, inline_val, &mut iter)?;
                overrides.auth_host = Some(host.clone());
                overrides.game_host = Some(host);
            }
            "--auth-host" => {
                let host = take_flag_value(flag, inline_val, &mut iter)?;
                overrides.auth_host = Some(host);
            }
            "--auth-port" => {
                let raw = take_flag_value(flag, inline_val, &mut iter)?;
                overrides.auth_port = Some(parse_port_flag("--auth-port", &raw)?);
            }
            "--observer-port" => {
                let raw = take_flag_value(flag, inline_val, &mut iter)?;
                overrides.observer_port = Some(parse_port_flag("--observer-port", &raw)?);
            }
            "--game-host" => {
                let host = take_flag_value(flag, inline_val, &mut iter)?;
                overrides.game_host = Some(host);
            }
            "--game-port" => {
                let raw = take_flag_value(flag, inline_val, &mut iter)?;
                overrides.game_port = Some(parse_port_flag("--game-port", &raw)?);
            }
            "--advertised-ip" => {
                let raw = take_flag_value(flag, inline_val, &mut iter)?;
                let ip = parse_ipv4(&raw)
                    .map_err(|err| format!("invalid IPv4 for --advertised-ip ({raw:?}): {err}"))?;
                overrides.advertised_ip = Some(ip);
            }
            "--auto-create" => {
                let raw = take_flag_value(flag, inline_val, &mut iter)?;
                overrides.auto_create = Some(parse_bool_flag("--auto-create", &raw)?);
            }
            "--ready-file" => {
                let val = take_flag_value(flag, inline_val, &mut iter)?;
                overrides.ready_file = Some(PathBuf::from(val));
            }
            "--status-file" => {
                let val = take_flag_value(flag, inline_val, &mut iter)?;
                overrides.status_file = Some(PathBuf::from(val));
            }
            _ => return Err(format!("unknown argument: {arg}")),
        }
    }

    Ok(CliAction::Run {
        config_path,
        overrides,
    })
}

fn print_usage() {
    println!(
        "Usage: l2-server [OPTIONS]\n\
         \n\
         Options:\n\
         \x20 --config <path>          Base INI file (defaults to config/default.ini if present)\n\
         \x20 --data-dir <path>        Static C4 data directory (falls back to minimal built-in)\n\
         \x20 --db-path <path>         SQLite database file (JS-compatible schema)\n\
         \x20 --bind <host>            Bind host for both AuthServer and GameServer\n\
         \x20 --auth-host <host>       AuthServer bind host\n\
         \x20 --auth-port <u16>        AuthServer TCP port (0 for ephemeral)\n\
         \x20 --game-host <host>       GameServer bind host\n\
         \x20 --game-port <u16>        GameServer TCP port (0 for ephemeral)\n\
         \x20 --advertised-ip <ip>     IPv4 address advertised to clients in ServerList\n\
         \x20 --auto-create <bool>     Auto-create unknown accounts (true/false)\n\
         \x20 --allow-direct-zero-auth Opt in to direct zero-key GameAuth for local headless testing\n\
         \x20 --ready-file <path>      Atomically write JSON readiness status on startup\n\
         \x20 --exit-on-stdin-eof      Shut down cleanly when stdin reaches EOF or reads quit/shutdown\n\
         \x20 -h, --help               Show this help text and exit"
    );
}

fn wait_for_shutdown(exit_on_stdin_eof: bool) {
    let (tx, rx) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        let stdin = io::stdin();
        let mut line = String::new();
        loop {
            line.clear();
            match stdin.read_line(&mut line) {
                Ok(0) => {
                    if exit_on_stdin_eof {
                        let _ = tx.send(());
                    }
                    break;
                }
                Ok(_) => {
                    let cmd = line.trim();
                    if matches!(cmd, "quit" | "shutdown" | "exit") {
                        let _ = tx.send(());
                        break;
                    }
                }
                Err(_) => {
                    if exit_on_stdin_eof {
                        let _ = tx.send(());
                    }
                    break;
                }
            }
        }
    });

    loop {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(()) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if exit_on_stdin_eof {
                    break;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

fn main() {
    let action = match parse_cli_args(std::env::args().skip(1)) {
        Ok(action) => action,
        Err(err) => {
            eprintln!("l2-server: {err}");
            eprintln!("Try 'l2-server --help' for usage.");
            process::exit(2);
        }
    };

    let (config_path, overrides) = match action {
        CliAction::Help => {
            print_usage();
            return;
        }
        CliAction::Run {
            config_path,
            overrides,
        } => (config_path, overrides),
    };

    let config = match load_config(config_path.as_deref(), &overrides) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("l2-server: {err}");
            process::exit(1);
        }
    };

    let auth_host = config.auth.hostname.clone();
    let game_host = config.game.hostname.clone();
    let exit_on_stdin_eof = config.runtime.exit_on_stdin_eof;
    let bots_enabled = cfg!(feature = "bots") && config.bot_population.enabled;

    let mut runtime = match ServerRuntime::start(config) {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("l2-server: failed to start: {err}");
            process::exit(1);
        }
    };

    {
        let summary = runtime.summary();
        println!(
            "l2-server ready: auth={}:{} game={}:{} items={} classes={} recovered={}/{} bots={}",
            auth_host,
            summary.auth_port,
            game_host,
            summary.game_port,
            summary.items_loaded,
            summary.classes_loaded,
            summary.recovery.accounts,
            summary.recovery.characters,
            if bots_enabled { "enabled" } else { "disabled" },
        );
        let _ = io::stdout().flush();
    }

    wait_for_shutdown(exit_on_stdin_eof);

    if let Err(err) = runtime.shutdown() {
        eprintln!("l2-server: shutdown failed: {err}");
        process::exit(1);
    }
    println!("l2-server shutdown complete");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_help_flag() {
        assert_eq!(parse_cli_args(["--help"]), Ok(CliAction::Help));
        assert_eq!(parse_cli_args(["-h"]), Ok(CliAction::Help));
    }

    #[test]
    fn parses_valid_flags_and_bind_sets_both_hosts() {
        let action = parse_cli_args([
            "--config",
            "config/default.ini",
            "--data-dir",
            "data",
            "--db-path",
            "tmp/persist.sqlite",
            "--bind",
            "127.0.0.1",
            "--auth-port",
            "2106",
            "--game-port",
            "0",
            "--advertised-ip",
            "10.0.0.5",
            "--auto-create",
            "false",
            "--ready-file",
            "tmp/ready.json",
            "--status-file",
            "tmp/launcher-status.json",
            "--exit-on-stdin-eof",
        ])
        .expect("valid CLI flags");

        assert_eq!(
            action,
            CliAction::Run {
                config_path: Some(PathBuf::from("config/default.ini")),
                overrides: CliOverrides {
                    auth_host: Some("127.0.0.1".to_string()),
                    auth_port: Some(2106),
                    observer_port: None,
                    game_host: Some("127.0.0.1".to_string()),
                    game_port: Some(0),
                    advertised_ip: Some([10, 0, 0, 5]),
                    data_dir: Some(PathBuf::from("data")),
                    db_path: Some(PathBuf::from("tmp/persist.sqlite")),
                    auto_create: Some(false),
                    allow_direct_zero_auth: None,
                    exit_on_stdin_eof: Some(true),
                    ready_file: Some(PathBuf::from("tmp/ready.json")),
                    status_file: Some(PathBuf::from("tmp/launcher-status.json")),
                },
            }
        );
    }

    #[test]
    fn parses_allow_direct_zero_auth_opt_in_and_defaults_to_none_and_false() {
        use l2_server::config::{load_config_with_env, ServerConfig};

        assert!(!ServerConfig::default().game.allow_direct_zero_auth);

        let default_action = parse_cli_args(std::iter::empty::<&str>()).expect("empty args");
        assert_eq!(
            default_action,
            CliAction::Run {
                config_path: None,
                overrides: CliOverrides::default(),
            }
        );
        let default_ini =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/default.ini");
        if let CliAction::Run { overrides, .. } = default_action {
            assert_eq!(overrides.allow_direct_zero_auth, None);
            let cfg = load_config_with_env(Some(&default_ini), None, None, &overrides)
                .expect("load config with default overrides");
            assert!(!cfg.game.allow_direct_zero_auth);
        }

        let opted_in =
            parse_cli_args(["--allow-direct-zero-auth"]).expect("--allow-direct-zero-auth");
        if let CliAction::Run { overrides, .. } = opted_in {
            assert_eq!(overrides.allow_direct_zero_auth, Some(true));
            let cfg = load_config_with_env(Some(&default_ini), None, None, &overrides)
                .expect("load config with --allow-direct-zero-auth");
            assert!(cfg.game.allow_direct_zero_auth);
        } else {
            panic!("expected CliAction::Run");
        }

        assert!(parse_cli_args(["--allow-direct-zero-auth=true"]).is_err());
    }

    #[test]
    fn rejects_invalid_ports_and_unknown_flags() {
        assert!(parse_cli_args(["--auth-port", "70000"]).is_err());
        assert!(parse_cli_args(["--game-port", "not-a-port"]).is_err());
        assert!(parse_cli_args(["--auth-port"]).is_err());
        assert!(parse_cli_args(["--advertised-ip", "999.1.2.3"]).is_err());
        assert!(parse_cli_args(["--auto-create", "maybe"]).is_err());
        assert!(parse_cli_args(["--unknown-flag"]).is_err());
    }
}
