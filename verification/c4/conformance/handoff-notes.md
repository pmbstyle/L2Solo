# Lead notes — C4 conformance baseline snapshot

> Baseline: post-PR #473 develop `e19297e4f` (PR #473 reference arbitration merged; PR #474 conformance bridge merged as `e1864eb95`). Mapping/report/handoff regenerated on this baseline. Public-safe summary only; authoritative reference decisions live in `verification/c4/reference-arbitration.md`, rule-registry/divergences and the DEC register.

## Model correction status (lead decisions 2026-12-17) — pending model correction must not be treated as final

`model-corrections.json` is the machine-readable status list consumed by mapping/report/handoff. Summary:

| ID | Rules | Status | Note |
| --- | --- | --- | --- |
| D-01 | death.exp_loss_brackets, death.quarter_penalty, death.level_interval_rounding (+ related death context/drop rows) | **pending model correction — do not treat current model as final** | Death penalty loss model is being replaced (linear-taper family); current 10/7/4 bps model, proofs and death oracle vectors are provisional. D-06 keeps Lucky protection level<=4. |
| D-02 | clan_war.declaration_requirements | no model change (reference wording) | level>=3 and >=15 members; target threshold waiver; max 30 outgoing wars. |
| D-03 | clan_war.period_and_cooldown | open / no model change | 24h timeout accepted; 5-day client-string restriction stays open. |
| D-04 | clan_hall.auction_and_rent | no model change / rent open | auction taxes/lockout accepted; rent/upkeep schedule open. |
| D-05 | manor.order_and_trade | no model change | treasury/commission/10% direction accepted; policy differences recorded. |
| D-06 | death.lucky_protection | no model change | Lucky protection level<=4. |
| D-07 | exp.exp_mul_application | parity follow-up / wording check | EXP-rate applies to EXP and SP; L2Solo EXP-only is a runtime parity divergence. |
| D-08 | exp.party_bonus_table, exp.party_valid_cutoff, exp.party_shares, party.reward_scope, party.group_scope | **pending model correction — do not treat current model as final** | Party reward model under correction: 9-member bonus table ending 1.72, range 1500 (3D strict), no marginal/sqLevel cutoff, >=20-level exclusion, level^2 shares; share truncation/remainder rounding open. (Coordination shorthand sometimes refers to party as D-07; the decision table lists party as D-08 and exp_mul as D-07 — both are flagged here.) |
| D-09 | exp.overhit_bonus | verify consistency | Formula family accepted; rounding/order open. |
| D-10 | exp.strong_type_reward, npc.strong_type_max_hp | no change / open limitation | current public/emulator-backed Strong Type model retained; internal scan inconclusive. |
| D-11 | pet.death_loss, pet.owner_share, manor.sow_chance, sa.weapon_procs, clan_hall.auction_and_rent, shop.castle_tax, drop.amount_roll, warehouse.deposit_fee, quest Q215/Q216/Q402-SP | open (no silent resolution) | leave explicitly open; Goal 5 follow-up issues/DEC; conformance marks untested/needs-evidence. |

## Conformance baseline notes

- Terminology: mapping `handoffPriority` (P0/P1/P2/none) applies only to unexecuted rules (uncovered/runtime-path); mismatch findings are triaged in handoff section 1.1 and the triage priority labels above are separate from the P0/P1/P2 counts in the report snapshot.

- Baseline snapshot regenerated after PR #473 merged (post-#473 develop `e19297e4f`). After the model-correction PR (v2.1), rebase, re-run `node verification/c4/conformance/run-conformance.mjs --write`, and reclassify D-01/D-08 rules (death/party) and any vector changes.
- **Post-#473 refresh (round 2):** reference arbitration changed divergence entries/classification vocabulary (e.g. `rates.progression_profile#3` now `documented_exception`; `pet.death_loss`/`pet.owner_share`/`event.seven_signs_festival_kill` now carry `runtime_gap`/`unresolved_authority`; death/party gaps now `partial` pending model correction). The classifier treats `reference_divergence`/`implementation_gap`/`runtime_gap` as documented gaps, so the class split stays vector-executable 175 / known-divergence 39 / uncovered 38 / runtime-path 31 / data-only 17 / model-only 16; handoff P0/P1/P2 = 18/48/3. Adapter results and the 43 mismatch vectors / 11 rules (4 documented + 7 new findings) are unchanged because PR #473 did not change oracle vectors. PR #473 marks `death.exp_loss_brackets`, `death.quarter_penalty`, `exp.party_bonus_table`, `exp.party_valid_cutoff`, `exp.party_shares`, `party.reward_scope` pending in gapNotes; the family-level pending list remains the 12 rules in `model-corrections.json`.
- Existing Rust coverage: 38 `c4_*` tests cover 66 rules (fixture corpora for most; only 7 oracle files / 494 oracle vectors (508 file-level) across 14 rules execute oracle vectors at vector level). The new adapter harness adds rule-level execution over committed oracle vectors; unsupported vectors are explicit per-rule limitations, not silent skips.
- Harness precision note: `serde_json` `float_roundtrip` is required for exact high-precision vector parsing (e.g. `4503599627370495.5`, `0.9999999999999999`); without it 3 D8 vectors would falsely fail (harness artifact, not a Rust mismatch).
- Mismatch triage: documented divergences (confirm, not new) — `karma.exp_wash#2`, `rates.progression_profile#3`, `rates.preset_normalization#1`, `aggro.detection#1`; new conformance findings and issue references are listed in `divergence-crosswalk.json` + conformance report/handoff.
- `death`/`party` mismatches and handoff entries are provisional pending model correction (D-01/D-08); do not use them to drive clean-core runtime fixes until the model-correction PR lands.
- Pure-core coverage gaps (not runtime bugs): `party.distribution_mode` negative clamp is applied in the l2-server caller (party.rs:804/915) rather than `l2-party-core`; `skill.lethal_strike` pure core models HP only (CP application runtime/oracle, plus documented `skill.lethal_strike#1` hot implementation gap); several D3/D4/D6/D7 rules' pure helpers live only in private l2-server modules or are not exposed by pure-core crates (see handoff section 4).
- Clean-core priority: (a) resolve new conformance findings with Goal 5; (b) move/expose pure helpers currently private in l2-server to pure crates to make the remaining adapter backlog executable; (c) runtime-path rules need an isolated headless/temp-DB harness (reuse integration_e2e spawn pattern) — deferred with reasons in handoff.

## New conformance findings filed as public issues (TON14/L2Solo)

- TON14/L2Solo#365 — zone.town_peace_containment: 14 peace-name vectors over-specify the selected zone on overlapping peace polygons (expected sampled zone vs runtime first-match). Not covered by zone.town_peace_containment#1. Triage priority P1 (new finding; mapping handoffPriority applies only to unexecuted rules) / Goal 5 reference decision.
- TON14/L2Solo#366 — effect.impairment_gates: reference vectors vs runtime physical/magic-mute split (intentional per TON14/L2Solo#193) and missing slowed flag; not recorded in reference-divergences (only #1 canMove wording). Triage P1 (new finding; separate from mapping handoffPriority) / record divergence or align model/vector intent.
- TON14/L2Solo#367 — effect.stack_displacement: no-family level-0 fallback and multi-same-key generalization differ between runtime, C4Spec model and vectors (multi-same-key input synthetic/unreachable); no reference-divergences entry. Triage P2 (new finding; separate from mapping handoffPriority) / record limit or align model.
- TON14/L2Solo#368 — siege castle census: vectors hardcode 9/81/36/38/7 while pure catalog instances are 8/80/35/37 (GUARD_SKILLS 82 rows / 37 NPCs / 4 unique skill ids); no divergence entry. Triage P1 (new finding; separate from mapping handoffPriority) data-census.
- TON14/L2Solo#369 — quest.declarative_exchange_convert convert-all: pure on_event uses held count as amount (to = held*factor) instead of configured amount (amount*factor); 2 vectors; no divergence entry. Triage P1 (new finding; separate from mapping handoffPriority) / clean-core quest-core fix.
- TON14/L2Solo#370 — quest.recipe_field_contract capacity-messages: vector expected reference category labels vs runtime full player-facing messages; low-severity vector-spec mismatch. Triage P2 (new finding; separate from mapping handoffPriority).

- TON14/L2Solo#371 — quest.declarative_cashout_bonus: all 10 cashout vectors mismatch on state fields (cashouts increments per paid sale vs finish-only; cashout nextCond not represented in StageDef; finish returns Created vs completed for non-repeatable; bonusEligible unreturned); adena/takes/held match; no reference-divergences entry. Triage P1 (new finding; separate from mapping handoffPriority) / clean-core quest-core parity.

Documented divergences confirmed (not new): karma.exp_wash#2, rates.progression_profile#3, rates.preset_normalization#1, aggro.detection#1.
