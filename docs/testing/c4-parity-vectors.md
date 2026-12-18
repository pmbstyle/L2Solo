# C4 Parity Vectors

The file `crates/l2-server/tests/fixtures/c4_parity_vectors.json` stores expected
formula values generated from the project's pre-cutover JS reference and from
public C4 reference rules. The Rust integration test
`crates/l2-server/tests/c4_parity_vectors.rs` calls production functions and
compares their output with those vectors. It never recomputes an expected value
using the Rust implementation under test.

C4 reference behavior means the public C4 client/world behavior and the public C4
database references at <https://l2hub.info/c4/>. The authoritative pre-cutover JS
reference is `2dc729593^` / `b7df731ac`; the older `559c85a0b` snapshot predates the
C4 death EXP bracket fix (see §5 for the independent C4 reference layer).

## 1. Provenance and regeneration

```bash
node scripts/testing/generate-c4-parity-vectors.js
# optional: --out <file>
# --ref accepts only 559c85a0b; other refs are rejected (see below)
```

The generator is pinned to the designated pre-cutover JS reference commit
`559c85a0b`. It extracts the reference modules and data tables from public git
history, executes them with thin stubs, and writes the committed JSON fixture. It
needs only Git and Node.js built-ins; no local worktree, native addon or npm package
is required. `--ref` accepts only `559c85a0b`: that reference keeps `Formulas.js`
pure JS, while the final pre-cutover commit (`b7df731ac`) moved base-stat and
skill-effect helpers behind the native `C4RulesNative` addon, which this
dependency-free generator does not load.

- Executed from `559c85a0b`: `MobExperience.js`, `ProgressionCap.js`,
  `PartyRewardMath.js`, `ProgressionRates.js`, `ClassProgression.js`, pure-JS
  `Formulas.js`, `NpcSellRules.js`, `OverhitReward.js`, `Karma.js`,
  `PkDropPolicy.js` (with `C4BeginnerShots.js` and the starter-item table),
  and the reference data tables (`experience.json`, `class-vitals.json`,
  `c4_mobius_monsters.json`, `Templates/Items/items.json`).
- Unchanged at `b7df731ac` (verified by `git diff` between the two commits):
  `MobExperience`, `ProgressionCap`, `PartyRewardMath`, `ProgressionRates` and
  `ClassProgression`; the `Formulas` vectors cover only pure functions unchanged
  across both commits.
- Deliberately pinned from current C4 reference rather than `559c85a0b`: the
  base-stat integer-percent tables (`base_stat_mod`), hard caps/brackets, and the
  shield perfect-block default. `559c85a0b` used floating-point base-stat helpers
  and a 0% default perfect block; the final reference moved base stats behind the
  native rules engine and uses 5%. That is why base-stat-dependent formulas such as
  `calcPAtk` are not emitted as strict float vectors from `559c85a0b`, why the
  caps section pins the C4 caps independently, and why the shield vectors pass
  `perfectBlockRate: 5` explicitly and use DEX 20 where both stat tables agree.
- `NpcSellRules.npcBuyPrice` is evaluated from the extracted JS module with inert
  stub requires; only the self-contained price helper is called. `PkDropPolicy` is
  evaluated with the extracted `C4BeginnerShots` module and a starter-item stub
  (matching `StarterItemCatalog.importIds(require('Templates/Items/items.json'))`)
  plus an injected deterministic `rng`; its expected drop plans replay the exact
  global-roll + per-item-chance draw order.
- The `caps` section encodes public C4 reference caps/brackets (hard stat caps,
  death EXP brackets, weight-penalty thresholds, servitor EXP penalties, henna
  slots/fee, raid-curse level gap, base enchant chances). These expected values are
  C4 rules, not Rust outputs. `exp.deathLoss` uses the same C4 death EXP brackets
  (10% / 7% / 4% for L1-19 / L20-39 / L40+, quartered in clan war/festival), which is
  what the final pre-cutover JS reference (`2dc729593^` / `b7df731ac`)
  delegates to `C4RulesNative.deathExpLossBps`; the older `559c85a0b` snapshot still
  had the superseded linear `6.5 - 0.07 * level` taper.
- **Runtime:** the committed fixture was generated with the project runtime Node.js
  22.23.0 (V8). Another Node major can change the last floating digits of
  `Math.pow`/rounding; the Rust consumers compare with a `1e-9` relative tolerance
  (so drift is absorbed), and Node 22.23.0 should be used for a byte-identical
  fixture diff.

## 2. Rounding and data notes

- **EXP ordering (JS parity):** `level^2 * rewardExp` (acquired base) -> `MobExperience`
  gap factor -> `PartyRewardMath` solo share `Math.round(share)` ->
  `ExperienceReward` `Math.round(share * expRate * expMul)` and
  `Math.round(share * spRate)`. Rate multiplication happens **after** the party
  share rounding, so a fractional share can round to 0 SP and stay 0 at x100.
- **Gremlin (5198) data rounding:** the C4 reference sample lists
  `acquire_exp_rate 29.39`, while the JS reference reward row stores `exp = 29`.
  The JS formula `level^2 * reward` uses 29, so solo x1 gives 29 EXP / 2 SP and
  x50 with `expRate 2.0` gives 2900 / 200. The vector uses the JS reward row;
  both values round to 29 at x1. This difference is documented rather than hidden.
- **Real level>1 reward rows:** the data stores a level-squared EXP coefficient.
  Blade Stakato (794, level 41) x 1.251041046996 = 2103 EXP and Water Giant
  (798, level 45) x 1.28987654321 = 2612 EXP; `soloKill` includes both at
  their own level and against a level-78 killer, so the hot base formula cannot
  silently use raw `rewards.exp`. These real-data expectations live in the fixture
  and the Rust unit tests (`exp_mob_reward_vectors_match_rust`,
  `exp_acquired_base_vectors_match_cold_progression`,
  `exp_solo_kill_rate_vectors_match_rust`); the live smoke covers Gremlin x1 and
  the level-up case only.
- **Level-up threshold:** `ProgressionCap.maximumAllowedExperience` uses the
  threshold *above* the cap level: `experience[levelCap] - 1` (the level-79
  threshold minus one for max level 78). The Rust test therefore validates
  `exp_for_level(cap + 1) - 1` against the vector.
- **NPC sell floor:** pre-cutover `NpcSellRules.npcBuyPrice` delegates to the shared C4
  helper, which returns 0 for non-positive base prices and `max(1, floor(base / 2))` for
  positive prices; the older fixture note claiming JS clamped 0/negative input to 1 was
  stale. `verification/c4/oracle-vectors/shop-sell.json` pins the full price matrix
  (including 0/negative bases) and the `canSell` eligibility table; the legacy
  `prices.npcBuyPrice` fixture here covers positive sellable prices only.
- **Party share rounding:** each member's EXP/SP is rounded independently after
  applying the party bonus and squared-level weight.
- **Effect land rate and levelDepend:** explicit `levelDepend: 0` disables the
  level-difference penalty (base 80 at attacker 40 vs target 50 stays 80%), while
  an omitted value defaults to 1 for paralyze/fear and 2 for every other effect
  (default 2 gives 40% on the same input); a non-finite value falls back to 2.
  Trait resistance is `max(0, 1 - resist/100) * max(0, vulnerability)` and the
  target CON/MEN/WIT base-stat multiplier is applied before the [1, 99] clamp;
  a zero resist modifier is full immunity. These C4 rules are pinned by unit
  tests in `l2-c4-rules-core` and `l2-cold-world-core` (the fixture generator is
  pinned to an older pre-cutover reference and does not emit this family yet).
- **Data parity for skills:** Mana Regeneration (1047) consumes Spirit Ore 3031 at
  7/9/12/15 by level (<https://l2hub.info/c4/skills/1047-mana-regeneration>);
  Arcane Chaos (1338) shares the C4 multi_debuff stack slot with the Vortex skills
  1339-1343 (<https://l2hub.info/c4/skills/1338-arcane-chaos>).
- **Overhit EXP ordering (JS parity):** gap-adjusted EXP -> `OverhitReward.resolveContext`
  bonus `round(gapExp * min(0.25, overhitDamage / targetMaxHp))` -> solo share
  `Math.round` -> rate/expMul rounding. SystemMessage/ConsoleText 361 is emitted only
  when the bonus is positive, and SP is never affected by overhit.
- **Quest reward ordering (JS parity):** `QuestStep.apply` scales
  `exp = round(stepExp * questExpRate * expMul)` and `sp = round(stepSp * questSpRate)`
  (max 0), where `questExpRate = preset * (questExpRate ?? questRewardRate)` and
  `questSpRate = preset * (questSpRate ?? questRewardRate)`. Quest Adena (item 57)
  scales independently as `floor(authoredAdena * questAdenaRate)` where
  `questAdenaRate = preset * (questAdenaRate ?? questRewardRate)`; quest items and
  objectives keep their authored counts. Raw stage-gives item-57 entries are an
  exception: Q370 Deliver gives 3600 Adena verbatim (not rate-scaled), matching
  pre-cutover JS `QuestStep.apply` and Lisvus. A blank INI quest rate is treated
  as absent by the native parser (fallback questRewardRate), while JS
  `numberOr('')` falls back to 1. The DB transaction then applies the effective
  max-level/content cap.
- **Death EXP loss (frozen pre-v2.1 C4 brackets parity fixture):** This section describes the frozen pre-v2.1 parity fixture and runtime, which keep the 10/7/4 brackets for runtime parity. The v2.1 canonical death/party models live in the oracle vectors, rule-registry and C4Spec/Proofs (DeathPenalty.lean, Party.lean) and remain a clean-core runtime follow-up; they do not use this bracket formula. `loss = Math.round(levelInterval * (bps / 100) / 100)`
  with `levelInterval = table[level] - table[level - 1]` (or
  `table[maxLevel - 1] - table[maxLevel - 2]` at/above `maxLevel`). The Rust
  `death_experience_loss` delegates to the verified shared
  `l2_c4_rules_core::death_exp_loss` (`floor((2 * interval * bps + 10000) / 20000)`,
  the exact-integer form of the same operation order) and keeps the 10/7/4 brackets;
  `exp.deathLoss` pins levels 1/4/5/10/15/19/20/25/39/40/50/76/78, quarter variants,
  and `maxLevel` 15/50 clamps.
- **Karma and PK drop (JS parity):** karma wash is `floor(|exp| / 260)` capped by held
  karma; PK-kill karma is `min(10000, 240 * max(1, floor(pk/2)) * max(1, floor(actorLv/victimLv)))`
  (the `l2_cold_world_core::karma::pk_kill_karma` wrapper delegates to the shared
  `l2_c4_rules_core::pvp::pk_kill_karma` formula). PK drop uses the global
  `General.pkDeathDropChance` roll (default 0.7) followed by per-item chances (bag 0.5,
  worn weapon 0.1, other worn 0.4), at most 10 drops, with Adena/5575, starter/hero items,
  beginner shots and quest/shadow/hero kinds excluded.

## 3. Vector families and consumers

| Family | Cases | Rust consumer test | Status |
| --- | --- | --- | --- |
| `exp.gapFactor` + `exp.mobRewards` | 11 + 49 | `exp_mob_reward_vectors_match_rust` -> `l2_cold_world_core::rewards::mob_experience_rewards` | Consumed |
| `exp.acquiredExp` (`level^2 * reward`) | 9 | `exp_acquired_base_vectors_match_cold_progression` -> `progression_for_fight` over a synthetic `StaticWorldData` | Consumed |
| `exp.table` + `exp.progressionCap.configs/levelForExperience` | 78 + 13 + 2 | `exp_table_and_level_boundary_vectors_match_rust` -> `ExperienceTable::exp_for_level`, `maxAllowed = threshold above cap - 1`, boundary checks | Consumed |
| `exp.party.cutoff` | 10 | `exp_party_cutoff_vectors_match_rust` -> `l2_party_core::{comp_shares_experience, valid_member_indexes}` (`l2_bot_party_core::party_rules::comp_shares_experience` delegates to it) | Consumed (cutoff boolean + valid indexes) |
| `exp.soloKill` (rate-adjusted solo kill) | 11 | `exp_solo_kill_rate_vectors_match_rust` -> `l2_cold_world_core::rewards::solo_kill_experience` | Consumed |
| `exp.progressionCap.applyAward` / `clampLevel` | 9 + 8 | `exp_progression_cap_vectors_match_rust` -> `l2_progression_verified` (effective cap, max allowed, clamp level, apply award, level lookup) | Consumed |
| `exp.party.bonus` / `exp.party.shares` | 9 + 5 | `exp_party_bonus_and_shares_vectors_match_rust` -> `l2_party_core::{party_bonus, shares_for_levels}` (runtime party EXP/SP split calls `kill_base_rewards` -> `shares_for_levels` -> `scale_kill_reward`, with the overhit bonus and per-member karma wash from the shared progression helpers) | Consumed |
| `exp.overhit` (overhit bonus + rates) | 11 | `exp_overhit_vectors_match_rust` -> `kill_base_rewards`, `scale_kill_reward`, `resolve_overhit` | Consumed |
| `exp.questReward.profiles` / `exp.questReward.cases` | 8 + 7 | `exp_quest_reward_vectors_match_rust` -> `quest_rates`, `quest_reward_experience` | Consumed |
| `exp.deathLoss` (C4 bracket loss over the level interval) | 26 | `exp_death_loss_vectors_match_rust` -> `l2_cold_world_core::death::{death_level_interval, death_experience_loss}` | Consumed |
| `karma.wash` / `karma.lost` / `karma.pkKill` | 10 + 6 + 11 | `karma_vectors_match_rust` -> `l2_cold_world_core::karma` | Consumed |
| `pkDrop.itemChance` / `eligibility` / `plan` | 4 + 10 + 8 | `pk_drop_vectors_match_rust` -> `l2_cold_world_core::pk_drop` | Consumed |
| `combat.attackTimes` (melee/bow/skill hit time) | 7 + 8 + 7 | Both `l2_hot_combat_core` and `l2_cold_world_core::hit_rules` in `combat_attack_time_vectors_match_rust` | Consumed |
| `combat.hitChance` / `rollCritical` | 45 + 13 | `l2_hot_combat_core::{hit_chance, roll_critical}` in `combat_hit_and_crit_vectors_match_rust` | Consumed |
| `combat.meleeDamage` / `blowDamage` / `magicDamage` | 10 + 5 + 6 | hot and cold implementations in `combat_damage_and_support_vectors_match_rust` | Consumed |
| `combat.deathLinkPower` / `fatalPower` / `drainHeal` / `healAmount` / `lethalStrikeChance` / `shieldBlockRate` / `shieldChances` | 6 + 5 + 5 + 6 + 8 + 16 + 16 | same test (hot/cold as applicable) | Consumed |
| `caps.*` (clamps, death EXP bps, weight penalty, servitor penalty, henna, raid curse, enchant chance) | 107 | `caps_and_c4_rule_vectors_match_rust` -> `l2_c4_rules_core` | Consumed |
| `drops.*` (group rate, base chance, selection weight, expected amount) | 51 | `drop_rate_vectors_match_rust` -> `l2_cold_world_core::rates` | Consumed |
| `prices.npcBuyPrice` | 15 | `price_vectors_match_rust` -> `l2_c4_rules_core::npc_buy_price` | Consumed |
| `professions.secondProf` / `thirdClassParent` | 49 | `profession_vectors_match_rust` -> `l2_bot_ops_core::bot_roles` | Consumed |

`exp.soloKill` and `exp.progressionCap` are consumed by the Rust tests against the
helpers that landed with the kill EXP fix (pmbstyle/L2Solo#419); `exp.party.cutoff`,
`exp.party.bonus` (9 values) and `exp.party.shares` (5 cases) are consumed by
`c4_parity_vectors.rs` through `l2-party-core` (`comp_shares_experience`,
`valid_member_indexes`, `party_bonus`, `shares_for_levels`), which is also the pure
core called by the native party runtime (`party_rewards.rs`). Party kills share the
`kill_base_rewards`/`scale_kill_reward` path and the overhit/karma helpers
(`take_overhit_input`, `apply_karma_wash_after_exp_gain`) consumed by the
`exp.overhit`/`karma.*` vectors and the solo pipeline; `SystemMessage 361` is sent
once to the killer when the overhit bonus is eligible. The real-data Stakato
expectations (794 L41 ->
2103/137, L78 killer -> 6/0; 798 L45 -> 2612/181, L78 -> 16/1) are pinned by the
fixture and the Rust unit tests, not by the live smoke; the smoke covers Gremlin x1
and level-up (2/79/2).

## 4. Adding vectors

1. Extend `scripts/testing/generate-c4-parity-vectors.js` to call the reference
   function (never a Rust implementation) and add the case to the appropriate
   section.
2. Regenerate: `node scripts/testing/generate-c4-parity-vectors.js`.
3. Add or extend the consumer in `crates/l2-server/tests/c4_parity_vectors.rs` and
   run `cargo test -p l2-server --test c4_parity_vectors`.
4. If a value intentionally changes, update the generator and fixture together and
   explain the reference or rounding change in the PR/commit body.

## 5. C4 reference vectors (rules, enchant, death EXP, economy)

The second fixture `crates/l2-server/tests/fixtures/c4_reference_vectors.json` pairs with
`scripts/testing/generate-c4-reference-vectors.js` and the consumer
`crates/l2-server/tests/c4_reference_vectors.rs`. Unlike `c4_parity_vectors.json`, its
expected values are **not** produced by executing the pre-cutover JS modules: they encode
public Chronicle 4 reference behavior and canonical C4 rules/data
(<https://l2hub.info/c4/>). The base-stat tables are embedded canonical C4 reference data
(cross-checked against the reference for all 594 entries; not an independently derived
table), while the other families are computed by independent rule functions in the
generator. This gives a reference layer independent of the JS reference modules and of the
Rust implementation under test. The generator needs only Node.js built-ins and the
committed C4 experience table `data/Templates/Experience/experience.json`; it does not use
git history or `node_modules`, and its output is deterministic integers.

```bash
node scripts/testing/generate-c4-reference-vectors.js   # regenerate fixture
cargo test -p l2-server --test c4_reference_vectors      # consume vectors
```

| Family | Cases | Rust consumer | Notes |
| --- | --- | --- | --- |
| `baseStatBonus` | 626 | `l2_c4_rules_core::base_stat_bonus_pct` | Full 6 × 99 canonical C4 base-stat bonus tables (STR/DEX/CON/INT/WIT/MEN) + clamp edges (0 / negative / 100 / 250) + unknown stat kinds (0). The tables are embedded canonical C4 reference data cross-checked against the reference for all 594 entries (not independently derived); the cases are derived from those tables. |
| `enchantScaling` | 302 | `weapon_enchant_patk_bonus`, `weapon_enchant_matk_bonus`, `armor_enchant_def_bonus`, `default_weapon_enchant_chance_pct` | C4 enchant rules: +1..+3 linear, weapon over-enchant above +3 counts double per step (with the per-grade per-step table and 1H/2H/bow classes), armor over-enchant above +3 gives +3 each, fighter 66% / mage 40%. |
| `deathExp` | 156 | `death_exp_loss_bps` + `death_exp_loss` | All 78 levels × {normal, clan-war/festival quarter}: bracket bps `1000` (L1–19) / `700` (L20–39) / `400` (L40+), quartered as `floor(base/4)` → `250/175/100`; `interval = table[level] - table[level-1]` (clamped to `table[77]-table[76]` at max level 78); `loss = Math.round(interval * bps / 10000)`, with exact .5 ties rounding up. 8 of the 156 cases are exact ties (e.g. level-2 interval 295 at 10% → 30); the Lean theorem `death_exp_loss_spec` pins the exact value `loss = (interval*2*bps + 10000) / 20000`, so a half-down tie result (29) is excluded. Verified 156/156 parity with the latest pre-cutover `DeathExperience` (which delegates to `C4RulesNative.deathExpLossBps`) and with the exact round-half-up integer formula. **The older `559c85a0b` linear `6.5 - 0.07 * level` taper is superseded by these C4 brackets** (issue TON14/L2Solo#147); `l2-c4-rules-verified::death_exp_loss_bps` is the canonical helper. |
| `weightPenalty` | 22 | `weight_penalty_grade`, `weight_penalty_run_spd_pct`, `weight_penalty_regen_pct`, `weight_penalty_blocks_combat`, `weight_penalty_blocks_move` | Frozen runtime parity fixture: boundaries (<50% / ≥50% / ≥66.67% / ≥80% / ≥100%), run speed 100/100/50/50/0%, regen 100/50/50/10/10%, combat blocked from grade 3, movement from grade 4. The canonical four-build cross-check model (inclusive 50/66.6 exact/80/100, speed 100/100/50/50/0, HP/MP regen 100/50/50/50/10, no grade combat mute, Lv4 via speed 0) lives in `C4Spec.Stats` / `verification/c4`; frozen blocking vectors and `C4Refinement.WeightPenalty` stay on the parity model with an explicit ceiling (DEC-23, D-11). |
| `economy` | 71 | `l2_economy_verified::{transfer_adena, split_stack, merge_stacks, warehouse_deposit_fee, warehouse_deposit, warehouse_withdraw, apply_enchant, siege_mass_teleporter_delay_ms}` | C4 Adena/stack cap 2,147,483,647; warehouse deposit fee 30 Adena per line; atomic deposit/withdraw conservation and overflow rejection; enchant safe zone +3 / blessed / break-to-zero transitions with hard limit 32,767; siege mass gatekeeper delay 30 s / 8 min. |

D2a drop/spoil/economy/inventory oracle vectors now live under `verification/c4/oracle-vectors/`
(`drops-deep-blue.json`, `drops-roll.json`, `spoil.json`, `economy-adena-stack.json`,
`warehouse.json`, `inventory-capacity.json`, `warehouse-capacity.json`, `shop-sell.json`), generated by
`verification/c4/gen-oracle-vectors.mjs`. The drops-deep-blue, drops-roll, spoil,
inventory-capacity and shop-sell vectors are cross-checked in the generator against the real
pre-cutover JS modules (`ProgressionRates.js`, `InventoryLimits.js`, `NpcSellRules.js`); the capacity and
ExStorage components of `warehouse-capacity.json` are cross-checked against `PersonalWarehouseLimits.js`,
`InventoryLimits.js` and `PrivateStoreLimits.js`, while its 13 deposit/withdraw admission vectors use
`reference_formula` provenance from the proved `C4Spec/Warehouse.lean` model and are not JS-replayed.
`economy-adena-stack.json` and `warehouse.json` use `reference_formula` provenance only
(Adena/stack/warehouse fee/conservation arithmetic is proved in `l2-economy-lean`, not JS-replayed).
`warehouse-capacity.json` records the D2-4 policy decision: native defaults to the C4 race base 100/120
+ 6 per Expand Storage (1371) level (max 148/168), while the pre-cutover JS player path defaulted to the flat
configured 300 (recorded in a divergence vector and honored only as an explicit 1..=1000 `playerWarehouseSlots`
legacy override). Its admission vectors distinguish zero-new-slot merges (always admitted) from new rows
(`occupied + newSlots <= capacity`). The D2
data-invariant audit vectors live in `verification/c4/oracle-vectors/item-data-invariants.json`
(16 data-census and parsed-recipe vectors for `item.data_reference_integrity` and
`craft.recipe_data`) and are gated by
`verification/c4/data-audit/check_item_inventory_integrity.mjs --check` against
`verification/c4/data-audit/d2-baseline.json`; they audit repository data and pre-cutover
lookup semantics rather than runtime formulas and are not consumed by the Rust crate tests.
The D2 coverage completion adds nine oracle vector files under `verification/c4/oracle-vectors/`: `inventory-rules.json` (35), `item-rules.json` (73), `shop-rules.json` (35), `warehouse-eligibility.json` (30), `trade-settlement.json` (45), `craft.json` (74), `enchant-rules.json` (179), `store.json` (145) and `drop-instances.json` (15). They cover the remaining D2 discovery areas A-I (slots/weight/pickup, item flags/bounds/drop guards/pet locks, shop price resolution/buy guards, warehouse eligibility, trade eligibility/escrow/conservation, craft level/limits/station, enchant target/chance/safe/outcome/crystal, private-store limits/settlement, scatter instances) and are cross-checked in the generator against real `PickupCapacity`, `Item`, `WarehouseItemRules`, `NpcShopPriceScale`, `C4EnchantScrolls`/`C4EnchantRules`, `CommonCraftSkills`, `CraftMaterials`, `StationRecipe` and `PrivateStoreLimits`; the remaining families pin reference formulas from `C4Spec` and the pre-cutover JS/C4 rules. Mixed-resource rules remain open under issues 337-340 and 347; D2-11 (canonical item/shop numeric audit) and D2-12 (bot-vs-player trade policy deltas) are residual policies. The strict vs permissive stackable defaults are documented: BackgroundDropResolver item snapshots at the cited commit use etc.stackable === true (strict, missing -> non-stackable), while the native permissive fallback treats missing/unknown as stackable. Issues 359 (D2-11 canonical item/shop numeric audit) and 360 (D2-12 player-trade policy deltas) track the residual policies.

The D1+D8 coverage-completion and review-fix pass adds model/vector families under `verification/c4/oracle-vectors/` for the 35-rule D1 proposal set and D8 cross-cutting areas: `progression-level-up.json`, `exp-kill-eligibility.json`, `exp-mul-application.json`, `sp-give-sp.json`, `party-scope.json`, `npc-death-drop.json`, `quest-state.json`, `quest-kill-credit.json`, `quest-beginner-policy.json`, `quest-clan-sp.json`, `pet-rewards.json`, `pet-death-loss.json`, `event-festival.json`, `f64-rounding-semantics.json`, `rng-roll-semantics.json` and `c4-table-schema.json`, plus `verification/c4/reference-divergences.json`/`table-schema-inventory.json` and 8 new `C4Spec` modules (238 new theorems; 1,279 total C4Spec audits). The review-fix follow-up makes the NPC-killer plan vectors non-vacuous (killerKind=npc/level and explicit rolls), pins Festival tag counted/respawn before eligibility, models signed SP delta and the per-quest trial-weapon mapping, and adds the D8 catalog check to CI. Runtime gaps are recorded as open/partial with issues 341 (Scroll of SP giveSp), 342 (C4 NPC-killer drop branch), 322 (pet/servitor pipeline), 327/292/298 (quest breadth, partyKillCredit, clan SP), 333 (Seven Signs festival override) and 332 (PvP kill credit); the legacy fixtures below remain runtime regression consumers.

The D3 coverage pass extends the verification/c4 reference closure with 11 new vector files under `verification/c4/oracle-vectors/` (stats-base, hit-land, damage-formulas, requirements, skillreq, skill-restore, skill-targets-summon, effects, regen, weight-penalty, sa-sets-enchant; 1,867 vectors) and adds 19 `shot.cost_modifiers` vectors to `shots.json`, for 102 files / 7,184 vectors on the combined stack at that pass (2,203 D3 vectors; D3 contributes 1,886 vectors across 60 rules and 11 new files; current totals are 102 files / 7,301 vectors per `verification/c4/README.md`). These are independent reference-model vectors (C4/Lisvus/pre-cutover JS formulas and public repo data) with citation/hash closure; they do not replace or re-baseline the legacy QA fixtures above (`c4_parity_vectors.json`, `c4_reference_vectors.json`), which remain runtime regression consumers for the implemented paths. The coverage hardening pass adds 4 vectors to `clan-war.json` for `alliance.identity_and_relations` (5 total: display fields, empty control, direct/alliance castle-owner lookup, different-alliance allowed) and 5 to `quest-runtime-state.json` for `quest.abort_cleanup` (8 total: missing quest, empty receipts, non-empty receipt filtering, fallback family, nonzero-counter fallback), for 102 files / 7,184 vectors; it also corrects the jsRef/nativeRef symbol mapping (all 2,536 jsRef claims resolve; 0 absent), adds the `l2solo-js-pledge-helpers` citation and ClanService/PledgeHelpers/response-index/ClanWarRules provenance for alliance display/refusal, adds `provenScope` to the 14 proven rules and the audited progression theorem claims, and pins a nonzero-counter fallback abort vector. Parked/unmerged runtime slices (heal/item skills, shield, effects, NPC active skills, pet/cubic, cast-break) are tracked as open/partial gaps under issues 330/331/329/293/343/344/345/346/361 in `verification/c4/gap-report.md` and `coverage-matrix.json`; adding vectors for a rule does not imply the hot runtime implements it.

All families are consumed by `c4_reference_vectors.rs`, which runs in PR CI as part of
`cargo test --workspace --locked`. The deterministic integer rules are additionally
machine-proven in Lean 4 (`crates/l2-c4-rules-lean`, `crates/l2-economy-lean`; see
`verification/COVERAGE.md` §6–§7): the proven tables cover the functions listed there as
proven; the economy composition theorem `deposit_then_withdraw_spec` is about a
Lean-defined helper built from the verified deposit/withdraw functions (not a Rust export).
The `death_exp_loss` helper (`l2-c4-rules-verified`) implements the interval/rounding model
so runtime death-penalty code can call the same proven helper as the vectors.
