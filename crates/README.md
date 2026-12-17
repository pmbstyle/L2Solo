# Rust Server Workspace (`crates/`)

This Cargo workspace implements the pure-Rust L2Solo server (`crates/l2-server`)
and its shared domain kernels: cold simulation, bot AI and planning, economy and
wish planning, clan/population/siege rules, combat stats/matchup, item/skill/
quest rules, geodata pathfinding/LOS, protocol framing, and the tokio network
layer. Core crates keep `#![forbid(unsafe_code)]` and have no N-API/JS
dependency; eight kernels are backed by Aeneas-extracted Lean 4 proofs for
integer and bounds primitives, all eight now gated by `verification/verify.sh`
and the path-filtered Lean verification workflow.

## Building & Running

Requires a recent stable Rust toolchain (`cargo` / `rustc`):

```bash
cargo build --release -p l2-server --locked
cargo test --workspace --locked
```

The release binary is `target/release/l2-server` (`l2-server.exe` on Windows).
`scripts/run-server.js` launches it from a source checkout or a packaged
release, resolves geodata through `scripts/geodata-bootstrap.js`, forwards the
desktop launcher IPC messages (`launcher:listening`, `launcher:initialized`,
`launcher:population`) and shuts the server down through stdin EOF.

## Packaging & Runtime Delivery

- Official server releases build `l2-server` natively on all four supported
  platforms (`linux-x64`, `win32-x64`, `darwin-x64`, `darwin-arm64`) and stage
  the binaries as `bin/l2-server.<target>[.exe]` inside `L2Solo-Server-v*.zip`.
- End users do not need a Rust toolchain: the launcher installs the release
  archive together with its bundled Node runtime and static assets from
  `src/WorldObserver/public/`.
- Running from a source checkout selects `bin/l2-server.<platform>-<arch>`,
  `target/release/l2-server`, `target/debug/l2-server`, or an explicit
  `L2SERVER_BIN` override.

## Workspace Layout

| Wave | Verified Crate (`#![forbid(unsafe_code)]`) | Lean 4 Proofs (`0 sorry`) | Runtime Core | Verification status |
|---|---|---|---|---|
| 1 | `crates/l2-wish-verified` | `crates/l2-wish-lean` (11 theorems) | `crates/l2-wish-core` | promoted: `verify.sh` default, `check-proofs.sh all-promoted`, CI `promoted-lean-proofs` matrix |
| 2 | `crates/l2-combat-verified` | `crates/l2-combat-lean` (7 theorems) | `crates/l2-matchup-core` and `crates/l2-hot-combat-core` | promoted: `verify.sh` default, `check-proofs.sh all-promoted`, CI `promoted-lean-proofs` matrix |
| 3 | `crates/l2-stat-verified` | `crates/l2-stat-lean` (7 theorems) | `crates/l2-stat-core` | promoted: `verify.sh` default, `check-proofs.sh all-promoted`, CI `promoted-lean-proofs` matrix |
| 4 | `crates/l2-planner-verified` | `crates/l2-planner-lean` (9 theorems) | `crates/l2-planner-core` | promoted: `verify.sh` default, `check-proofs.sh all-promoted`, CI `promoted-lean-proofs` matrix |
| 5 | `crates/l2-geodata-verified` | `crates/l2-geodata-lean` (9 theorems) | `crates/l2-geodata-core` | promoted: `verify.sh` default, `check-proofs.sh all-promoted`, CI `promoted-lean-proofs` matrix |
| 6 | `crates/l2-progression-verified` | `crates/l2-progression-lean` (13 theorems) | kill/party/death/quest-commit/persistence/living-world EXP paths (`crates/l2-server`); admin set-level remains a follow-up | canonical: `verify.sh`, `check-proofs.sh all`, CI `lean-proofs` |
| 7 | `crates/l2-c4-rules-verified` | `crates/l2-c4-rules-lean` (20 theorems) | `crates/l2-c4-rules-core` (stat caps, base-stat index, enchant scaling/chances, NPC sell floor, weight-penalty/henna/servitor/raid-curse rules) | canonical: `verify.sh`, `check-proofs.sh all`, CI `lean-proofs` |
| 8 | `crates/l2-economy-verified` | `crates/l2-economy-lean` (8 function theorems + 1 composition) | `crates/l2-persist-core` (Adena/stack/warehouse) and `crates/l2-server` (enchant, persistence) | canonical: `verify.sh`, `check-proofs.sh all`, CI `lean-proofs` |

All eight pairs have a checked-in root module, an Aeneas-generated Lean model checked for
byte-for-byte extraction drift, a static `sorry`/`admit` scan, and a `CheckAxioms.lean` audit
showing only standard axioms. Rows 1–5 are the promoted prototype pairs (previously not gated);
rows 6–8 are the original canonical cores. Per-pair proven/tested-only limits are in
[`verification/COVERAGE.md`](../verification/COVERAGE.md) §9 (promoted) and §1–§8 (canonical).

The standalone native server lives in `crates/l2-server` and composes the core
crates (`l2-c4-protocol`, `l2-net-tokio`, `l2-world-data`, `l2-hot-world-core`,
`l2-bot-*`, `l2-clan-core`, `l2-siege-core`, `l2-geodata-core`, etc.). The old
`crates/l2-napi` addon and `src/NativeAddon.js` bridge were removed in the
100% Rust cutover; `src/` now only holds `src/WorldObserver/public/` static
assets served by the embedded observer.

## Re-Verifying Lean 4 Proofs

Each `crates/l2-*-lean` package accepts `-KaeneasDir=/path/to/aeneas/backends/lean`:

```bash
lake -d crates/l2-wish-lean    -KaeneasDir=/path/to/aeneas/backends/lean build
lake -d crates/l2-combat-lean  -KaeneasDir=/path/to/aeneas/backends/lean build
lake -d crates/l2-stat-lean    -KaeneasDir=/path/to/aeneas/backends/lean build
lake -d crates/l2-planner-lean -KaeneasDir=/path/to/aeneas/backends/lean build
lake -d crates/l2-geodata-lean -KaeneasDir=/path/to/aeneas/backends/lean build
lake -d crates/l2-progression-lean -KaeneasDir=/path/to/aeneas/backends/lean build
lake -d crates/l2-c4-rules-lean  -KaeneasDir=/path/to/aeneas/backends/lean build
lake -d crates/l2-economy-lean    -KaeneasDir=/path/to/aeneas/backends/lean build
```

The Charon + Aeneas extraction, drift checks, Lean proofs, no-sorry/#print-axioms audits
and JS parity vectors for all eight verified pairs have their own scripts and path-filtered
workflow:

```bash
VERIFY_KEYS="combat" bash verification/verify.sh    # one promoted pair (crate tests, drift, build, axioms)
bash verification/check-proofs.sh all-promoted      # all 8 pairs (Lean build + axiom audit)
bash verification/check-proofs.sh geodata           # one pair
```

See [`verification/README.md`](../verification/README.md) and
[`verification/COVERAGE.md`](../verification/COVERAGE.md).
