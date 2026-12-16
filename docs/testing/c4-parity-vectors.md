# C4 Parity Vectors

The file `crates/l2-server/tests/fixtures/c4_parity_vectors.json` stores expected
formula values generated from the project's pre-cutover JS reference and from
public C4 reference rules. The Rust integration test
`crates/l2-server/tests/c4_parity_vectors.rs` calls production functions and
compares their output with those vectors. It never recomputes an expected value
using the Rust implementation under test.

C4 reference behavior means the public C4 client/world behavior and the public C4
database references at <https://l2hub.info/c4/>.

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
  `Formulas.js`, `NpcSellRules.js`, and the reference data tables
  (`experience.json`, `class-vitals.json`, `c4_mobius_monsters.json`).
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
  stub requires; only the self-contained price helper is called.
- The `caps` section encodes public C4 reference caps/brackets (hard stat caps,
  death EXP brackets, weight-penalty thresholds, servitor EXP penalties, henna
  slots/fee, raid-curse level gap, base enchant chances). These expected values are
  C4 rules, not Rust outputs.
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
- **NPC sell floor:** the JS helper clamps 0/negative input to 1 while the Rust
  helper returns 0 for non-positive prices. The vectors cover positive sellable
  item prices only; that unsellable-input edge is intentionally excluded.
- **Party share rounding:** each member's EXP/SP is rounded independently after
  applying the party bonus and squared-level weight.

## 3. Vector families and consumers

| Family | Cases | Rust consumer test | Status |
| --- | --- | --- | --- |
| `exp.gapFactor` + `exp.mobRewards` | 11 + 49 | `exp_mob_reward_vectors_match_rust` -> `l2_cold_world_core::rewards::mob_experience_rewards` | Consumed |
| `exp.acquiredExp` (`level^2 * reward`) | 9 | `exp_acquired_base_vectors_match_cold_progression` -> `progression_for_fight` over a synthetic `StaticWorldData` | Consumed |
| `exp.table` + `exp.progressionCap.configs/levelForExperience` | 78 + 13 + 2 | `exp_table_and_level_boundary_vectors_match_rust` -> `ExperienceTable::exp_for_level`, `maxAllowed = threshold above cap - 1`, boundary checks | Consumed |
| `exp.party.cutoff` | 10 | `exp_party_cutoff_vectors_match_rust` -> `l2_bot_party_core::party_rules::comp_shares_experience` | Consumed (cutoff boolean) |
| `exp.soloKill` (rate-adjusted solo kill) | 11 | `exp_solo_kill_rate_vectors_match_rust` -> `l2_cold_world_core::rewards::solo_kill_experience` | Consumed |
| `exp.progressionCap.applyAward` / `clampLevel` | 9 + 8 | `exp_progression_cap_vectors_match_rust` -> `l2_progression_verified` (effective cap, max allowed, clamp level, apply award, level lookup) | Consumed |
| `exp.party.bonus` / `exp.party.shares` | 9 + 5 | no public Rust party-share helper yet | Stored; unconsumed |
| `combat.attackTimes` (melee/bow/skill hit time) | 7 + 8 + 7 | Both `l2_hot_combat_core` and `l2_cold_world_core::hit_rules` in `combat_attack_time_vectors_match_rust` | Consumed |
| `combat.hitChance` / `rollCritical` | 45 + 13 | `l2_hot_combat_core::{hit_chance, roll_critical}` in `combat_hit_and_crit_vectors_match_rust` | Consumed |
| `combat.meleeDamage` / `blowDamage` / `magicDamage` | 10 + 5 + 6 | hot and cold implementations in `combat_damage_and_support_vectors_match_rust` | Consumed |
| `combat.deathLinkPower` / `fatalPower` / `drainHeal` / `healAmount` / `lethalStrikeChance` / `shieldBlockRate` / `shieldChances` | 6 + 5 + 5 + 6 + 8 + 16 + 16 | same test (hot/cold as applicable) | Consumed |
| `caps.*` (clamps, death EXP bps, weight penalty, servitor penalty, henna, raid curse, enchant chance) | 107 | `caps_and_c4_rule_vectors_match_rust` -> `l2_c4_rules_core` | Consumed |
| `drops.*` (group rate, base chance, selection weight, expected amount) | 51 | `drop_rate_vectors_match_rust` -> `l2_cold_world_core::rates` | Consumed |
| `prices.npcBuyPrice` | 15 | `price_vectors_match_rust` -> `l2_c4_rules_core::npc_buy_price` | Consumed |
| `professions.secondProf` / `thirdClassParent` | 49 | `profession_vectors_match_rust` -> `l2_bot_ops_core::bot_roles` | Consumed |

`exp.soloKill` and `exp.progressionCap` are consumed by the Rust tests against the
helpers that landed with the kill EXP fix (pmbstyle/L2Solo#419); `exp.party.cutoff`
is consumed via `comp_shares_experience`. `exp.party.bonus` (9 values) and
`exp.party.shares` (5 cases) are stored **but unconsumed** until a public Rust
party-share helper exists. The real-data Stakato expectations (794 L41 ->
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
