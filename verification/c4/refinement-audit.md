> **Historical M5 refinement audit (pre-v2.1).** In the v2.1 model update the C4Refinement death module (`C4Refinement/DeathPenalty.lean`, two theorems) was retired with the v2.1 death-model correction. Current bridge state (Goal v13 reference-perfect): **C4Refinement audits 96 theorems across 13 modules; 22 bridged rules (20 proven, 2 runtime-equivalence), 9 rules classified refined; reference proof debt 0; Goal v14 runtime-equivalence obligations tracked separately** (`enchant.chance_and_safe`, `siege.castle_services_and_recovery`). Goal v12 added `C4Refinement/Servitor.lean` (1 theorem, `servitor.exp_penalty`) and `C4Refinement/HardCaps.lean` (5 theorems, `stats.hard_caps`); Goal v13 adds `C4Refinement/Combat.lean` (`damage.reflection`, 2 theorems), `C4Refinement/EnchantScaling.lean` (`enchant.stat_scaling`, 3 theorems) and `C4Refinement/Requirements.lean` (`req.bitmask_evaluator`, 2 theorems), and reclassifies `enchant.chance_and_safe` and `siege.castle_services_and_recovery` to `runtime-equivalence` (module/theorems retained). Death v2.1 and party Aeneas refinement are intentionally retired/deferred to Goal v14 clean-core runtime (runtime frozen); do not add bridge theorems against frozen legacy kernels — C4Spec proofs and oracle vectors carry reference truth (#295/#291/#363/#375). Weight refinement is none (canonical `weight.penalty_grade_and_effects` is clean-room `C4Spec.Stats`; frozen-parity `C4Refinement.WeightPenalty` stays on `inventory.weight_limit_and_penalty`). The `death.*` rows below are historical and are not part of the current refinement bridge; see `lean-assets.md` and `rule-registry.json` for current state.

# C4 refinement bridge audit (M4)

Audit of the Aeneas implementation-to-specification (Impl=Spec) bridge in
`crates/l2-c4-refinement-lean`, covering the pre-existing bridge, the new
geodata/weight/economy/warehouse/enchant/shop/siege refinements, the 42
`nativeRef` Rust mappings and the Aeneas-verified pure-core kernels. Runtime and
data are untouched; this is a model-only artifact.

> **Current Goal v13 reference-perfect update.** C4Refinement audits **96 theorems across 13 modules**, with **22 bridged rules (20 `proven`, 2 `runtime-equivalence`)** and **9 rules classified `refined`**. Goal v13 adds three pure-Lean bridges: `C4Refinement/Combat.lean` (`damage.reflection`, 2 theorems: `melee_reflection_split_wp`, `melee_reflection_split_refines`, provenScope component), `C4Refinement/EnchantScaling.lean` (`enchant.stat_scaling`, 3 theorems: `weapon_enchant_matk_bonus_refines`, `armor_enchant_def_bonus_refines`, `weapon_enchant_patk_bonus_refines`, provenScope component) and `C4Refinement/Requirements.lean` (`req.bitmask_evaluator`, 2 theorems: `requirements_bitmask_holds_wp`, `requirements_bitmask_holds_refines`, provenScope full); 7 new refinement claims bring the total to 4821 rule theorem claims (4773 spec + 48 refinement). The two runtime-equivalence rules (`enchant.chance_and_safe`, `siege.castle_services_and_recovery`) keep their modules/theorems and are Goal v14 runtime-equivalence obligations (not reference proof debt). Weight refinement is none (canonical clean-room proven; frozen-parity `WeightPenalty` only on `inventory.weight_limit_and_penalty`). Death v2.1 and party Aeneas refinement are intentionally retired/deferred to Goal v14 clean-core runtime — do not bridge frozen legacy kernels. Goal v12 added `servitor.exp_penalty` and `stats.hard_caps` (§3.8/§3.9); C4Spec adds 72 new theorem claims (Combat 36, Resurrect 15, Pet 8, Social 13) for final A6 internal four-build reference, WIT/pet and Noblesse/Olympiad/hero targets (C4Spec 5117 audits). Reference proof debt is 0; Goal v14 runtime-equivalence obligations are tracked separately in `verification/c4/runtime-target-matrix.json` (semanticUnresolved 0; no fake bridge).

## 1. Baseline and result

* Baseline (`develop` b68725835, D7 + theorem-audit governance merged; the refinement baseline is unchanged
  from M0): 9 refinement theorems, 6 rules with `refinementStatus: proven` and
  1 with `partial`.
* **Historical M4/M5 snapshot (pre-v2.1; superseded by the current 96 audits across 13 modules, 22 bridged rules: 20 proven / 2 runtime-equivalence, 9 classified refined — the audit count matches M4 coincidentally because the retired death module's two theorems were replaced by two enchant default-chance constant refinements; see §3.5):** at that snapshot after the M4/M5 pass there were **62 refinement theorems** (all audited in `C4Refinement/CheckAxioms.lean`, standard axioms only: `propext`, `Classical.choice`, `Quot.sound`) and **21 rules with a non-`none` bridge**: 18 `proven` (12 of them `classification: refined`) and 3 `partial` — a historical M4/M5 figure superseded by the current 22 bridged rules (20 proven, 2 runtime-equivalence) and 9 refined after the v2.1 death retirement and Goal v12 bridges.
* `crates/l2-c4-spec-lean` gains `C4Spec/BridgeKernels.lean` and
  `C4Spec/Proofs/BridgeKernels.lean` (46 new theorem/lemma declarations, all 46
  listed in `C4Spec/CheckAxioms.lean`; c4-spec grows from 2,060 theorems on
  `b68725835` (2,054 after D7 + 6 theorem-audit governance) to 2,106) with
  clean-room models for kernels that lacked a C4Spec definition: effective
  weight run-speed table, NPC sell price, wallet transfer, stack split/merge,
  warehouse fee and deposit/withdraw state, enchant outcome, servitor EXP
  penalty table. Existing C4Spec models are reused for progression, death
  penalty, weight grade/regen/blocks, geodata, siege delay and enchant base
  chance.
* New extraction dependency: `crates/l2-c4-refinement-lean/lakefile.lean`
  requires `l2-geodata-lean` (the other new modules use the already-required
  `l2-progression-lean`, `l2-c4-rules-lean`, `l2-economy-lean`); the
  `c4-verification.yml` path filters now include `crates/l2-geodata-lean/**` and
  `crates/l2-geodata-verified/**`. No Rust crate or extraction was modified, so
  no `extract-lean.sh --check` key changed.

Commands run in the worktree:

```
bash verification/check-proofs.sh c4-refinement   # 96 theorems, standard axioms
bash verification/check-proofs.sh c4-spec          # C4Spec theorems, standard axioms (audit count in lean-assets.md)
python3 verification/c4/check-coverage.py --check  # 377 rows / 316 rules OK
node verification/c4/gen-oracle-vectors.mjs --check # 102 files OK (vector total refreshed by lean-vectors/lead)
node verification/c4/gen-depth-matrix.mjs --check   # 316/316 OK
python3 verification/c4/check-depth.py --check      # 316/316, 0 evidence errors
```

**Refinement status semantics.** `refinementStatus: proven` means the claimed
kernel(s) listed in `refinementTheorems` are bridged by those theorems to the
C4Spec model (`leanSpec.refinement` / `refinementModule`); scope and residual
runtime limits are recorded in `model`/`gapNotes` (and `provenScope` where the
rule is `classification: refined`). It does not mean the whole rule is verified:
runtime f64/SQL/guard/handler paths stay tested-only as noted per rule.
`partial` means only a subset of the rule's kernels is bridged (for example a
delay or default-chance kernel, or the rounding kernel without the unextracted
interval selection); `none` means no bridge.

## 2. Audit of the pre-existing bridge (7 rules, 9 theorems)

| Rule | Refinement theorem(s) | Extracted kernel | C4Spec model | Non-vacuous? | Runtime input/output coverage |
| --- | --- | --- | --- | --- | --- |
| `progression.max_level` | `effective_level_cap_refines`, `clamp_level_refines`, `maximum_allowed_experience_refines` | `effective_level_cap`, `clamp_level`, `maximum_allowed_experience` | `C4Spec.Progression` | Yes: exact value equations for all `u32`/slice inputs (not just bounds) | `clamp_level` requires `1 <= cap`; config validates `maxLevel` in `1..=78` and `contentCap <= maxLevel`, and callers pass `effective_cap.max(1)`. Table-length/`thresholds[0]=0` preconditions hold for the 80-entry C4 table at `data/Templates/Experience/experience.json` (`cap` in 1..78). |
| `progression.exp_cap_award` | `apply_exp_award_refines` | `apply_exp_award` | `C4Spec.Progression.applyAward` | Yes: requested/accepted/discarded/total exact and conservation | Overflow saturating-add edge is outside C4 ranges; over-cap preservation is a runtime policy outside the kernel. |
| `progression.level_resolution` | `level_for_experience_refines` | `level_for_experience` | `C4Spec.Progression.levelForExperience` | Yes: uniqueness via `levelForExperience_spec` + `level_for_experience_spec` | Requires `1 <= cap`, `cap < thresholds.length`, `thresholds[0] = 0`; satisfied by config range 1..78 and the 80-entry table. Invalid/short tables are runtime-tested only. |
| `exp.experience_table` | the five progression refines | same | same | Same kernels; table rows themselves are reference-compared, not formalized (`leanStatus proven-component`, `classification tested-only`) | Table 78/78 levels match C4 references; `level_for_experience`/`resolve_exp_progression` extracted specs. |
| `death.exp_loss_brackets` | `death_exp_loss_bps_refines` | `death_exp_loss_bps` | `C4Spec.DeathPenalty.deathExpLossBps` | Yes: exact 1000/700/400 and quartered 250/175/100 for all `u32` levels | Runtime context wiring (issue 295) remains a runtime handoff/partial coverage recorded in gapNotes (historical v2.1 row). |
| `death.quarter_penalty` | `death_exp_loss_bps_refines` | `death_exp_loss_bps` (quarter flag) | `C4Spec.DeathPenalty.deathExpLossBps` | Yes: exact quartered brackets for all `u32` levels and both flags | Ranked alongside `death.exp_loss_brackets`; live clan-war/festival callers tracked by issue 295. |
| `death.level_interval_rounding` | `death_exp_loss_refines` | `death_exp_loss` | `C4Spec.DeathPenalty.deathExpLoss` | Yes for the guarded rounding kernel: exact `some` result (half-up formula) and `none` on overflow guards for all `u64`/`u32` inputs | Partial: interval selection (`l2-cold-world-core::death_level_interval`) and the context/subtraction pipeline (`death_penalty`) are not Aeneas-extracted; C4Spec `deathLevelInterval`/`deathPenaltyLoss` match the runtime code on valid tables. |

No existing refinement theorem is vacuous: each proves an equality (or exact
`Option` match) between the extracted `l2_*_verified` function and a C4Spec
definition for a quantified input domain; no theorem is `True`-valued or
placeholder-backed. `thresholdsFn_eq_getElem` and `clamp_level_wp` are helpers
feeding the public equalities.

## 3. Refinement modules (59 new theorems since M4; 13 modules / 96 audits current)

### Shared bridge ownership

Bridge modules and `C4Spec.BridgeKernels` definitions are shared across rules;
the registry keeps per-rule ownership in the rule rows while the theorems live in
shared modules:

* `C4Refinement.Geodata` bridges the four `geodata.*` rules (each rule claims
  only its own kernel theorems; helper lemmas are shared).
* `C4Refinement.WeightPenalty` bridges `inventory.weight_limit_and_penalty`
  (frozen-runtime parity) with five theorems; `weight.penalty_grade_and_effects`
  moved to the canonical C4Spec.Stats clean-room model with post-runtime formal
  proof debt recorded in registry/DEC-23 (D-11).
* `C4Refinement.Economy` bridges `adena.wire_cap` (`transfer_adena_refines`) and
  `stack.split_merge_cap` (`split_stack_refines`, `merge_stacks_refines`).
* `C4Refinement.Warehouse` bridges `warehouse.deposit_fee`
  (`warehouse_deposit_fee_refines`, `warehouse_deposit_refines`) and
  `warehouse.deposit_withdraw_conservation` (`warehouse_deposit_refines`,
  `warehouse_withdraw_refines`); `warehouse_deposit_refines` is shared.
* `C4Refinement.Enchant` bridges `enchant.outcome_and_break`
  (`apply_enchant_refines`) and `enchant.chance_and_safe`
  (`default_weapon_enchant_chance_refines`, `armor_enchant_chance_refines`,
  `accessory_enchant_chance_refines`).
* `C4Spec.BridgeKernels` definitions are shared by several rules:
  `weightPenaltyRunSpdPct` (weight/inventory), `transferAdena`,
  `splitStack`/`mergeStacks`, `warehouseDepositFee`/`warehouseDeposit`/
  `warehouseWithdraw`/`warehouseDepositThenWithdraw`, `npcSellPrice`,
  `enchantOutcome`/`effectiveEnchantMax`, and `servitorExpPenaltyPct` (claimed
  by the Goal v12 `C4Refinement.Servitor` bridge, §3.8). `C4Spec.Stats` clamp
  definitions are bridged by `C4Refinement.HardCaps` (§3.9).
  `C4Refinement/CheckAxioms.lean` audits every module theorem once (96/96); rule rows cite only their own `refinementTheorems`, so
  the same theorem can legitimately appear under two rules with different
  scope/limits in `gapNotes`.

### 3.1 `C4Refinement.Geodata.lean` (19 audited theorems; rules `geodata.*`)

Extracted `l2_geodata_verified` -> `C4Spec.WorldRules`:

* `decode_cell_z_refines`, `decode_cell_nswe_refines`: exact 12-bit signed Z
  (`* 8`, including the `hi >= 16384 -> -32768` branch) and NSWE low-nibble for
  all `u16` cell words. Full block-type dispatch/nearest-layer/fallbacks stay
  tested-only (tested by the 65,536-value l2-geodata-verified test and vectors).
* `block_index_in_region_refines`, `cell_in_block_refines`: exact index
  equations for all `u32` local coordinates using the
  `(x % 32768) / 128 % 256 = x / 128 % 256` and `/ 16 % 8` identities.
* `cell_step_allowed_refines`: exact iff for the four C4 exit bits
  (E=1, W=2, S=4, N=8) and all `i32` elevations;
  `hasExitBit_eq_bitwise` bridges the C4Spec division-based exit bit to the Rust
  bitwise `&` over the 16 low-bit residues.
* `see_over_clear_refines`: exact `cur_z - ref_z <= 64` for all `i32`.
* `vertical_heuristic_units_refines`, `vertical_heuristic_symmetric_refines`:
  exact `ceil(|endZ - cz| / 64) * 16` and symmetry for all `i32` elevations.

Helpers (`localX_toNat`, `localY_toNat`, `mod_32768_div_*`,
`nat_bne_eq_decide_ne`, `natCast_ediv_mul_eq`, `decode_cell_*_wp`,
`block_index_in_region_wp`, `cell_in_block_wp`) are audited too.

Scope limits: region-offset/local derivation, f64 fallback, walk/A*/LOS chains,
block-type dispatch and barriers remain tested-only. Rules stay
`tested-only`/`modeled-invariant` (`leanStatus proven-component`); the exact
kernel bridge is recorded in `refinementTheorems`.

### 3.2 `C4Refinement.WeightPenalty.lean` (5 theorems; frozen-parity rule `inventory.weight_limit_and_penalty` only; canonical `weight.penalty_grade_and_effects` is clean-room only)

* `weight_penalty_grade_refines`: exact 0..4 grade for all `u64` load/capacity
  pairs, matching the C4Spec cross-multiplied thresholds 50% / 2:3 / 80% / 100%
  and both zero cases.
* `weight_penalty_run_spd_pct_refines`: exact effective table
  `[100,100,50,50,0]` for every `u8` grade against
  `C4Spec.BridgeKernels.weightPenaltyRunSpdPct`.
* `weight_penalty_regen_pct_refines`: exact `[100,50,50,10,10]` on the reachable
  `grade <= 4` domain. Note: for unreachable grades > 4 the extracted default is 10 while `C4Spec.Inventory.weightPenaltyRegenPct` defaults to 100; grades above 4 are unreachable so this is recorded only as a historical ledger/comment note in `C4Refinement/WeightPenalty.lean` — it is not a `knownDivergences` entry (`weight.penalty_grade_and_effects#3` is the refinement-scope divergence, not a regen edge).
* `weight_penalty_blocks_combat_refines`, `weight_penalty_blocks_move_refines`:
  exact `grade >= 3` / `grade >= 4` gates for all `u8`.

**Historical M4/M5 note (superseded by the D-11 split below):** at that snapshot `weight.penalty_grade_and_effects` was briefly `classification: refined` (`provenScope: component`) while `inventory.weight_limit_and_penalty` received the same five theorems and stayed `tested-only`; the current registry assigns the five theorems only to the frozen-parity `inventory.weight_limit_and_penalty` and keeps the canonical rule clean-room proven with `refinementStatus: none` (Goal v14 runtime-equivalence obligations).

**D-11 canonical split (weight):** the five `C4Refinement.WeightPenalty`
theorems now belong only to `inventory.weight_limit_and_penalty` and cover the
frozen-runtime parity model (`C4Spec.Inventory`/`BridgeKernels` vs extracted
kernels: 2/3 cut, regen 100/50/50/10/10, Lv3 combat mute, Lv4 wire run speed 50).
The advisory `weight.penalty_grade_and_effects` rule adopts the four-build
cross-check canonical model in `C4Spec.Stats` (inclusive 50 / 66.6 exact / 80 /
100 thresholds, speed 100/100/50/50/0, HP/MP regen 100/50/50/50/10, no
grade-gated combat mute, Lv4 speed 0; `p_weight_penalty` bonus reduction and
`p_weight_limit` max-load scaling noted) as `classification: proven`,
`refinementStatus: none`. This is Goal v14 runtime-equivalence obligations: no extracted kernel matches the canonical parameters; re-refinement is a Goal v14 clean-core follow-up (#331/#340). Complete server review found the grade consumed only for movement/regeneration multipliers and status reporting; no server-side grade-gated combat, quest or action check exists beyond the Lv4 zero-speed movement penalty (client/emulator quest gates are a documented public divergence; #331/#340).

### 3.3 `C4Refinement.Economy.lean` (6 theorems; rules `adena.wire_cap`, `stack.split_merge_cap`)

* `transfer_adena_refines`: exact `Option` result for all `u64` inputs: `none`
  iff amount is zero, a balance exceeds `MAX_ADENA`, or source/destination room
  is insufficient; otherwise exact `(from - amount, to + amount)` with both
  balances <= `MAX_ADENA` and conservation. C4Spec proofs also pin
  `transferAdena_none_iff`, `transferAdena_some_iff` and conservation.
* `split_stack_refines`, `merge_stacks_refines`: exact `Option` results and
  exact split/merge values for all `u64` inputs; C4Spec proofs pin none/some
  iff, conservation and stack bounds.

Milestone 5 audit miscitation fixes: `adena.wire_cap` now cites only
`transfer_adena_spec` + its own refinement; `stack.split_merge_cap` cites only
`split_stack_spec`/`merge_stacks_spec` + its refines.

### 3.4 `C4Refinement.Warehouse.lean` (6 theorems; rules `warehouse.deposit_fee`, `warehouse.deposit_withdraw_conservation`)

* `warehouse_deposit_fee_refines`: exact fee `slot_count * 30` and overflow
  refusal iff `slot_count > MAX_ADENA / 30` for all `u64` slot counts.
* `warehouse_deposit_refines`, `warehouse_withdraw_refines`: exact `Option`
  state transitions for all `u64` inputs (none iff item_count is zero or any
  cap/balance/room guard fails; exact `invAdena`/`whAdena`/`invItem`/`whItem`
  updates for the extracted `WarehouseState` fields mapped onto
  `C4Spec.BridgeKernels.WarehouseLedger`).

Milestone 5 audit miscitation fixes: `warehouse.deposit_fee` cites only
`warehouse_deposit_fee_spec` + `warehouse_deposit_spec`; the conservation rule
cites `warehouse_deposit_spec`, `warehouse_withdraw_spec`,
`deposit_then_withdraw_spec`; each rule now cites only its own refinements.
Batch-level Adena preconditions, SQL persistence (issue 340), legacy
non-stackable slot counting and the round-trip caller remain tested-only.

### 3.5 `C4Refinement.Enchant.lean` (7 audited theorems: 4 refinement theorems plus 3 bridge helpers; rules `enchant.outcome_and_break`, `enchant.chance_and_safe`)

* `apply_enchant_refines`: exact `Option` outcome for all `u16` level,
  `safe_level`, `max_level` and both `success`/`blessed` flags: `none` iff the
  effective max exceeds 32767 (including `max_level > 32767`) or
  `level >= effective max`; otherwise safe/success increment, blessed reset to
  `+0` without break, non-blessed reset to `+0` with break. This resolves the
  old component gap (reject iff and exact non-safe/non-blessed break branch).
* `default_weapon_enchant_chance_refines`: extracted weapon base chance 40
  (magic) / 66 (fighter) matches `C4Spec.Enchant.baseChance .weapon` for both
  `Bool` inputs. The proof unfolds the extracted
  `default_weapon_enchant_chance_pct` kernel directly;
  `C4Lean.Proofs.default_weapon_enchant_chance_spec` remains audited in the
  C4Lean crate but is not cited as rule evidence.
* `armor_enchant_chance_refines`: extracted `ARMOR_ENCHANT_CHANCE_PCT` (52)
  matches `C4Spec.Enchant.baseChance .armor` for both `Bool` magic flags; the
  proof unfolds the extracted constant directly.
* `accessory_enchant_chance_refines`: extracted `ACCESSORY_ENCHANT_CHANCE_PCT`
  (54) matches `C4Spec.Enchant.baseChance .accessory` for both `Bool` magic
  flags; the proof unfolds the extracted constant directly.

`enchant.outcome_and_break` becomes `classification: refined`
(`provenScope: full` for the pure transition; caller `safeLevel` derivation,
runtime guards (issue 347), config overrides (issue 321), RNG and SQL remain
tested-only). `enchant.chance_and_safe` keeps `refinementStatus: partial` with
**Goal v14 runtime-equivalence obligations**: all extracted default-chance kernels are bridged (weapon
function 40/66 plus armor/accessory constants 52/54), while the config/scroll-type
override (`enchant_chance`), safe predicate (`is_safe_enchant`),
`max_enchant_for`, the `safe=100` branch and the RNG roll live in unverified
`l2-items-core`/server code and are not Aeneas-extracted (no `l2-items-verified`
crate; extracting or adding one is a Rust change, frozen). Bridging them purely
in Lean is therefore not feasible without fake refinement; they stay
C4Spec-model + vector tested-only, and the Goal v14 runtime-equivalence obligations is recorded in
`rule-registry.json`, the `lean-depth-matrix` limit and `lean-assets.md` §8.3.

### 3.6 `C4Refinement.ShopPrice.lean` (2 audited theorems: 1 refinement theorem plus the WP helper; rule `shop.sell_price_and_guards`)

* `npc_buy_price_refines`: exact `0` for `base <= 0` and
  `max(1, floor(base / 2))` for all `i64` base prices against
  `C4Spec.BridgeKernels.npcSellPrice`, resolving the previous bounds-only gap.
  The `canSell` guard chain (pet-locked inconsistency, issue 337; 250 vs 148
  sell-line cap; SQL guards) remains runtime-tested only; `provenScope`
  changes from `bounds` to `component`.

### 3.7 `C4Refinement.Siege.lean` (1 theorem; rule `siege.castle_services_and_recovery`)

* `siege_mass_teleporter_delay_refines`: extracted delay is exactly 30000 ms
  when any Life Control Tower lives and 480000 ms when all are destroyed,
  matching `C4Spec.Siege.massTeleporterDelay`. The proof unfolds the extracted
  delay kernel directly; `EconomyLean.Proofs.siege_mass_teleporter_delay_spec`
  remains audited in the economy crate but is not cited as rule evidence. The
  rule's refinement stays `partial` with **Goal v14 runtime-equivalence obligations**: only the
  extracted `siege_mass_teleporter_delay_ms` kernel exists in the
  Aeneas-verified crates and is bridged; auto-renew/service-disable, fee
  tables/periods, recovery scope, regalia/mercenary gates, support-buff tiers and
  treasury state have no Aeneas-extracted Rust kernel - runtime castle
  service/treasury/recovery state is absent (issues 212/297/334) and any bridge
  would require new or newly extracted Rust kernel code (Rust changes frozen).
  Those components remain C4Spec-only component proofs plus vector/test-pinned
  data; the Goal v14 runtime-equivalence obligations is recorded in `rule-registry.json`, the
  `lean-depth-matrix` limit and `lean-assets.md` §8.3.

### 3.8 `C4Refinement.Servitor.lean` (1 theorem; rule `servitor.exp_penalty`)

* `servitor_exp_penalty_refines (skill_id : Std.U32) : ∀ r, l2_c4_rules_verified.servitor_exp_penalty_pct skill_id = ok r → r.val = C4Spec.BridgeKernels.servitorExpPenaltyPct skill_id.val`:
  exact skill-id table for all `u32` inputs (1331–1333 → 5%, 1276–1278 → 10%,
  {25,283,1129,1334} → 15%, {301,1111,1128,1226} → 30%,
  {1154,1225,1227,1228} → 90%, otherwise 0%). `servitor.exp_penalty` becomes
  `proven` (`provenScope: full`) for the declared table kernel; owner EXP
  multiplication/rounding, SP application (EXP-only final default in solo and
  party paths), summon-state skill id and the runtime reward pipeline remain
  runtime handoff (#322/#387).

### 3.9 `C4Refinement.HardCaps.lean` (5 theorems; rule `stats.hard_caps`)

* `clamp_crit_rate_refines`, `clamp_patk_spd_refines`, `clamp_cast_spd_refines`,
  `clamp_run_spd_refines`, `clamp_base_stat_index_refines`: exact equality of the
  five extracted `l2_c4_rules_verified` clamp kernels to
  `C4Spec.Stats.clampCritRate` / `clampPatkSpd` / `clampCastSpd` /
  `clampRunSpd` / `clampBaseStatIndex` for all `Std.I32` inputs (base-stat
  index compared as `Int`). `stats.hard_caps` becomes `proven` (`provenScope:
  full`) for the declared five-clamp scope; hot call sites, inline crit clamp
  and f64 stat application remain runtime-tested (handoff #287, cross-ref
  #293). `C4Spec.Stats.clampMagicCritPermille` is outside the declared scope
  (owned by `crit.magic`/Stats scope).

### 3.10 Goal v13 pure-Lean bridges (`Combat`, `EnchantScaling`, `Requirements`)

Goal v13 closes the three pure-Lean bridgeable follow-ups with extracted-kernel bridges (7 claims): `C4Refinement.Combat.melee_reflection_split_wp` / `melee_reflection_split_refines` (`damage.reflection`, provenScope component; 3 module audits including `u64_mul_ok_bound`), `C4Refinement.EnchantScaling.weapon_enchant_matk_bonus_refines` / `armor_enchant_def_bonus_refines` / `weapon_enchant_patk_bonus_refines` (`enchant.stat_scaling`, provenScope component; 15 module audits including helper lemmas), and `C4Refinement.Requirements.requirements_bitmask_holds_wp` / `requirements_bitmask_holds_refines` (`req.bitmask_evaluator`, provenScope full; 10 module audits including flag lemmas). The three rules become `classification: proven` with `refinementStatus: proven`; `enchant.chance_and_safe` and `siege.castle_services_and_recovery` keep their modules/theorems and become `refinementStatus: runtime-equivalence` (Goal v14 runtime-equivalence obligations, not reference proof debt). C4Refinement totals: 96 audits / 13 modules; 22 bridged rules (20 proven, 2 runtime-equivalence); 9 refined.

## 4. `nativeRef` (42 Rust mappings) and pure-core kernel audit

* 42 `nativeRef` Rust mappings: Goal v12 bridges the `stats.hard_caps` five
  clamp kernels (§3.9) and `servitor.exp_penalty` (§3.8). Remaining **3
  pure-Lean bridgeable follow-ups** (`enchant.stat_scaling` three bonuses;
  `req.bitmask_evaluator`; `damage.reflection` integer split), **1 partial**
  (`clan_war.quartering_input`: death bps already bridged; handler and
  f64/String war relation not), and the remainder **not tractable**
  (stateful/I/O handlers, JSON data loaders, heavy quest engine, f64/continuous
  kernels, unverified Vec/String/rule-struct kernels). The pure-Lean follow-ups
  need small model/extraction wrappers (`enchant_bonus_steps`/
  `clamp_enchant_bonus_i32` specs, `l2-stat-lean` require + raw-u32 mapping,
  `l2-combat-lean` require + non-overflow split) and are optional P3, not
  runtime-dependent debt.
* Of the 136 rules with `rustImplementation.pureCore` entries, 33 have at least
  one kernel in an Aeneas-verified crate. Bridged discrete kernels now cover:
  geodata (7 functions + symmetry), weight penalty (5 kernels), wallet
  transfer, stack split/merge, warehouse fee/deposit/withdraw, enchant outcome,
  NPC sell price, default weapon enchant chance, siege mass-delay, the servitor
  EXP-penalty table (§3.8) and the five hard-stat clamps (§3.9) — 96 audits
  across 13 modules.
* Not attempted (recorded reasons): `l2-cold-world-core` (67 refs: f64, heal,
  party, item-sharing and state pipelines without a verified pair),
  `l2-hot-combat-core` (31: f64 hit/crit/damage math), `l2-siege-core`,
  `l2-items-core` armor sets/enchant rules, `l2-party-core`, `l2-clan-core`,
  `l2-skills-core` (rule structs), `l2-quest-core` (heavy declarative engine),
  and `l2-server` handlers/SQL/data loaders. `l2-c4-rules-core` re-exports the
  verified kernels but also holds unverified f64 helpers.

## 5. Rules updated

All rule updates are mirrored in `rule-registry.json` and
`coverage-matrix.json`; the exact per-rule patch is exported in
`verification/c4/refinement-rule-updates.json` (tracked; historical M4/M5 ledger; includes `depthRecommendations` and a superseded note on the weight entry). Its `rules` array covers the 21 rules whose registry entries changed in that historical PR (20 bridged rules plus `enchant.stat_scaling`, whose
gapNotes changed while `refinementStatus` stays `none`); `exp.experience_table`
is an unchanged baseline proven bridge (5 refinement theorems) and is listed in
the table below, not in the ledger.

| Rule | Status change | Classification / scope | Refinement module |
| --- | --- | --- | --- |
| `progression.max_level` | none -> proven (existing) | `proven` -> `refined`; scope full | `Progression.lean` |
| `progression.exp_cap_award` | existing proven | `proven` -> `refined`; scope full | `Progression.lean` |
| `progression.level_resolution` | existing proven | `proven` -> `refined`; scope full | `Progression.lean` |
| `death.exp_loss_brackets` | existing proven | `proven` -> `refined`; scope full | `DeathPenalty.lean` |
| `death.quarter_penalty` | existing proven | `proven` -> `refined`; scope full | `DeathPenalty.lean` |
| `exp.experience_table` | existing proven | kept `tested-only` (proven-component) | `Progression.lean` |
| `death.level_interval_rounding` | existing partial | kept `tested-only`; scope note extended | `DeathPenalty.lean` |
| `weight.penalty_grade_and_effects` | none -> proven | **historical M4/M5 row, superseded by D-11 split:** current `proven`/clean-room with `refinementStatus: none`; `C4Refinement.WeightPenalty` belongs only to `inventory.weight_limit_and_penalty` | `WeightPenalty.lean` (frozen parity only) |
| `inventory.weight_limit_and_penalty` | none -> proven | kept `tested-only` (runtime f64/dup gap) | `WeightPenalty.lean` |
| `adena.wire_cap` | none -> proven | `proven` -> `refined`; scope full | `Economy.lean` |
| `stack.split_merge_cap` | none -> proven | `proven` -> `refined`; scope full | `Economy.lean` |
| `warehouse.deposit_fee` | none -> proven | `proven` -> `refined`; scope component | `Warehouse.lean` |
| `warehouse.deposit_withdraw_conservation` | none -> proven | `proven` -> `refined`; scope full | `Warehouse.lean` |
| `enchant.outcome_and_break` | none -> proven | `proven` -> `refined`; scope full | `Enchant.lean` |
| `enchant.chance_and_safe` | none -> partial | kept `tested-only` | `Enchant.lean` |
| `shop.sell_price_and_guards` | none -> proven | `proven` -> `refined`; scope bounds -> component | `ShopPrice.lean` |
| `geodata.cell_decode` | none -> proven | kept `tested-only` (proven-component) | `Geodata.lean` |
| `geodata.cell_step_rule` | none -> proven | kept `tested-only` (proven-component) | `Geodata.lean` |
| `geodata.region_cell_index` | none -> proven | kept `tested-only` (proven-component) | `Geodata.lean` |
| `geodata.astar_heuristic` | none -> proven | kept `modeled-invariant` (proven-component) | `Geodata.lean` |
| `siege.castle_services_and_recovery` | none -> partial | kept `modeled-invariant` (proven-component) | `Siege.lean` |

### 5.1 Goal v12 pure-Lean bridges (current state)

| Rule | Status change | Classification / scope | Refinement module |
| --- | --- | --- | --- |
| `servitor.exp_penalty` | none -> proven | `proven`; `provenScope: full` (exact skill-id table bridge); runtime owner-EXP/SP pipeline handoff #322/#387 | `Servitor.lean` |
| `stats.hard_caps` | none -> proven | `proven`; `provenScope: full` (declared five clamp kernels); hot call sites/f64 stat application handoff #287/#293 | `HardCaps.lean` |

Goal v12 current counts: C4Refinement audits **96 theorems across 13 modules**;
22 bridged rules (20 `proven`, 2 `runtime-equivalence`); 9 `refined`; 33 formal-only
proof-debt items; Goal v14 runtime-equivalence obligations 13; pure-Lean bridgeable follow-ups 3;
semanticUnresolved 0.

## 6. Remaining work and recommendations

1. **Goal v14 runtime-equivalence obligations (13 rules; Goal v14 clean-core runtime):**
   `enchant.chance_and_safe` (partial: config/scroll-type override, safe
   predicate, max-enchant and RNG roll live in unverified runtime code),
   `siege.castle_services_and_recovery` (partial: only the mass-teleporter delay
   kernel is extracted and bridged; fee tables, auto-renew/service-disable,
   recovery, regalia/mercenary, support tiers and treasury state have no
   extracted kernel), `weight.penalty_grade_and_effects` (canonical model has no
   extracted kernel; frozen-parity `WeightPenalty` covers only
   `inventory.weight_limit_and_penalty`), the 8 death/party deferral rules
   (`death.exp_loss_brackets`, `death.quarter_penalty`,
   `death.level_interval_rounding`, `exp.party_bonus_table`, `exp.party_shares`,
   `exp.party_valid_cutoff`, `party.group_scope`, `party.reward_scope`),
   `hit.physical`, and `skillreq.weapon_mask_and_weapons_allowed`. Closure
   trigger: Goal v14 clean-core runtime implements canonical kernels/state
   (death taper/context, party reward pipeline, canonical weight parameters,
   enchant override/safe/max/roll, castle services/treasury, integer/clean-room
   hit kernel, pure weapon-mask kernel) → extract new Aeneas kernels/state and
   bridge; never bridge frozen legacy death/party or frozen-parity weight
   kernels; no fake bridge. `semanticUnresolved` remains 0; these are formal
   proof debt, not semantic blockers.
2. **Pure-Lean bridgeable follow-ups (3; optional P3, not runtime-dependent
   debt):** `enchant.stat_scaling` (three scaling bonuses extracted;
   classification f64/unverified wrapper remains runtime-tested),
   `req.bitmask_evaluator` (kernel extracted and C4Spec model proven; rule is
   unwired awaiting wire-vs-retire #346), `damage.reflection` (integer split
   extracted and C4Spec model proven; f64 percent conversion/runtime
   application absent #293/#375). Bridging them is optional and would not change
   target semantics or blocking.
3. **Not tractable as Impl=Spec:** `l2-cold-world-core` handlers/f64 pipelines,
   `l2-hot-combat-core` f64 formulas, `l2-quest-core` declarative engine,
   `l2-items-core` armor sets/enchant rules, and `l2-server` SQL/I/O handlers.
   These stay at their C4Spec/component or vector tests. **Death v2.1 and party
   Aeneas refinement are intentionally retired/deferred to Goal v14 clean-core
   runtime** (runtime frozen; do not bridge frozen legacy kernels; C4Spec proofs
   + oracle vectors carry reference truth; #295/#291/#363/#375). Post-runtime
   proof debt and the weight canonical-vs-frozen split are tracked separately; no
   partial→proven change is implied.
4. **Axiom/CI governance:** C4Refinement's 96 theorems are all audited in
   `C4Refinement/CheckAxioms.lean` (96/96, standard axioms only);
   `C4Spec/Proofs/BridgeKernels.lean` is fully listed in
   `C4Spec/CheckAxioms.lean`; `check-theorem-audits.py` enforces static
   cross-crate audit closure. Goal v13 adds 72 C4Spec claims (Combat 36, Resurrect 15, Pet 8, Social 13), bringing C4Spec to 5117 audits and 4821 rule theorem claims; the Social Noblesse/Olympiad/hero model is included.
5. **Docs sync:** `lean-assets.md` §8.3, `verification/c4/README.md`,
   `runtime-target-matrix.json`, `lean-depth-matrix.{json,md}` and the depth
   shards are synchronized to Goal v12 (96 audits / 13 modules, 22 bridged / 17
   proven / 2 runtime-equivalence, refined 9, Goal v14 runtime-equivalence obligations 13, 3 pure-Lean
   follow-ups). `refinement-rule-updates.json` remains the historical M4/M5
   ledger; Goal v12 per-rule updates live in `rule-registry.json` and the depth
   shards.
