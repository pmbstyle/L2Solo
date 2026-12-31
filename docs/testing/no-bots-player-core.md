# No-bots player-core profile

`config/profiles/c4-player.ini` configures the native `l2-server` as a static C4
world for player-only tests and development. Autonomous bot simulation stays off:

- `[BotPopulation] enabled = false` (also disables background resolver/party,
  opportunistic raids, starter seeding, generated waves, and activation) disables
  restoring persisted bot life rows, merchants, and AFK market listings.
- `[ClanSimulation] enabled = false` disables bot clan founding and growth.
- `[ClanWars] enabled = false` disables autonomous clan war declarations.
- `[Sieges] enabled = false` and `[Sieges] botSieges = false` disable siege
  scheduling and bot-clan assaults.
- `[SevenSigns] botParticipation = false` keeps bot participation out of Seven
  Signs.

Existing `characters`, `bot_life_state`, `clans`, `bot_*`, and AFK store rows in
an older database are intentionally left untouched: the no-bots runtime neither
loads nor migrates them, and it never deletes them. Start with a fresh database
for a clean world. Use the isolated ports below and keep the default
`tmp/nodel2.sqlite` save separate:

| Setting | Value |
| --- | --- |
| `[Database] path` | `tmp/no-bots/nodel2.sqlite` |
| `[AuthServer] port` | `21106` |
| `[GameServer] port` | `27777` |
| `[WorldObserver] port` | `28088` |

The server startup line reports bot state explicitly (`l2-server ready: ...
bots=disabled`), and the observer reports zero bot population, zero merchants,
and zero AFK stores while the profile is active. `population.total` is not a
bot-only number: it counts the online players as well.

## Running

Build the native server and start it directly with the tracked profile:

```bash
cargo build --release -p l2-server
./target/release/l2-server --config config/profiles/c4-player.ini --data-dir data
```

Every port and the database path can be overridden per run, which is how the
smoke test keeps each run isolated:

```bash
./target/release/l2-server --config config/profiles/c4-player.ini --data-dir data \
  --db-path tmp/no-bots/run.sqlite \
  --auth-port 0 --game-port 0 --observer-port 0 \
  --ready-file tmp/no-bots/ready.json --exit-on-stdin-eof
```

To layer the profile over `config/default.ini` on a local server, copy it to
`config/local.ini` (untracked) and restart.

## Smoke test

The native `no-bots` smoke suite in `l2-base-c4-verifier` boots the binary with
the tracked profile on ephemeral Auth/Game/Observer ports and a fresh temporary
SQLite database. It checks the database and observer are empty of bot state,
drives a headless TCP player through character creation, a Gremlin kill (29 EXP
/ 2 SP), and the Q303 quest turn-in (2000 EXP), then confirms no bot rows appear
and the log contains `bots=disabled` with no errors. It then stops the server,
adds a legacy bot character, `bot_life_state` row, legacy bot clan, and a
genuine player-managed clan to the same save, restarts, and checks that the
legacy bot clan is neither loaded nor misreported as player-managed while the
player clan still is:

```bash
npm run smoke:no-bots
# or directly with a prebuilt verifier binary:
./target/release/l2-base-c4-verifier --ci-smoke --binary target/release/l2-server --suite no-bots
```

Use `--json` for machine-readable output, `--data-dir <dir>` to override the
world data directory, and `--timeout-ms <ms>` to tune per-step timeouts. CI runs
this suite in `.github/workflows/pr-checks.yml` (`rust-live-smokes`) alongside
`exp` and `party-trade`.

## Regression tests

Rust tests that back the profile:

- `config::native_section_tests::tracked_c4_player_profile_disables_every_bot_subsystem`
- `observer::tests::disabled_bot_population_hides_static_observer_fallbacks`
- `game_server::observer_bridge::tests::player_managed_clan_merge_skips_legacy_bot_and_autonomous_clans`
- `game_server::living_world::tests::bots_disabled_ignores_persisted_bots_and_never_seeds_clans_or_merchants`
