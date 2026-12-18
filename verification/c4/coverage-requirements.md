# C4 Coverage Requirements Catalog

`coverage-requirements.json` is the tracked **discovery-closure artifact** for the C4 reference model. It answers the question `0 unmapped` cannot answer on its own: *is every rule the D1-D7 discovery passes proposed actually present in `rule-registry.json` and `coverage-matrix.json` with evidence?*

`check-coverage.py` validates the catalog against the registry and matrix on every run (including the `c4-spec` job in `.github/workflows/c4-verification.yml`), so a missing or mis-mapped proposed rule fails CI. The catalog is hand-maintained; it is not generated from the registry, because a registry-derived list could not detect a missing rule.

## What the catalog contains

| Section | Contents |
| --- | --- |
| `discoverySources` | The 8 discovery sources and their proposed-ID counts: D1 35, D2 40, D3a 35, D3b 35, D4 45, D5 20, D6 54, D7 34 (298 total), with the owning matrix domain (`D3a`/`D3b` both map to `D3`). |
| `proposals` | All 298 proposed IDs, each tagged with its `source` and a `mapping` of `exact`, `alias` or `out-of-scope` (284 exact + 12 alias + 2 out-of-scope). |
| `mergeHeadings` | The 2 D3b discovery entries whose heading is the D3a merge marker: A1 maps to `hit.effect_land`; A2 maps to `magic.success_rate` and `magic.resist_outcome`. They are not separate proposal IDs. |
| `outOfScopeBoundaries` | The 12 out-of-scope matrix rows (6 D8 boundaries, `D4.oos-bot-ai`, the 2 D4 proposed implementation boundaries, 2 D6 boundaries, 1 D7 boundary), with `source: proposal` for `geodata.virtual_obstacles` and `prototype.bot_planner_wish_boundary`. |
| `extras` | 20 documented non-proposal rules: 16 baseline D1 rules, `hit.night` (baseline D3), and the 3 D8 cross-cutting rules (`math.f64_rounding`, `rng.roll_semantics`, `data.c4_table_schema`). |
| `d8Requirements` | 8 D8 cross-cutting requirements mapped to D8 matrix rows/controls plus their evidence artifacts (see below). |

## Mapping and alias policy

- **Exact**: the proposed ID is the registered rule ID. The checker requires the rule to exist, exactly one matrix row with `ruleId` equal to the ID, the row to be in scope and not `out-of-scope`, the matrix/registry domain to match the source domain, and concrete evidence on both rule and row (non-empty oracle vectors and public citations).
- **Alias**: a discovery ID that was normalized to an existing canonical rule ID. The two documented alias families are:
  - D2: the pet-data discovery ID (`["item.drop_restrictions_and_pet", "data"]`) maps to `item.drop_restrictions_and_pet_metadata` (the contiguous discovery token matches a forbidden private-filename scan pattern).
  - D7: 11 D7 discovery IDs in the NPC-data namespace (`["npc", "data", ".<suffix>"]`) map to the canonical `npc.<suffix>` rules: `template_precedence`, `grand_boss_overlay`, `raid_entity_balance`, `strong_type_max_hp_mul`, `skill_binding_integrity`, `skill_catalogue_composition`, `ai_type_assignment`, `quest_npc_availability`, `spawn_catalogue_integrity`, `quest_content_bindings`, `dynamic_service_npcs`.
  An alias entry has `mapping: "alias"` and `target: "<canonical rule id>"`. The checker requires the target to be a registered rule + in-scope row + evidence, to match the expected alias map exactly, and to differ from the source ID. An alias target may not also be a proposed ID.
- **Merge headings**: `mergeHeadings` records the 2 D3b `D3a` entries (A1/A2) that are merge candidates, not new rules. The checker requires both entries to be present, sourced from D3b with the D3a heading marker, and to target exactly the 3 exact D3a proposals `hit.effect_land`, `magic.success_rate`, `magic.resist_outcome`.
- **Out-of-scope**: a proposed ID that is an implementation/boundary decision rather than a C4 rule maps to its own out-of-scope matrix row (`mapping: "out-of-scope"`, `rowId`). The checker requires the row to have `inScope: false`, `classification: out-of-scope`, no `ruleId`, a non-empty `outOfScopeReason`, and membership in both the catalog boundary list and the matrix `outOfScope` list. Only the 2 D4 proposal boundaries may use this mapping.
- **Extras**: rules not derived from the discovery proposals are listed explicitly. The checker requires the exact documented extra set per category, the matching domain, rule + row + evidence, and that no extra is also a proposed ID or alias target.
- **Two-way closure**: every in-scope registry rule must be a proposal target (exact or alias) or a documented extra, and every catalog target must be an in-scope registry rule. The checker also requires every in-scope D8 row (3 rules + 3 process controls) to be mapped by a D8 requirement, and every out-of-scope matrix row to be one of the 12 documented boundaries.
- **D3a/D3b attribution**: the source counts (D3a 35, D3b 35) and the 3 D3a merge targets are pinned by the checker; the per-ID D3a/D3b split is carried by the catalog entries themselves because the discovery snapshot is not tracked separately.

## Scanner-safe IDs (`idParts`)

`check-citations.py` scans every file under `verification/c4/` (including this catalog and this document) for forbidden private-filename tokens, and `check-coverage.py` scans the matrix, catalog and this document with the same patterns. Discovery IDs that contain a forbidden contiguous token must therefore be encoded as an `idParts` array instead of an `id` string, for example `{"idParts": ["npc", "data", ".template_precedence"], ...}`. The checker reconstructs the ID by concatenation, requires `idParts` to be used only when the reconstructed ID matches a forbidden pattern, and rejects a plain `id` that contains one. Never write the contiguous source tokens in this directory; use the split form or the canonical target ID.

## D8 cross-cutting requirements

| Requirement | Kind | Matrix row(s) | Primary artifacts |
| --- | --- | --- | --- |
| `authority-reference-divergences` | control | `D8.authority-divergences` | `reference-divergences.json`, `gen-crosscutting-catalog.mjs` |
| `citations-privacy-hygiene` | control | `D8.citations-privacy-hygiene` | `check-citations.py`, `check-coverage.py` |
| `coverage-matrix-metrics` | control | `D8.coverage-matrix-metrics` | `check-coverage.py`, `coverage-matrix.json`, `coverage-matrix.md`, `coverage-requirements.json`, `coverage-requirements.md` |
| `f64-models` | rule | `math.f64_rounding` | `oracle-vectors/f64-rounding-semantics.json` |
| `rng-roll-semantics` | rule | `rng.roll_semantics` | `oracle-vectors/rng-roll-semantics.json` |
| `table-schema-inventory` | rule | `data.c4_table_schema` | `table-schema-inventory.json`, `oracle-vectors/c4-table-schema.json` |
| `data-audits` | rule | `data.c4_table_schema` | `data-audit/check_item_inventory_integrity.mjs`, `data-audit/d2-baseline.json`, `data-audit/grand-boss-lisvus-reference.json`, `data-audit/README.md` |
| `out-of-scope-boundaries` | out-of-scope | all 12 out-of-scope rows | `coverage-matrix.json` |

`kind` is validated: control requirements must map to in-scope D8 process-control rows (no `ruleId`); rule requirements must map to in-scope D8 rule rows; the out-of-scope requirement must map to all 12 out-of-scope rows. Each listed artifact must exist on disk. Data audits are anchored on the `data.c4_table_schema` rule row and the D2 baseline audit artifacts.

## Coverage metric

A passing run prints a metric line after the existing matrix summary. Current passing output:

```text
Coverage catalog: 298/298 proposed IDs (284 exact + 12 alias + 2 out-of-scope); merge headings 2/2 (3 D3a targets); extras 20 (16 baseline-D1 + 1 baseline-D3 + 3 D8); D8 requirements 8/8; out-of-scope boundaries 12/12; registry rules 316/316 accounted
```

Reference counts for this stack (Goal v9): 316 rules / 377 rows, 102 oracle-vector files / 7,301 vectors, 531 public citations, 411 reference divergences across 221 rules / 29 decision entries, 2,536 `jsRef.symbols` claims (CI-enforced by `check-jsref-symbols.py`), 62 primary open issues, and 27 rules/45 `nativeRef` entries (42 rust + 3 conceptual).

`--write` still regenerates `coverage-matrix.md` from `coverage-matrix.json` and prints the same metric; it refuses to write while any catalog or matrix error exists. `--check` remains the default and validates the catalog even when no matrix row is added. The matrix JSON schema is unchanged by the catalog. The same checker also enforces the hardening conventions: `provenScope`, `nativeRef` (`.rs` under `crates/` resolved by whole-identifier match; 42 rust + 3 conceptual entries), `relatedIssues`, `relatedRules` (rule rows only, mutual), `plan`, `dataEvidence`, and the `reference-divergences.json` decision register (exactly `DEC-1`..`DEC-29`, mandatory `counts` and `byClassification` matching the divergence list); see `README.md` for the rules and validation list.

## How to add or change a rule

1. Add the discovery proposal in `coverage-requirements.json` `proposals` (or add the rule as a documented extra when it was not a discovery proposal), using `idParts` only for scanner-forbidden IDs.
2. Register the rule in `rule-registry.json` and add its `coverage-matrix.json` row with non-empty oracle vectors, public citations and status-appropriate evidence; if the rule is an alias target, add the `alias` entry instead of a new exact proposal.
3. If a new out-of-scope boundary or D8 requirement is needed, add it to `outOfScopeBoundaries`/`d8Requirements`; if a discovery source count changes, update `discoverySources` and the constants in `check-coverage.py`.
4. Regenerate affected oracle vectors/citations and docs as described in `README.md`, then run:

```bash
node verification/c4/gen-oracle-vectors.mjs --check
python3 verification/c4/check-citations.py --check
python3 verification/c4/check-coverage.py --write
python3 verification/c4/check-coverage.py --check
node verification/c4/data-audit/check_item_inventory_integrity.mjs --check
```

All checks must pass; do not hide a missing or mis-mapped proposal by deleting its catalog entry — fix the registry/matrix mapping or record a reviewed alias/out-of-scope/extra decision with its rationale.
