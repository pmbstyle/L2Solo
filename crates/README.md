# Optional Rust Worker Kernels (`crates/`)

This Cargo workspace provides optional native (`napi-rs`) accelerations for L2Solo's
cold-simulation, clan-planning, and geodata pathfinding hot paths, backed by
Aeneas-extracted Lean 4 formal proofs for the core integer/bounds primitives.

## Fallback Guarantee

- Rust is **never required** to install, test, or run L2Solo from source.
- Compiled addons live at `src/native/l2_napi.<platform>-<arch>.node` (with legacy
  local lookup fallback at `crates/l2-napi/l2_napi.<platform>-<arch>.node` via
  `src/NativeAddon.js`).
- When the native addon is absent or `L2NODE_DISABLE_NATIVE=1` is set, all worker
  adapters fall back transparently to the exact pure-JS implementations.
- `TableFingerprint.js` inputs are untouched (`node scripts/check-tables.js --strict`
  passes identically with native enabled or disabled).
- Official server releases cross-compile `l2_napi.<target>.node` for all four
  supported platforms (`linux-x64`, `win32-x64`, `darwin-x64`, `darwin-arm64`) and
  package only the compiled binaries into `src/native/` inside `L2Solo-Server-v*.zip`
  (`crates/` and `target/` remain excluded from release archives).

## Building & Ensuring Locally

Requires a recent stable Rust toolchain (`cargo` / `rustc`):

```bash
npm run ensure:native   # verify or rebuild when Rust sources changed (falls back if cargo missing)
npm run build:native    # unconditionally compile release binary into src/native/
cargo test --workspace
```

Strict verification (used by CI shards before running tests):

```bash
node scripts/ensure-native.js --check --required
```

Disable the native addon at runtime to compare against pure JS:

```bash
L2NODE_DISABLE_NATIVE=1 npm start
```

## Workspace Layout

| Wave | Verified Crate (`#![forbid(unsafe_code)]`) | Lean 4 Proofs (`0 sorry`) | Runtime Core (zero `napi-rs`) | JS Adapter |
|---|---|---|---|---|
| 1 | `crates/l2-wish-verified` | `crates/l2-wish-lean` (11 theorems) | `crates/l2-wish-core` | `src/GameServer/Bot/Economy/WishNetworkNative.js` |
| 2 | `crates/l2-combat-verified` | `crates/l2-combat-lean` (7 theorems) | `crates/l2-matchup-core` | `src/GameServer/Bot/AI/BotTargetMatchupNative.js` |
| 3 | `crates/l2-stat-verified` | `crates/l2-stat-lean` (7 theorems) | `crates/l2-stat-core` | `src/GameServer/Bot/Population/ColdCombatProfileNative.js` |
| 4 | `crates/l2-planner-verified` | `crates/l2-planner-lean` (9 theorems) | `crates/l2-planner-core` | `src/GameServer/Bot/AI/GearAcquisitionPlannerNative.js` |
| 5 | `crates/l2-geodata-verified` | `crates/l2-geodata-lean` (9 theorems) | `crates/l2-geodata-core` | `src/GameServer/Geodata/GeodataEngineNative.js` |
| FFI | — | — | `crates/l2-napi` (`ABI=7`) | Loaded via `src/NativeAddon.js`, built via `npm run ensure:native` |

## Re-Verifying Lean 4 Proofs

Each `crates/l2-*-lean` package accepts `-KaeneasDir=/path/to/aeneas/backends/lean`:

```bash
lake -d crates/l2-wish-lean    -KaeneasDir=/path/to/aeneas/backends/lean build
lake -d crates/l2-combat-lean  -KaeneasDir=/path/to/aeneas/backends/lean build
lake -d crates/l2-stat-lean    -KaeneasDir=/path/to/aeneas/backends/lean build
lake -d crates/l2-planner-lean -KaeneasDir=/path/to/aeneas/backends/lean build
lake -d crates/l2-geodata-lean -KaeneasDir=/path/to/aeneas/backends/lean build
```
