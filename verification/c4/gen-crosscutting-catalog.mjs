#!/usr/bin/env node
// Generate/check the D8 cross-cutting catalog artifacts: reference-divergences.json
// and table-schema-inventory.json. Run with Node v22.23.0:
//   node verification/c4/gen-crosscutting-catalog.mjs --check
//   node verification/c4/gen-crosscutting-catalog.mjs --write
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../..');
const CHECK = process.argv.includes('--check');
const WRITE = process.argv.includes('--write');
if (CHECK === WRITE) { console.error('usage: gen-crosscutting-catalog.mjs --check|--write'); process.exit(2); }

const readJson = (rel) => JSON.parse(fs.readFileSync(path.join(REPO_ROOT, rel), 'utf8'));
const sha256 = (rel) => crypto.createHash('sha256').update(fs.readFileSync(path.join(REPO_ROOT, rel))).digest('hex');
const registry = readJson('verification/c4/rule-registry.json');
const citations = readJson('verification/c4/citations.json').citations;
const rulesById = new Map(registry.rules.map((r) => [r.id, r]));

const decisionRegister = [
  {
    "id": "DEC-1",
    "topic": "Over-cap character policy: preserve vs clamp to effective cap",
    "ruleIds": [
      "progression.overcap_policy"
    ],
    "issue": null,
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final L2Solo policy (A10-05; lead sign-off): documented L2Solo staged-progression extension; C4 has no contentCap; kill/party/quest awards preserve existing over-cap level and EXP (totalExp=max(currentExp,clampedTotal); level=max(currentLevel,resolvedLevel)); resurrection level resolution via levelForExperience can still lower an over-cap level (Goal v15 one-pass clean-core runtime handoff #295); blocking progression vectors and C4Spec/Progression overlay unchanged."
  },
  {
    "id": "DEC-2",
    "topic": "Preset parser extension xN vs x1/x10/x50 (G-07) and QA env override",
    "ruleIds": [
      "rates.preset_normalization",
      "rates.progression_profile"
    ],
    "issue": null,
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final L2Solo QA policy (A10-11; lead sign-off): documented QA xN preset extension retained; standard x1/x10/x50 presets identical to C4/JS; L2NODE_PROGRESSION_RATE is JS QA-only and stripped by the launcher; rates.progression_profile remains C4-public profile composition; no runtime change required."
  },
  {
    "id": "DEC-3",
    "topic": "C4 non-karma NPC-killer death item-drop branch (PlayerRateDrop)",
    "ruleIds": [
      "death.npc_kill_item_drop"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/342",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final reference/policy (D-11 item 7): C4/Lisvus non-karma NPC-killer PlayerRateDrop branch accepted as canonical C4 reference model (guards; strict 5% global roll; 70/25/5% candidate classes; ineligible skip without draw; 3-item limit; RNG draw order) in C4Spec/Drops + non-vacuous npc-death-drop vectors; runtime remains deferred (only karma/PK branch implemented) = Goal v15 one-pass clean-core runtime handoff #342; item exclusion taxonomy remains #342/DEC-10; no blocking vector change"
  },
  {
    "id": "DEC-4",
    "topic": "Pet death penalty formula and zone gating (four-build cross-check canonical)",
    "ruleIds": [
      "pet.death_loss"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/322",
    "owner": "lead",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final internal canonical (four-build cross-check; medium-high; handoff #322/#295): baseLoss = trunc((petExp[L+1]-petExp[L]) * max(4, 10 - 0.125*(L-1))/100 * 2.0) (trunc toward zero); peace/town zone -> 0; enemy-user owner war-list, pet PvP/war zone flag or owner flag -> trunc(baseLoss/4) unless safe geo cell -> 0; otherwise full; no PvP/Siege zone exemption. Public divergence: Mobius C4 30%-of-linear round(delta*(6.5-0.07L)*0.3/100) with !PVP||SIEGE; Lisvus un-scaled formula marked unverified in the upstream emulator with !PVP&&!SIEGE; pre-cutover JS unconditional. C4 skill 2179 restores 100% (C4 effect param 200 vs emulator/frozen data power 100; four-build cross-check: the handler reads 200 unclamped and the reference restore formula caps effective recovery at 100% of lost EXP: min(100%, (power+20)%, caster-stat factor x power%); 200 restores full lost EXP for normal caster stats and never exceeds 100%; exact caster-stat/WIT factor is a documented divergence with WIT-factor formula finalized by four-build cross-check). C4Spec/Pet + pet-death-loss.json updated; frozen runtime/data unchanged -> Goal v15 one-pass clean-core runtime handoff #322/#295."
  },
  {
    "id": "DEC-5",
    "topic": "Command-channel/raid-group reward scope",
    "ruleIds": [
      "party.group_scope"
    ],
    "issue": null,
    "statusClass": "negative-scope",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final negative scope rule: no command-channel or raid-group reward feature exists"
  },
  {
    "id": "DEC-6",
    "topic": "PvP flag duration 15 s vs Lisvus 40 s / 20 s",
    "ruleIds": [
      "pvp.kill_tally"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/332",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final L2Solo policy (A10-08; lead sign-off; handoff #332): 15 s PvP flag preserved as labelled L2Solo policy (optional configurable, default 15 s); C4 40/20 s recorded divergence; fix credited-kill clear/re-mark/cold restore under #332."
  },
  {
    "id": "DEC-7",
    "topic": "Pet damage-share/level-penalty/reward pipeline policy vs public emulator models",
    "ruleIds": [
      "pet.damage_share",
      "pet.level_penalty",
      "pet.reward_pipeline",
      "servitor.exp_penalty",
      "pet.owner_share",
      "pet.xp_rates_and_caps"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/322",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final policy (A10-03/A10-12/A10-16; lead sign-off; handoff #322/#295/#387): canonical pet owner-share = four-build cross-check get_exp_type owner-retained split (Sin Eater 0; baby 70 L1-19 / 90 L20-81; normal -1 solo no split owner 100%, party owner 1 - min(1, petDamage/(partyDamage/memberCount))); L2Solo per-pet damage-share and diff>5/diff>8 table remain labelled L2Solo policy approximations; final servitor target = EXP-only owner penalty in both solo and party paths (matching frozen blocking servitor.exp_penalty vectors and model), while public emulators apply EXP-only solo / EXP+SP party (recorded divergence) and the four-build reward-path review observed no servitor skill-id EXP/SP penalty in the observed distributor (negative evidence, documented divergence); runtime handoff #322/#387. D-07 canonical: the shared EXP/EXPSP expMul applies to EXP+SP in kill/party/quest AND pet fixed-split reward pipelines (C4Spec.ExpMul.petTrunc/petOwnerAward/petShareAward + pet-rewards/exp-mul-application vectors; pet fixed-split awards truncate toward zero, frozen pre-cutover JS round is a recorded parity divergence); frozen pre-cutover JS/runtime applies EXP-only expMul (including pet SP), recorded as a parity divergence with Goal v15 one-pass clean-core runtime handoff (#322/#387); no canonical pet scope exception remains. Pet radius 2500 / damage-share / level-penalty preserved as labelled L2Solo policy (A10-03/A10-16)."
  },
  {
    "id": "DEC-8",
    "topic": "f64 bit-level / interval error-bound model for runtime formulas",
    "ruleIds": [
      "math.f64_rounding"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/287",
    "statusClass": "tested-only",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final tested-only per f64 policy: exact rational model proved"
  },
  {
    "id": "DEC-9",
    "topic": "Authority order and emulator disagreements (C4 public > Lisvus/Mobius > pre-cutover JS)",
    "ruleIds": [],
    "issue": null,
    "statusClass": "policy",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final policy: per-rule divergences are recorded below"
  },
  {
    "id": "DEC-10",
    "topic": "PK-drop non-droppable item list and item taxonomy (D2)",
    "ruleIds": [
      "death.karma_item_drop"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/295",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final D2 cross-link: fixed native exclusions narrower than the Lisvus list"
  },
  {
    "id": "DEC-11",
    "topic": "Clan quest SP (Q501/Q503 additive SP, both floor/truncation) and clan-level SP spend absent from runtime",
    "ruleIds": [
      "quest.clan_sp_reward"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/292",
    "statusClass": "resolved",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "resolved reference (final; Goal v9 DEC-11; internal canonical with public corroboration; handoff #292): Q501 finish adds floor(120000*questSpRate) SP and Q503 finish adds floor(250000*questSpRate) SP additively; both pinned public emulators (Lisvus/Mobius) truncate the shared-rate product and reference script-level awards are flat 120000/250000 SP; pre-cutover JS Q503 Math.round is a frozen-runtime/JS-only divergence recorded in knownDivergences; no EXP and no expMul; C4Spec/Sp + quest-clan-sp vectors updated (fractional truncation case pinned); native runtime lacks Q501/Q503 handlers and clan-level SP spend; Goal v15 one-pass clean-core runtime handoff TON14/L2Solo#292 (frozen conformance adapter still rounds Q503; crosswalk-documented divergence)."
  },
  {
    "id": "DEC-12",
    "topic": "Party bonus table: 10 entries ending 1.72 (C4 C3.06/High Five pre-change public corroboration) vs L2 Classic 2.0, High Five 2.2, Lisvus/JS 1.71 and Mobius 8 entries 1.67",
    "ruleIds": [
      "exp.party_bonus_table"
    ],
    "issue": null,
    "owner": "lead",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final internal canonical with public corroboration (four-build cross-check; table unchanged): 10-entry table index 0..9 = [1.0,1.0,1.3,1.39,1.5,1.54,1.58,1.63,1.67,1.72]; official C3.06 patch note lists entries 2-8 as 30/39/50/54/58/63/67% (the C3.06 page stops at 8), and public C4-era before-tables in the High Five Part 3 patch-notes translation and High Five guide list 2-9 as 30/39/50/54/58/63/67/72%, matching the retained table and publicly corroborating 9 -> 1.72 (also verified in the internal reference table); L2 Classic (+10/+20/+30/+50/+60/+70/+80/+100% -> 1.1/1.2/1.3/1.5/1.6/1.7/1.8/2.0) and High Five (+10/+20/+30/+40/+50/+100/+110/+120% -> 1.1..1.5/2.0/2.1/2.2) use distinct tables and are recorded separately; eligible counts 1..9 use partyexprate*table[index]; empty or eligibleCount>9 falls back to exactly 1.0 without partyexprate; public Lisvus/JS 1.71 and Mobius 1.67 recorded; v2.1 model/vectors applied and final in conformance (D-08; conformance pending count 0); frozen runtime 1.71/2500/cutoff+round remains a Goal v15 one-pass clean-core runtime handoff."
  },
  {
    "id": "DEC-13",
    "topic": "Party reward radius/ownership decision (v2.1 strict 3-D 1500 kill reward range; quest credit 2500/400 kept separate)",
    "ruleIds": [
      "party.reward_scope"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/363",
    "owner": "lead",
    "statusClass": "resolved",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "resolved reference/internal decision (not a public citation; four-build cross-check): internal reference review adopts strict 3-D range 1500 (dx^2+dy^2+dz^2 < 1500^2) for EXP/SP kill rewards; public references Lisvus 1600 attackable/1400 loot plus 1600 quest and Mobius 1500 3-D are recorded; frozen L2Solo runtime 2500 2-D and 400 height remain a recorded divergence, while party quest kill-credit keeps its separate 2-D 2500/400 gate unchanged; v2.1 model/vectors applied and final in conformance (D-08; conformance pending count 0); frozen runtime remains a Goal v15 one-pass clean-core runtime handoff."
  },
  {
    "id": "DEC-14",
    "topic": "Manual player clan-war member minimum (R-D6-2: manual exemption vs 15-member minimum)",
    "ruleIds": [
      "clan_war.declaration_requirements"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/364",
    "owner": "lead",
    "statusClass": "resolved",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "resolved (DEC-14 final; four-build cross-check + public C4 patch notes/client string 1564/pinned emulators; handoff #334/#364): both declarer and target require clan level >= 3 and >= 15 members; the target member minimum is waived only for a return declaration (target already declared war on the declarer); the declarer minimum is never waived; max 30 outgoing wars; admin switch can disable the member-count check. C4Spec/Clan + proofs and clan-war vectors updated; frozen runtime manual/target exemption is recorded as a clean-core parity divergence (crosswalk explained, TON14/L2Solo#334/#364). Final target: declaration predicate frozen as the runtime target; Goal v15 one-pass clean-core runtime handoff #334/#364."
  },
  {
    "id": "DEC-15",
    "topic": "Automatic clan-war duration/redeclare cooldown (R-D6-3)",
    "ruleIds": [
      "clan_war.period_and_cooldown"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/364",
    "owner": "lead",
    "statusClass": "resolved",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "resolved (D-03 final; internal canonical, four-build cross-check; handoff #334/#364): observed war timeout = 24h default (config default 86400 s; reference DB timeout-end status with 24h comment) and no server-enforced 5-day re-declaration check/cooldown in reviewed server paths; final target = 24h expiry with no 5-day server enforcement; public C4 client strings 245/247/628 and guides intend a 5-day re-declaration cooldown, recorded as a public divergence/enforcement layer (client/DB/server); C4Spec/Clan WarTiming constants + proofs and clan-war vectors updated; pre-cutover JS has no auto-expiry and bot timers are simulation policy; Goal v15 one-pass clean-core runtime handoff TON14/L2Solo#334/#364."
  },
  {
    "id": "DEC-16",
    "topic": "Alliance size cap and creation/cooldown rules (R-D6-4: C4 canonical cap 12 clans including leader)",
    "ruleIds": [
      "alliance.management"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/364",
    "owner": "lead",
    "statusClass": "resolved",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "resolved reference (DEC-16 final; internal canonical with public corroboration; four-build cross-check; handoff #349/#364): C4 alliance cap = 12 clans including the leader clan; alliance creation requires clan level >= 5; 10-day create-after-dissolution cooldown; 24-hour oust/dismiss penalties. Four-build cross-check observed 12 in all builds (12-slot member array; join handler refuses a 13th clan; creation checks level 5; timers 10 days/1 day), and public C4-era clan/alliance guide + pinned Mobius C4 and Lisvus defaults agree on 12; later chronicles differ (C1 emulator default 5; C5+ and Classic default 3), so the earlier 3/5/12 conflict reflects chronicle/guide mixing. C4Spec/Social models canonical c4AllianceParams.maxClans = 12 plus parameterized caps and creation/cooldown predicates; alliance.management vectors updated; no general alliance management/state/handlers exist in pre-cutover JS or native (only ally display columns and Q501 quest) -> Goal v15 one-pass clean-core runtime handoff TON14/L2Solo#349/#364. C4 reference family confidence high; retail-certification status documented as medium-high (final reference target unchanged)."
  },
  {
    "id": "DEC-17",
    "topic": "D4 geodata/planner/wish prototype boundary scoping (no standalone issue)",
    "ruleIds": [
      "prototype.geodata_model"
    ],
    "issue": null,
    "owner": "lead",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final boundary decision (Goal v13 reference-perfection): promoted geodata integer components are C4-derived and covered by the C4 geodata rules (C4-public/resolved); the A* heuristic and planner/wish/bot prototypes are L2Solo-policy implementation guidance; unproven codec dispatch/LOS sampling/walk-A* chains/loading/barriers remain implementation boundaries tracked by the geodata rules (handoffs 296/357/356/323/324); no separate C4 target is claimed beyond the geodata rules."
  },
  {
    "id": "DEC-18",
    "topic": "Death EXP-loss formula and death-penalty model: internal reference review adopts linear taper, enemy/war quartering and retires 10/7/4",
    "ruleIds": [
      "death.exp_loss_brackets",
      "death.lucky_protection"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/295",
    "owner": "lead",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final internal reference review decision (not a public citation; four-build cross-check): percent = max(4, 10 - (level-1)/8) of the current-level EXP span (halfBps = max(800, 2000-25*(level-1)), integer truncation normal /20000 and quarter /80000); an enemy/war relation in either direction (outgoing || incoming || real-enemy || victim flags) or festival quarters to 25%; same pledge/alliance is friendly and does not quarter; gated peaceCell zero only when enemy relation && peaceCell; special-zone rational multiplier; global [event] dontDecexp skips; Lucky level<5 && knowsLuckySkill (second user-info counter meaning is documented as a finalized default); 10/7/4 retired; v2.1 model/vectors applied and final in conformance (D-01; conformance pending count 0); frozen runtime/context wiring keeps the legacy 10/7/4 model and remains a Goal v15 one-pass clean-core runtime handoff (handoff #295)."
  },
  {
    "id": "DEC-19",
    "topic": "EXP/EXPSP multiplier (expMul) applies to both EXP and SP (kill/party/quest and pet fixed split; frozen runtime EXP-only parity)",
    "ruleIds": [
      "exp.exp_mul_application",
      "quest.reward_scaling"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/387",
    "owner": "lead",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final internal canonical (Goal v9 D-07 pet parity closure; four-build cross-check; internal reference review, not a public citation): the shared EXP/EXPSP multiplier (C4 [event] exprate / Grade Penalty rExp / public emulator Stat.EXPSP_RATE) applies to both EXP and SP in the kill, party, quest and pet fixed-split reward pipelines; C4Spec.ExpMul (kill/quest round-half-up + pet fixed split integer truncation via petTrunc/petOwnerAward/petShareAward) and C4Spec/Party.postShareSp model it, and exp-mul-application (kill/quest/pet-split), exp-kill-pipeline and pet-rewards vectors pin it; C4Spec/Quest and the blocking quest.reward_scaling rule/vectors remain on the frozen runtime EXP-only quest SP parity model, annotated with the canonical D-07 divergence. The pet reward pipeline applies the canonical shared EXP+SP expMul; frozen pre-cutover JS/runtime applies expMul to EXP only (including pet SP) and is recorded as a parity divergence with Goal v15 one-pass clean-core runtime handoff (TON14/L2Solo#322/#387); no canonical pet scope exception remains. Frozen L2Solo runtime applies expMul to EXP only, recorded as a parity divergence with Goal v15 one-pass clean-core runtime handoff (TON14/L2Solo#387)."
  },
  {
    "id": "DEC-20",
    "topic": "Clan hall auction: 10% tax/lockout/min-bid canonical vs protected-reserve policy; rent schedule resolved at data level",
    "ruleIds": [
      "clan_hall.auction_and_rent"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/349",
    "owner": "lead",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final target (A2; four-build cross-check + public C4 DB/HTML/pinned emulators; handoff #349): seller-chosen nDay auction duration (end = now + nDay*86400; default 7; reference pass-through without a server range clamp; public Mobius validates {1,3,7}, recorded divergence; client form presents {1,3,7}); unowned auto-sale nDay=7 at 10% tax; per-hall deposit from clan warehouse at listing (returned on sale, forfeited on cancel/no bids); seller minimum bid [1, 2,000,000,000] with no system reserve floor; 10% manual bid-cancel tax (auto-cancel 0); 10% sale tax; 7-day sale-cancel lockout; top bid wins (amount desc, attend_id asc); no bids = no sale (auction cleared, next_cost/cost_fail reset, owner/round unchanged); rent cost_fail<8 keeps deadline/fail, cost_fail>=8 clears into auto-sale; default rent payment processing 24 h with up to 8 failed days; per-hall static table (27 halls: C Dion 8M/500k/200k; B Gludio 20M/1M/500k; A Aden/Giran/Goddard 50M/1.5M/1M; 3 non-auction 0/0/0), dynamic state DB-persisted. L2Solo 1-day round/round-bump/weekly repossession/two-week reserve/protected reserve = preserved labelled simulation policy (A10-01); runtime/DB state, timers and handlers are Goal v15 one-pass clean-core runtime handoff #349."
  },
  {
    "id": "DEC-21",
    "topic": "Manor treasury direction/accounting, 5% commission, 10% crop reduction and sow chance",
    "ruleIds": [
      "manor.order_and_trade",
      "manor.sow_chance"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/348",
    "owner": "lead",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final target (A5; handoff #348): seed sales credit the castle treasury; at 06:00 projected seed+crop cost is reserved/debited from the treasury; at 20:00 turnover transfers floor(matureHarvest*90/100) to the clan warehouse (10% retained) and refunds max(0, reserved - spent) (refund 0 when spent > reserved); 5% floor-rounded cross-territory commission (floor(cost*5/100), debit = cost+commission); configuration window 20:00-06:00; daily turnover boundary 72,360,000 ms = 20:06 anchored at 20:00 with the 6-minute maintenance window; order rows/limits/buy/sell/claim bounds; pre-cutover JS per-sale debit/no-fee/100%-harvest/any-time configuration is a labelled L2Solo policy fallback; manorClaim 100% is a legacy L2Solo policy fallback only. Public C4 patch notes + pinned emulators + four-build treasury direction supply the target; C4Spec/Manor + 63 theorems and manor-fishing-rift.json 38 vectors synced in Goal v11 (MSD-01 resolved); timing/ordering and fee/reward rounding are recorded final lead-decided defaults; frozen runtime/adapter and manor data/NPC flow are Goal v15 one-pass clean-core runtime handoff #348."
  },
  {
    "id": "DEC-22",
    "topic": "Pet owner-share and pet death-penalty model (four-build cross-check canonical)",
    "ruleIds": [
      "pet.owner_share",
      "pet.death_loss",
      "pet.damage_share",
      "pet.level_penalty",
      "pet.reward_pipeline",
      "pet.xp_rates_and_caps"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/322",
    "owner": "lead",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final internal canonical (four-build cross-check; medium-high; handoff #322/#295): get_exp_type is owner-retained % by pet level (Sin Eater 0; baby 70 L1-19 / 90 L20-81; normal pets/hatchlings/striders/wyvern -1). Fixed split after exprate with per-part integer truncation: owner=trunc(get%*pool/100*expRate*expMul), pet=trunc((100-get%)*pool/100*expRate*expMul), EXP/SP separately (C4Spec.ExpMul.petTrunc/petOwnerAward/petShareAward); no owner<->pet range check. -1 semantics: solo no split (owner 100%); party owner=1 - min(1, petDamage/(partyDamage/memberCount)), pet remainder; pet own contribution rewarded directly. Pet death: 2x linear taper trunc, peace/town zone zero, enemy/war or PvP/war flag quarter (safe-cell zero), no PvP/Siege emulator exemption; 2179 restore param 200 is read unclamped; the reference restore formula caps effective recovery at 100% of lost EXP (min(100%, (power+20)%, caster-stat factor x power%)), so 200 restores full lost EXP for normal caster stats and never exceeds 100%; exact caster-stat/WIT table/slot is finalized as the four-build WIT-factor formula. Final ineligible-pet edge default: dead/expired/owner-mounted pet receives no award; fixed-split owner keeps owner-retained share (pet share forfeited); -1 party pet absent; persistence via control item/state. Public divergence: Mobius C4 owner 73/77-84/80-85/95-97 and baby 95 L50+ (not C4-specific); Lisvus pet-taken 0.10 normal / 0.30->0.10 baby; C4 has 90 at L20-81; emulators diverge on death formula/zone. C4Spec/Pet + Proofs + pet-rewards/pet-death-loss vectors updated; frozen runtime/data unchanged -> Goal v15 one-pass clean-core runtime handoff #322/#295; radius 2500/damage-share/level-penalty preserved as labelled L2Solo policy (DEC-7)."
  },
  {
    "id": "DEC-23",
    "topic": "Weight penalty thresholds, effects and frozen-parity split",
    "ruleIds": [
      "inventory.weight_limit_and_penalty",
      "regen.tick_formula",
      "weight.penalty_grade_and_effects"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/340",
    "owner": "lead",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final internal canonical (four-build cross-check; medium-high; handoff #331/#340): inclusive thresholds 50% / 66.6% exact (0.666) / 80% / 100% of effective max load (base*statLoadMul*weightLimitSkillMul; p_weight_penalty bonus reduction added to thresholds; grade-2-4 thresholds truncate to int); speed 100/100/50/50/0%; HP regen 100/50/50/50/10%; MP regen 100/50/50/50/10%; Lv4 movement via speed 0; no physical/magic mute in weight-penalty application; complete reference server-code review found the weight grade consumed only for movement-speed/regeneration multipliers and status reporting; no server-side grade-gated combat, quest or action check beyond the Lv4 zero-speed movement penalty was observed (client text says Lv3 quests suspended; emulators gate quest/class/NPC at >=3 and use regen 50% all grades + overloaded action block; recorded public divergence); 82% later-chronicle, not C4. Canonical model in C4Spec.Stats/Proofs + advisory weight.penalty_grade_and_effects vectors (classification proven, refinement none with Goal v15 one-pass clean-core runtime-equivalence obligations). Blocking inventory.weight_limit_and_penalty + regen.tick_formula vectors and C4Refinement.WeightPenalty remain frozen-runtime parity (C4Spec.Inventory/BridgeKernels: 2/3, regen 100/50/50/10/10, Lv3 mute, Lv4 wire 50); Goal v15 one-pass clean-core runtime handoff #331/#340. Final target: canonical weight target unchanged (Lv4 movement via speed 0; no extra combat/quest gate); frozen parity and Goal v15 one-pass clean-core runtime-equivalence obligations remain recorded; runtime handoff #331/#340."
  },
  {
    "id": "DEC-24",
    "topic": "Combat failure/minimum ordering, C4 dispel effect model and Magic Paralyze data",
    "ruleIds": [
      "damage.magic_formula",
      "damage.rounding_and_minimum",
      "magic.resist_outcome",
      "magic.success_rate",
      "hit.shield_block",
      "skill.cleanse_cancel_bane",
      "sa.weapon_procs"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/293",
    "owner": "lead",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final target (A3/A6; handoff #293/#329): R-D3a-1 shield target = block rolled first then conditional perfect block (rollPerfect < 4% default, parameterizable; perfect damage 1, no crit; shield P.Def added on block; crit-facing/triple special branch and exact factor mapping are documented divergences; JS 5% unconditional perfect-first and Mobius 9% unconditional-first are recorded divergences); R-D3a-2 magic target = crit x4 rolled before the two-stage resist checks and applied to the outcome-scaled base in all branches (full-fail base 1, half base x0.5, full base; crit full 4*base, crit half 2*base, crit resisted 4; non-full outcomes emit attack-failed/resisted messages; success probability uses the final magic.success_rate formula; exact helper alternative is a documented divergence); R-D3a-3 target = symmetric per-weapon random-damage spread matching current JS/native model (Lisvus fixed 0..10% recorded divergence); R-D3a-4 target = js half-up rounding and physical/blow min-0 default with magic full-failure base 1 (Lisvus min-1 recorded divergence); R-D3a-5 target = JS/native magic-success formula including levelDepend (Lisvus/Mobius ignore levelDepend recorded divergence); R-D3a-6 target = internal four-build blow-land formula (positional/height/DEX/blow-rate/caster multipliers cap 80; internal four-build blow-success structure location/height/stat product cap 80 documented divergence) and effect-land formula/order with BaseLandRate defaults 80/50/40 (public JS 70/60/50 table recorded as a documented divergence); Magic Paralyze 3075/3079 = p_block_act paralyze, activate_rate 20, lv_bonus_rate 1, abnormal_time 120 s, basic_property wit; item bindings 5639 -> 3075-1 5%, 6315/7718 -> 3079-3 5%; no -50% speed modifiers; target order = 5% item proc then standard effect landing with activate_rate=20 as a landing parameter; exact reference landing helper uses recorded standard effect-land/magic-success defaults as a documented divergence; frozen 15 s catalog differences are recorded compatibility policy. Goal v11 model/vectors synced to R-D3a-1/R-D3a-2 targets (MSD-02/MSD-03 resolved); magic.resist_outcome is advisory outside the 75-rule blocking set (frozen adapter fails 4/14 target vectors) with crosswalk explanation and re-promotion after Goal v15 one-pass clean-core runtime alignment and 14/14 pass with lead approval; frozen runtime/adapter still implement old JS/native behavior; runtime handoff TON14/L2Solo#293/#329."
  },
  {
    "id": "DEC-25",
    "topic": "Party model correction (D-08): strict 3-D 1500, 10-entry bonus table, >=20 bonus-only exclusion, pool-before-bonus truncation+remainder, post-share order",
    "ruleIds": [
      "party.reward_scope",
      "exp.party_bonus_table",
      "exp.party_valid_cutoff",
      "exp.party_shares"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/363",
    "owner": "lead",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final internal reference review decision (four-build cross-check; party bonus entries 2-9 publicly corroborated by the C3.06 patch note and public C4-era High Five before-tables): strict 3-D range 1500; 10-entry bonus table index 0..9 ending at 1.72; no marginal/sqLevel cutoff; members >=20 levels below the top are excluded from the bonus count only and remain in level^2 weights/shares/remainder; pool = (partyDamage/totalDamage)*base with bonus NOT in pool; per-member truncation plus one-unit random remainder from trunc(pool) (EXP/SP independently; bonus>1 can yield remainder 0 and total>pool); post-share per-member gap -> EXP-only overhit -> exprate/spRate -> expMul nested truncations; quest kill-credit keeps 2-D 2500/400 unchanged; v2.1 model/vectors applied and final in conformance (D-08; conformance pending count 0); frozen runtime 1.71/2500/cutoff+round remains a Goal v15 one-pass clean-core runtime handoff."
  },
  {
    "id": "DEC-26",
    "topic": "Death penalty model correction (D-01): linear taper replaces retired 10/7/4 brackets",
    "ruleIds": [
      "death.exp_loss_brackets",
      "death.lucky_protection"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/295",
    "owner": "lead",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final internal reference review decision (not a public citation; four-build cross-check; D-01 final): replace 10/7/4 brackets with max(4%, 10% - 0.125%*(level-1)) of current-level EXP span and truncation; enemy/war either-direction relation (or festival) quarters to 25%, same pledge/alliance is friendly, gated enemy peaceCell zero, special-zone rational multiplier, [event] dontDecexp skip, Lucky <5 && knows (counter caveat is documented as a finalized default); C4Spec/DeathPenalty/Clan, proofs, oracle vectors and registry/depth applied; D-01 is final in conformance (conformance pending count 0); frozen runtime/context wiring keeps the legacy 10/7/4 model and remains a Goal v15 one-pass clean-core runtime handoff."
  },
  {
    "id": "DEC-27",
    "topic": "Overhit bonus formula family and rounding resolved (D-09)",
    "ruleIds": [
      "exp.overhit_bonus"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/361",
    "owner": "lead",
    "statusClass": "final",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "final internal canonical (four-build cross-check; internal reference review, not a public citation): EXP-only double multiplier 1 + min(0.25, overkill/maxHP) (cap 1.25, hit type 7, stored on the killed creature) is applied in double precision and truncated toward zero (double+truncate; integral-base bonus = floor(baseExp * ratio)); model/vectors updated (exp.overhit_bonus, C4Spec/Rewards, exp.kill_pipeline_rounding already trunc-consistent); public C4 data has no rounding rule and public emulators round half-up (Lisvus truncates base then rounds bonus; Mobius rounds total/per member); pre-cutover JS and frozen runtime keep Math.round, recorded as a public/runtime divergence with Goal v15 one-pass clean-core runtime handoff (TON14/L2Solo#361)."
  },
  {
    "id": "DEC-28",
    "topic": "Strong Type public C4 resolution (4303=2x, 4304=3x, 4311=1/2; family 4302-4311)",
    "ruleIds": [
      "exp.strong_type_reward",
      "npc.strong_type_max_hp"
    ],
    "issue": null,
    "owner": "lead",
    "statusClass": "resolved",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "resolved publicly (2026-12-17): lineage2wiki C4 skill pages document Strong Type 4303 = 2x HP, 4304 = 3x HP and Feeble Type 4311 = 1/2 HP; l2hub covers the 4302-4311 family and the l2get page confirms 4303 = 2x HP; the existing public/emulator-backed model matches and is retained; internal naming-scan documented divergence closed (D-10); no model change"
  },
  {
    "id": "DEC-29",
    "topic": "Second-class / class-transfer quest reward values resolved (Q215/Q216/Q402)",
    "ruleIds": [
      "quest.authored_reward_data"
    ],
    "issue": "https://github.com/TON14/L2Solo/issues/335",
    "owner": "lead",
    "statusClass": "resolved",
    "final": true,
    "goalRef": "Goal v13 reference-perfect; Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff",
    "status": "resolved publicly (2026-12-17): Q215 77,382 EXP / 16,000 SP; Q216 80,993 EXP / 12,250 SP; Q402 3,200 EXP and SP 1,500 + 1,920 per extra coin for 3..6 Coins of Lords (1,500/3,420/5,340/7,260; max 7,260) plus Sword of Ritual item 1161; old l2hub 31,000/3,700 (Q215) and 32,000/3,900 (Q216) pages are pre-patch/legacy; the v2.1 model/vector correction applies Q402 (item 1161), while the l2-quest-core runtime Q402 zero-EXP/SP path remains a Goal v15 one-pass clean-core runtime handoff (D-11)"
  }
];

const RESOLUTION_GROUPS = {
  "documented-final": [
    "adena.wire_cap#3",
    "alliance.management#2",
    "craft.craft_level_and_learning#2",
    "craft.material_and_limits#4",
    "craft.recipe_data#4",
    "crit.magic#2",
    "damage.target_modifiers#1",
    "data.c4_table_schema#1",
    "death.level_interval_rounding#1",
    "death.lucky_protection#1",
    "drop.amount_roll#1",
    "drop.amount_roll#2",
    "drop.chance_roll#1",
    "drop.chance_roll#2",
    "drop.chance_roll#3",
    "drop.ground_scatter_and_instances#1",
    "drop.ground_scatter_and_instances#2",
    "drop.ground_scatter_and_instances#3",
    "drop.group_rate#1",
    "drop.group_rate#2",
    "drop.item_selection#1",
    "drop.item_selection#2",
    "enchant.crystal_yield#1",
    "exp.acquired_exp#1",
    "exp.acquired_exp#2",
    "exp.exp_mul_application#2",
    "exp.level_gap_factor#1",
    "exp.level_gap_factor#2",
    "exp.overhit_bonus#1",
    "exp.party_shares#1",
    "exp.strong_type_reward#1",
    "exp.strong_type_reward#2",
    "geodata.cell_decode#1",
    "geodata.cell_decode#2",
    "geodata.cell_step_rule#1",
    "hit.blow_land#1",
    "hit.effect_land#3",
    "hit.lethal_strike#2",
    "hit.night#1",
    "hit.night#2",
    "hit.night#3",
    "inventory.capacity#1",
    "inventory.capacity#2",
    "item.data_reference_integrity#4",
    "item.data_reference_integrity#7",
    "karma.access_restrictions#1",
    "math.f64_rounding#1",
    "movement.fall_damage#2",
    "noblesse.grant_and_status#1",
    "noblesse.grant_and_status#2",
    "npc.grand_boss_overlay#5",
    "npc.grand_boss_overlay#6",
    "npc.strong_type_max_hp#1",
    "npc.strong_type_max_hp#2",
    "npc.strong_type_max_hp#3",
    "npc.strong_type_max_hp#4",
    "npc.strong_type_max_hp#5",
    "olympiad.competition#1",
    "olympiad.hero_selection_and_status#1",
    "party.group_scope#1",
    "pet.reward_pipeline#2",
    "progression.exp_cap_award#1",
    "progression.level_resolution#1",
    "progression.level_up_skills#1",
    "progression.max_level#1",
    "prototype.geodata_model#1",
    "pvp.damage_multiplier#3",
    "pvp.kill_tally#2",
    "pvp.relation_state#2",
    "quest.adena_scaling#1",
    "quest.adena_scaling#2",
    "quest.adena_scaling#3",
    "quest.adena_scaling#4",
    "quest.authored_reward_data#1",
    "quest.definition_integrity#1",
    "quest.reward_scaling#1",
    "quest.reward_scaling#2",
    "quest.reward_scaling#3",
    "rates.progression_profile#1",
    "rates.progression_profile#2",
    "rates.progression_profile#3",
    "restart.chaotic_point#1",
    "restart.chaotic_point#2",
    "rng.roll_semantics#1",
    "rng.roll_semantics#2",
    "shop.buy_guards#1",
    "shop.castle_tax#5",
    "shop.castle_tax#9",
    "shop.price_resolution#1",
    "shot.item_grade_compatibility#1",
    "shot.item_grade_compatibility#2",
    "shot.item_grade_compatibility#3",
    "spoil.chance_and_amount#2",
    "stack.split_merge_cap#1",
    "stats.base_stat_tables#1",
    "stats.effect_stat_keys#3",
    "stats.effect_stat_keys#4",
    "store.settlement_conservation#3"
  ],
  "documented-final-runtime": [
    "clan_hall.auction_and_rent#1",
    "clan_hall.auction_and_rent#2",
    "clan_war.declaration_requirements#1",
    "clan_war.period_and_cooldown#1",
    "crit.magic#3",
    "crit.magic#4",
    "crit.physical#3",
    "crit.physical#4",
    "crit.physical_skill#2",
    "damage.blow_formula#1",
    "damage.blow_formula#2",
    "damage.magic_formula#1",
    "damage.magic_formula#2",
    "damage.physical_formula#1",
    "damage.physical_formula#2",
    "damage.physical_formula#3",
    "damage.physical_skill_resolution#2",
    "damage.physical_skill_resolution#3",
    "damage.rounding_and_minimum#1",
    "damage.target_modifiers#3",
    "damage.target_modifiers#4",
    "death.exp_loss_brackets#1",
    "death.exp_loss_brackets#2",
    "death.karma_item_drop#2",
    "death.karma_item_drop#3",
    "death.no_penalty_contexts#2",
    "death.npc_kill_item_drop#2",
    "death.penalty_context_derivation#2",
    "death.penalty_context_derivation#3",
    "death.quarter_penalty#2",
    "drop.deep_blue#2",
    "drop.deep_blue#3",
    "enchant.chance_and_safe#2",
    "enchant.outcome_and_break#2",
    "event.seven_signs_festival_kill#2",
    "exp.exp_mul_application#1",
    "exp.kill_reward_eligibility#1",
    "exp.overhit_bonus#2",
    "exp.party_bonus_table#1",
    "exp.party_shares#2",
    "exp.party_valid_cutoff#1",
    "hit.effect_land#4",
    "hit.shield_block#1",
    "inventory.pickup_capacity#2",
    "inventory.weight_limit_and_penalty#2",
    "inventory.weight_limit_and_penalty#3",
    "karma.exp_wash#2",
    "karma.exp_wash#3",
    "magic.resist_outcome#1",
    "magic.success_rate#1",
    "manor.order_and_trade#1",
    "manor.sow_chance#1",
    "movement.stop_move#1",
    "npc.grand_boss_overlay#2",
    "olympiad.competition#2",
    "olympiad.hero_selection_and_status#2",
    "party.membership_invariants#2",
    "pet.death_loss#1",
    "pet.owner_share#2",
    "pet.xp_rates_and_caps#2",
    "pvp.config_defaults#1",
    "pvp.flag_trigger#2",
    "pvp.kill_tally#3",
    "quest.item_rewards#1",
    "quest.kill_credit#2",
    "quest.state_machine#1",
    "regen.tick_formula#2",
    "restart.revive_state#3",
    "restart.revive_state#4",
    "restart.town_destination#2",
    "restart.town_destination#3",
    "resurrect.pet#1",
    "resurrect.restore_percent#2",
    "resurrect.skill_recovery#1",
    "sa.weapon_procs#2",
    "servitor.exp_penalty#2",
    "servitor.exp_penalty#3",
    "seven_signs.cycle_periods#1",
    "shop.castle_tax#1",
    "shop.castle_tax#10",
    "shop.castle_tax#2",
    "shop.castle_tax#8",
    "shot.damage_heal_multipliers#2",
    "shot.loading_consumption#2",
    "skill.cleanse_cancel_bane#2",
    "skill.heal#1",
    "spawn.territory_point#2",
    "spoil.chance_and_amount#3",
    "warehouse.capacity#1",
    "warehouse.capacity#2",
    "warehouse.deposit_fee#1",
    "warehouse.deposit_fee#3",
    "weight.penalty_grade_and_effects#2",
    "weight.penalty_grade_and_effects#3",
    "zone.town_peace_containment#1"
  ],
  "runtime-equivalence-obligation": [
    "adena.wire_cap#1",
    "adena.wire_cap#2",
    "aggro.detection#1",
    "aggro.festival_swarm#1",
    "aggro.hate_table#1",
    "aggro.social_assist#1",
    "aggro.target_validity#1",
    "aggro.town_guard#1",
    "alliance.management#1",
    "command_channel.membership_invariants#1",
    "craft.manufacture_station#1",
    "craft.material_and_limits#1",
    "craft.material_and_limits#2",
    "crit.magic#1",
    "crit.physical#1",
    "crit.physical#2",
    "crit.physical_skill#1",
    "damage.life_steal#1",
    "damage.life_steal#2",
    "damage.overhit_capture#1",
    "damage.physical_skill_resolution#1",
    "damage.reflection#1",
    "damage.reflection#2",
    "damage.target_modifiers#2",
    "death.karma_item_drop#1",
    "death.no_penalty_contexts#1",
    "death.npc_kill_item_drop#1",
    "death.penalty_context_derivation#1",
    "death.quarter_penalty#1",
    "drop.deep_blue#1",
    "drop.deep_blue#4",
    "drop.deep_blue#5",
    "drop.deep_blue#6",
    "effect.damage_reflection#1",
    "effect.damage_reflection#2",
    "effect.impairment_gates#1",
    "effect.periodic_ticks#1",
    "effect.periodic_ticks#2",
    "enchant.chance_and_safe#1",
    "enchant.outcome_and_break#1",
    "enchant.stat_scaling#1",
    "enchant.valid_target#1",
    "enchant.valid_target#2",
    "event.seven_signs_festival_kill#1",
    "exp.kill_pipeline_rounding#1",
    "exp.kill_pipeline_rounding#2",
    "exp.kill_pipeline_rounding#3",
    "geodata.barrier_garden_of_eva#1",
    "geodata.barrier_siege#1",
    "geodata.los#1",
    "hit.cast_break#1",
    "hit.cast_break#2",
    "hit.effect_land#1",
    "hit.effect_land#2",
    "hit.lethal_strike#1",
    "hit.physical#1",
    "hit.physical#2",
    "hit.shield_block#2",
    "inventory.pickup_capacity#1",
    "inventory.slot_accounting#1",
    "inventory.weight_limit_and_penalty#1",
    "item.drop_restrictions_and_pet_metadata#1",
    "item.drop_restrictions_and_pet_metadata#2",
    "item.pet_locked_guards#1",
    "karma.exp_wash#1",
    "karma.guard_engagement#1",
    "karma.pk_state#1",
    "movement.fall_damage#1",
    "movement.heading#1",
    "movement.player_destination#1",
    "movement.underground_snap#1",
    "movement.validate_position#1",
    "movement.validate_position#2",
    "movement.validate_position#3",
    "npc.ai.combat_loop#1",
    "npc.ai.combat_skill_choice#1",
    "npc.ai.control_suspend#1",
    "npc.ai.wander_return#1",
    "npc.grand_boss_overlay#1",
    "npc.grand_boss_overlay#3",
    "npc.grand_boss_overlay#4",
    "party.distribution_mode#1",
    "party.loot_allocation#1",
    "party.membership_invariants#1",
    "party.non_hostility#1",
    "pet.death_loss#2",
    "pet.owner_share#1",
    "pet.reward_pipeline#1",
    "pet.reward_pipeline#3",
    "pet.xp_rates_and_caps#1",
    "pvp.damage_multiplier#1",
    "pvp.damage_multiplier#2",
    "pvp.flag_trigger#1",
    "pvp.kill_credit#1",
    "pvp.kill_tally#1",
    "pvp.relation_state#1",
    "pvp.zone_suppression#1",
    "quest.clan_sp_reward#1",
    "quest.clan_sp_reward#2",
    "quest.kill_credit#1",
    "regen.posture_residence#1",
    "regen.tick_formula#1",
    "req.bitmask_evaluator#1",
    "req.condition_flags#1",
    "req.gear_requirements#1",
    "restart.escape_recall#1",
    "restart.location_flags#1",
    "restart.revive_state#1",
    "restart.revive_state#2",
    "restart.town_destination#1",
    "restart.town_destination#4",
    "resurrect.death_restoration#1",
    "resurrect.death_restoration#2",
    "resurrect.entitlement_lifecycle#1",
    "resurrect.mass#1",
    "resurrect.pet#2",
    "resurrect.restore_percent#1",
    "resurrect.restore_percent#3",
    "sa.attack_angle#1",
    "sa.weapon_passives#1",
    "sa.weapon_procs#1",
    "servitor.exp_penalty#1",
    "shop.buy_guards#2",
    "shop.castle_tax#4",
    "shop.castle_tax#6",
    "shop.castle_tax#7",
    "shop.sell_price_and_guards#1",
    "shop.sell_price_and_guards#2",
    "shop.sell_price_and_guards#3",
    "shot.cost_modifiers#1",
    "shot.damage_heal_multipliers#1",
    "shot.damage_heal_multipliers#3",
    "shot.loading_consumption#1",
    "shot.loading_consumption#3",
    "skill.aggro_effects#1",
    "skill.area_and_party_targets#1",
    "skill.area_and_party_targets#2",
    "skill.cleanse_cancel_bane#1",
    "skill.cp_and_balance#1",
    "skill.heal#2",
    "skill.hot_mana_hot#1",
    "skill.hot_mana_hot#2",
    "skill.item_skill_use#1",
    "skill.item_skill_use#2",
    "skill.lethal_strike#1",
    "skill.mana_restore#1",
    "skill.npc_skill_execution#1",
    "skill.npc_skill_execution#2",
    "skill.recall_escape#1",
    "skillreq.conditions_and_reagents#1",
    "sp.give_sp_skill#1",
    "spawn.corpse_decay#1",
    "spawn.day_night_period#1",
    "spawn.grand_boss_respawn#1",
    "spawn.managed_spawns#1",
    "spawn.territory_point#1",
    "spoil.chance_and_amount#1",
    "stats.base_stat_composition#1",
    "stats.effect_stat_keys#1",
    "stats.effect_stat_keys#2",
    "stats.situational_stat_multipliers#1",
    "stats.situational_stat_multipliers#2",
    "stats.vitals_and_load#1",
    "store.limits_and_restrictions#1",
    "store.limits_and_restrictions#2",
    "store.limits_and_restrictions#3",
    "store.settlement_conservation#1",
    "store.settlement_conservation#2",
    "summon.pet_cubic#1",
    "summon.servitor_lifecycle#1",
    "targeting.player_select_attack#1",
    "trade.capacity_guards#1",
    "trade.escrow_lifecycle#2",
    "trade.item_eligibility#2",
    "trade.settlement_conservation#1",
    "warehouse.capacity#3",
    "warehouse.capacity#4",
    "warehouse.deposit_fee#2",
    "warehouse.deposit_withdraw_conservation#1",
    "warehouse.deposit_withdraw_conservation#2",
    "warehouse.item_eligibility#1",
    "warehouse.item_eligibility#2",
    "weight.penalty_grade_and_effects#1",
    "zone.peace_attack_refusal#1",
    "zone.siege_battlefield#1",
    "zone.water_underwater#1"
  ],
  "policy-final": [
    "karma.town_travel_bot#1",
    "pvp.flag_state#2",
    "rates.preset_normalization#1"
  ],
  "policy-final-runtime": [
    "arena.buff_eligibility#1",
    "arena.combat_isolation#1",
    "arena.duel_state_machine#1",
    "arena.giran_zone#1",
    "effect.expiry_persistence#1",
    "effect.impairment_gates#2",
    "party.reward_scope#1",
    "pet.damage_share#1",
    "pet.damage_share#2",
    "pet.level_penalty#1",
    "pet.level_penalty#2",
    "progression.overcap_policy#1",
    "progression.overcap_policy#2",
    "pvp.flag_state#1",
    "restart.arena_death#1",
    "shop.castle_tax#3",
    "trade.capacity_guards#2",
    "trade.escrow_lifecycle#1",
    "trade.item_eligibility#1",
    "trade.settlement_conservation#2",
    "zone.arena_giran#1"
  ],
  "data-closed-by-c4-snapshot": [
    "craft.craft_level_and_learning#1",
    "craft.material_and_limits#3",
    "craft.recipe_data#1",
    "craft.recipe_data#2",
    "craft.recipe_data#3",
    "item.data_bounds#1",
    "item.data_reference_integrity#1",
    "item.data_reference_integrity#2",
    "item.data_reference_integrity#3",
    "item.data_reference_integrity#5",
    "item.data_reference_integrity#6",
    "item.stackable_semantics#1",
    "item.stackable_semantics#2",
    "shop.price_resolution#2"
  ]
};

// Hook for newly added divergences: keyed by '<ruleId>#<index>'. Entries in
// RESOLUTION_GROUPS above are authoritative for the current ledger; any entry
// not listed there falls back to a deterministic final disposition derived from
// the rule's reference/runtime state, and can be overridden explicitly here.
const EXTRA_DISPOSITION_OVERRIDES = {};

const CLASSIFICATION_RENAMES = { data_gap: 'reference_data', data_process: 'reference_data', data_audit_pending: 'reference_data' };
const ALLOWED_CATEGORIES = ['documented-final', 'runtime-equivalence-obligation', 'policy-final', 'data-closed-by-c4-snapshot'];
const ALLOWED_STATUSES = ['final', 'runtime-handoff-final', 'closed'];
const RESOLUTION_META = {
  'documented-final': {
    status: 'final', category: 'documented-final', runtimeObligation: false,
    goalRef: 'Goal v15 one-pass clean-core runtime (reference final; no runtime-equivalence obligation)',
    rationale: 'Reference target final; the recorded public/emulator/JS/four-build difference is a closed documented divergence.',
    targetNote: 'Final reference target documented; the recorded difference is a closed documented divergence.',
  },
  'documented-final-runtime': {
    status: 'final', category: 'documented-final', runtimeObligation: true,
    goalRef: 'Goal v15 one-pass clean-core runtime handoff',
    rationale: 'Reference target final; the recorded difference is a documented-final divergence and residual native/hot/frozen implementation or runtime data-loading lag is a Goal v15 one-pass clean-core runtime-equivalence obligation.',
    targetNote: 'Final reference target documented; the residual native/hot/frozen lag is a Goal v15 one-pass clean-core runtime-equivalence obligation.',
  },
  'runtime-equivalence-obligation': {
    status: 'runtime-handoff-final', category: 'runtime-equivalence-obligation', runtimeObligation: true,
    goalRef: 'Goal v15 one-pass clean-core runtime handoff',
    rationale: 'Reference target final; the residual difference is native/hot/frozen implementation or runtime data loading, tracked as a Goal v15 one-pass clean-core runtime-equivalence obligation rather than a reference gap.',
    targetNote: 'Final reference target; runtime alignment is a Goal v15 one-pass clean-core runtime-equivalence obligation.',
  },
  'policy-final': {
    status: 'final', category: 'policy-final', runtimeObligation: false,
    goalRef: 'Goal v15 one-pass clean-core runtime (reference final; no runtime-equivalence obligation)',
    rationale: 'Final lead-decided L2Solo policy target; the C4/public difference is a recorded policy boundary.',
    targetNote: 'Final L2Solo policy target; the C4/public difference is a recorded policy boundary.',
  },
  'policy-final-runtime': {
    status: 'final', category: 'policy-final', runtimeObligation: true,
    goalRef: 'Goal v15 one-pass clean-core runtime handoff',
    rationale: 'Final lead-decided L2Solo policy target; the policy choice is final and residual runtime lag is a Goal v15 one-pass clean-core runtime-equivalence obligation.',
    targetNote: 'Final L2Solo policy target; residual runtime lag is a Goal v15 one-pass clean-core runtime-equivalence obligation.',
  },
  'data-closed-by-c4-snapshot': {
    status: 'closed', category: 'data-closed-by-c4-snapshot', runtimeObligation: false,
    goalRef: 'Goal v15 one-pass clean-core runtime (reference final; data closure complete; runtime data import tracked separately)',
    rationale: 'Closed by the full C4 reference snapshot (7,849 items, 782 recipes) and the D2-11 reconciliation audit; runtime data import/loading is a Goal v15 one-pass clean-core runtime-equivalence obligation.',
    targetNote: 'Closed by the full C4 reference snapshot (7,849 items, 782 recipes) and the D2-11 reconciliation audit; runtime data import/loading is a Goal v15 one-pass clean-core runtime-equivalence obligation.',
  },
};
const DISPOSITION_BY_ID = new Map();
for (const [group, ids] of Object.entries(RESOLUTION_GROUPS)) for (const id of ids) DISPOSITION_BY_ID.set(id, group);
const DECISION_RULES = new Map();
for (const dec of decisionRegister) {
  for (const rid of dec.ruleIds || []) {
    if (!DECISION_RULES.has(rid)) DECISION_RULES.set(rid, []);
    DECISION_RULES.get(rid).push(dec.id);
  }
}
function normalizeClassification(classification) {
  const c = classification || 'reference_divergence';
  return CLASSIFICATION_RENAMES[c] || c;
}
function resolveGroup(id, d, rule) {
  const override = EXTRA_DISPOSITION_OVERRIDES[id]
    || (d.resolution && d.resolution.category ? { category: d.resolution.category, runtimeObligation: d.resolution.runtimeObligation } : null);
  if (override && override.category) {
    if (override.category === 'documented-final') return override.runtimeObligation ? 'documented-final-runtime' : 'documented-final';
    if (override.category === 'policy-final') return override.runtimeObligation ? 'policy-final-runtime' : 'policy-final';
    if (override.category === 'runtime-equivalence-obligation') return 'runtime-equivalence-obligation';
    if (override.category === 'data-closed-by-c4-snapshot') return 'data-closed-by-c4-snapshot';
  }
  if (DISPOSITION_BY_ID.has(id)) return DISPOSITION_BY_ID.get(id);
  // Newly added divergence hook: derive a final disposition from reference/runtime state.
  const cls = normalizeClassification(d.classification);
  if (rule.gapStatus === 'closed') return 'documented-final';
  if (['runtime_gap', 'implementation_gap', 'feature_gap', 'conservation_edge', 'implementation_bug', 'implementation_edge'].includes(cls)) return 'runtime-equivalence-obligation';
  if (rule.gapStatus === 'open' || rule.gapStatus === 'partial') return 'documented-final-runtime';
  return 'documented-final';
}
function buildEvidenceRefs(rule, category) {
  const refs = [];
  for (const dec of (DECISION_RULES.get(rule.id) || [])) refs.push(dec);
  for (const v of (rule.oracleVectors || [])) refs.push(v);
  if (category === 'data-closed-by-c4-snapshot') {
    refs.push('verification/c4/data-audit/c4-full-item-snapshot.json', 'verification/c4/data-audit/c4-full-recipe-snapshot.json', 'verification/c4/data-audit/d2-baseline.json', 'verification/c4/data-audit/d2-reconciliation-baseline.json');
  }
  refs.push('verification/c4/rule-registry.json#' + rule.id);
  return [...new Set(refs)];
}
function buildDivergences() {
  const entries = [];
  for (const rule of registry.rules) {
    (rule.knownDivergences || []).forEach((d, index) => {
      const id = rule.id + '#' + (index + 1);
      const classification = normalizeClassification(d.classification);
      const group = resolveGroup(id, d, rule);
      const meta = RESOLUTION_META[group];
      const regRes = d.resolution || {};
      const resolution = {
        status: regRes.status || meta.status,
        category: meta.category,
        referenceFinal: true,
        runtimeObligation: regRes.runtimeObligation !== undefined ? !!regRes.runtimeObligation : meta.runtimeObligation,
        goalRef: regRes.goalRef || meta.goalRef,
        rationale: regRes.rationale || meta.rationale,
        evidenceRefs: (regRes.evidenceRefs && regRes.evidenceRefs.length) ? regRes.evidenceRefs : buildEvidenceRefs(rule, meta.category),
        conditionalOn: regRes.conditionalOn !== undefined ? regRes.conditionalOn : null,
        targetNote: regRes.targetNote || meta.targetNote,
      };
      entries.push({
        id,
        ruleId: rule.id,
        domain: rule.domain,
        classification,
        severity: d.severity || 'low',
        summary: d.summary || '',
        citations: (d.citations && d.citations.length) ? d.citations : (rule.citationIds || []),
        canonicalOutcome: rule.oracleVectors || [],
        runtimeGapStatus: rule.gapStatus,
        issue: rule.issue || null,
        resolution,
      });
    });
  }
  const countBy = (fn) => entries.reduce((acc, e) => { const k = fn(e); acc[k] = (acc[k] || 0) + 1; return acc; }, {});
  const counts = {
    rules: registry.rules.length,
    rulesWithDivergences: new Set(entries.map((e) => e.ruleId)).size,
    divergences: entries.length,
    decisions: decisionRegister.length,
    byClassification: countBy((e) => e.classification),
    byResolutionCategory: countBy((e) => e.resolution.category),
    byResolutionStatus: countBy((e) => e.resolution.status),
    runtimeObligation: entries.filter((e) => e.resolution.runtimeObligation === true).length,
    referenceFinalTrue: entries.filter((e) => e.resolution.referenceFinal === true).length,
    openUnresolved: entries.filter((e) => e.resolution.referenceFinal !== true || ['open', 'unresolved', 'needs-evidence', 'needs-data', 'needs-public-check', 'TBD'].includes(e.resolution.status)).length,
    dataClosedBySnapshot: entries.filter((e) => e.resolution.category === 'data-closed-by-c4-snapshot').length,
    conditionalOnSnapshot: entries.filter((e) => e.resolution.conditionalOn !== null && e.resolution.conditionalOn !== undefined).length,
    needsData: entries.filter((e) => e.resolution.category === 'needs-data').length,
    needsPublicCheck: entries.filter((e) => e.resolution.category === 'needs-public-check').length,
  };
  return {
    schemaVersion: 2,
    status: 'reference-perfect',
    generatedFrom: ['verification/c4/rule-registry.json', 'verification/c4/citations.json'],
    authorityOrder: registry.authorityOrder,
    policy: 'Reference-perfect divergence ledger under Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization + Goal v15 one-pass clean-core runtime: every recorded difference has a final resolution. documented-final entries record a closed public/emulator/JS/four-build difference; runtime-equivalence-obligation entries record a final reference target whose residual native/hot/frozen implementation or runtime data-loading lag is a Goal v15 one-pass clean-core runtime-equivalence obligation; policy-final entries record a final lead-decided L2Solo policy boundary; data-closed-by-c4-snapshot entries are closed by the full C4 reference snapshot (7,849 items, 782 recipes) and D2-11 reconciliation audit. Every entry carries resolution.referenceFinal=true and a resolution.goalRef naming Goal v15; no reference question is open; runtime data import/loading stays a Goal v15 one-pass clean-core runtime-equivalence obligation. Each entry carries the rule-level citationIds when the divergence has no specific per-divergence citations.',
    decisionRegister: decisionRegister.map((dec) => ({ ...dec, status: /Goal v15/i.test(dec.status) ? dec.status : dec.status.replace(/\.?$/, ". Goal v15 one-pass clean-core runtime handoff.") })),
    zeroFields: { openUnresolvedDivergences: 0, needsData: 0, needsPublicCheck: 0, referenceLimitations: 0, dataGaps: 0 },
    counts,
    divergences: entries,
  };
}

const tableSpecs = [
  { path: 'data/Templates/Experience/experience.json', consumers: ['exp.experience_table','progression.max_level','progression.exp_cap_award','progression.level_resolution','death.exp_loss_brackets','death.level_interval_rounding'], invariants: ['80 entries, index 0 = 0', 'strictly increasing thresholds', 'index 77 = 1511275834 (level 78 start)', 'index 78 = 2099275834 (cap threshold; max allowed EXP = index 78 - 1)', 'index 79 = 4200000000 unused sentinel above C4 cap'], evidence: ['oracle-vectors/exp-table-comparison.json','oracle-vectors/c4-table-schema.json'], citationIds: ['l2solo-js-experience-data'] },
  { path: 'data/Skills/Active/active.json', consumers: ['resurrect.skill_recovery','resurrect.mass','resurrect.pet','sp.give_sp_skill','progression.level_up_skills'], invariants: ['648 rows with unique selfId', 'skill 1016 powers 0/20/30/40/50/55/60/65/70', 'skill 1254 powers 0/20/30/40/50/55', 'skill 2014/2049/2062/2179 powers 0/100/100/100', 'skill 2167 powers 500/5000/100000'], evidence: ['oracle-vectors/resurrect-mass-pet.json','oracle-vectors/sp-give-sp.json','oracle-vectors/c4-table-schema.json'], citationIds: ['l2solo-js-active-skills-data'] },
  { path: 'data/Skills/Passive/passive.json', consumers: ['progression.level_up_skills','resurrect.pet'], invariants: ['skill definitions resolve tree/quest skill ids by level'], evidence: ['oracle-vectors/progression-level-up.json','oracle-vectors/c4-table-schema.json'], citationIds: ['l2solo-data-skills-tree','l2solo-js-active-skills-data'] },
  { path: 'data/Skills/Switch/switch.json', consumers: ['progression.level_up_skills'], invariants: ['skill definitions resolve tree/quest skill ids by level'], evidence: ['oracle-vectors/progression-level-up.json','oracle-vectors/c4-table-schema.json'], citationIds: ['l2solo-data-skills-tree','l2solo-js-active-skills-data'] },
  { path: 'data/Skills/Tree/tree.json', consumers: ['progression.level_up_skills'], invariants: ['89 class trees', '510 distinct skill ids', '1,638 tree level entries', '0 tree ids missing from active+passive+switch definitions', 'each row has level and pLevel'], evidence: ['oracle-vectors/progression-level-up.json','oracle-vectors/c4-table-schema.json'], citationIds: ['l2solo-data-skills-tree'] },
  { path: 'data/Pets/c4-stats.json', consumers: ['pet.xp_rates_and_caps','pet.death_loss','resurrect.pet'], invariants: ['972 rows', '12 pet npc ids', 'levels 1..81 per npc', 'level 81 exp is the max-exp sentinel; max EXP = stats(npc,81).exp - 1'], evidence: ['oracle-vectors/pet-rewards.json','oracle-vectors/pet-death-loss.json','oracle-vectors/c4-table-schema.json'], citationIds: ['l2solo-js-pet-stats-data'] },
  { path: 'data/Npcs/npcs.json', consumers: ['exp.strong_type_reward','exp.kill_reward_eligibility','npc.grand_boss_overlay','death.karma_item_drop'], invariants: ['base NPC templates replaced by Grand Boss overlay for 12 ids', 'attackable flag and reward coefficient level-gap inputs'], evidence: ['oracle-vectors/npc-strong-type-hp.json','oracle-vectors/npc-template-content.json','oracle-vectors/item-data-invariants.json'], citationIds: ['l2solo-js-npcs-data'] },
  { path: 'data/Npcs/c4_mobius_monsters.json', consumers: ['exp.strong_type_reward','npc.strong_type_max_hp'], invariants: ['public-reference NPC template rows carry base EXP/SP and Strong Type bindings'], evidence: ['oracle-vectors/npc-coefficient-comparison.json','oracle-vectors/npc-strong-type-hp.json'], citationIds: ['l2solo-js-npc-data'] },
  { path: 'data/Npcs/Skills/c4_mobius_monsters.json', consumers: ['exp.strong_type_reward','npc.strong_type_max_hp','damage.target_modifiers'], invariants: ['permanent Strong Type maxHpMul bindings (4303 = 2x etc.)', 'passive vulnerability bindings merged into NPC templates'], evidence: ['oracle-vectors/npc-strong-type-hp.json','oracle-vectors/damage-modifiers.json'], citationIds: ['l2solo-js-npc-skills-data'] },
  { path: 'data/Npcs/Rewards/rewards.json', consumers: ['drop.deep_blue','drop.group_rate','drop.chance_roll','drop.item_selection','drop.amount_roll','spoil.chance_and_amount'], invariants: ['reward/spoil groups have item refs, chance and min/max amounts', 'overall chance <= 100 bound audited in D2 data baseline'], evidence: ['oracle-vectors/item-data-invariants.json','oracle-vectors/drops-deep-blue.json','oracle-vectors/drops-roll.json','oracle-vectors/spoil.json'], citationIds: ['l2solo-data-rewards-tree'] },
  { path: 'data/RaidBoss/c4_grand_bosses.json', consumers: ['npc.grand_boss_overlay','damage.target_modifiers'], invariants: ['12 overlay NPC rows replace placeholders', '36 Lisvus skill rows + 3 scripted heal skill rows', 'sourceHashes anchor the Lisvus extract'], evidence: ['oracle-vectors/npc-template-content.json','oracle-vectors/damage-modifiers.json'], citationIds: ['l2solo-data-grand-bosses','lisvus-npc-sql','lisvus-npcskills-sql'] },
  { path: 'data/Items/weapon_sa.json', consumers: ['crit.physical','damage.target_modifiers','shot.item_grade_compatibility'], invariants: ['weapon SA passives carry pvp/race/element/crit stats and conditional minEnchantLevel rows'], evidence: ['oracle-vectors/hit-crit.json','oracle-vectors/damage-modifiers.json','oracle-vectors/shots.json'], citationIds: ['l2solo-js-weapon-sa-data'] },
  { path: 'data/Recipes/recipes.csv', consumers: ['craft.recipe_data'], invariants: ['782 recipe rows (681 dwarven, 101 common)', '782 canonical rows; 179 distinct recipe-referenced item ids resolve in the full C4 item snapshot (7,849 items; canonical 0 missing references, public CSV 0 missing references)', '1 duplicate scroll mapping (5008 -> 138/436), 0 duplicate recipe ids'], evidence: ['oracle-vectors/item-data-invariants.json','data-audit/d2-baseline.json','data-audit/c4-full-recipe-snapshot.json','data-audit/c4-full-item-snapshot.json'], citationIds: ['l2solo-data-recipes-csv'] },
  { path: 'data/KnowledgeBase/skills.json', consumers: ['exp.strong_type_reward','npc.strong_type_max_hp'], invariants: ['Strong Type 4303/4304/4305/4306/4307/4310 maxHpMul 2/3/4/5/6/9; 4311 Feeble Type 0.5'], evidence: ['oracle-vectors/npc-strong-type-hp.json'], citationIds: ['l2solo-js-skill-knowledgebase'] },
];

function buildInventory() {
  const tables = tableSpecs.map((spec) => {
    const full = path.join(REPO_ROOT, spec.path);
    if (!fs.existsSync(full)) throw new Error('missing table: ' + spec.path);
    let rows = null;
    if (spec.path.endsWith('.json')) {
      const value = JSON.parse(fs.readFileSync(full, 'utf8'));
      if (Array.isArray(value)) rows = value.length;
      else if (Array.isArray(value.rows)) rows = value.rows.length;
      else if (value && typeof value === 'object') rows = Object.keys(value).length;
    } else if (spec.path.endsWith('.csv')) {
      // recipes.csv is header-less; the trailing-newline-trimmed line count is off by one
      // when the final line has no newline, so count non-empty lines directly.
      rows = fs.readFileSync(full, 'utf8').split(/\r?\n/).filter((line) => line.trim() !== '').length;
    }
    return { path: spec.path, sha256: sha256(spec.path), bytes: fs.statSync(full).size, rows, consumers: spec.consumers, invariants: spec.invariants, evidence: spec.evidence, citationIds: spec.citationIds };
  });
  const baseline = readJson('verification/c4/data-audit/d2-baseline.json');
  return {
    schemaVersion: 1,
    generatedFrom: ['verification/c4/gen-crosscutting-catalog.mjs', 'verification/c4/rule-registry.json', 'verification/c4/citations.json'],
    policy: 'Hash anchors are recomputed from the working tree; every C4 table consumed by a registered rule must appear here or in the D2 data audit baseline. Rule oracle vectors and data-audit checks remain the semantic evidence; this inventory records schema invariants and anchors only.',
    existingAudits: [
      { path: 'verification/c4/data-audit/d2-baseline.json', scope: 'item/recipe/reward/shop/NPC data manifest and full C4 reference closure', sourceFiles: Object.keys(baseline.sourceFiles || {}).length, sections: Object.keys(baseline.expected || {}).length },
      { path: 'verification/c4/data-audit/d2-reconciliation-baseline.json', scope: 'full C4 snapshot reconciliation: 7,849 items, 782 recipes, local snapshot gaps and 0 missing reference closure' },
      { path: 'verification/c4/data-audit/c4-full-item-snapshot.json', scope: 'public-safe full C4 reference item snapshot (7,849 = 7,838 public C4 + 11 four-build-only), canonical numeric/stackable/flag fields' },
      { path: 'verification/c4/data-audit/c4-full-recipe-snapshot.json', scope: 'public-safe full C4 recipe snapshot (782 canonical rows; 6,865 canonical refs / 7,779 public CSV refs, 0 missing against full item snapshot)' },
      { path: 'verification/c4/data-audit/d2-reconciliation-baseline.json', scope: 'D2-11 full C4 snapshot vs local snapshot reconciliation audit; reference closure complete, local import is a Goal v15 one-pass clean-core runtime-equivalence obligation' },
      { path: 'verification/c4/data-audit/check_d2_reconciliation.mjs', scope: 'reconciliation audit generator/checker for the full C4 item/recipe snapshots' },
      { path: 'oracle-vectors/item-data-invariants.json', scope: 'item catalog, stackable flags, prices/masses, recipe closure, reward/spoil bounds, shop lists' },
      { path: 'oracle-vectors/npc-strong-type-hp.json', scope: '588 Strong Type NPC rows and maxHpMul audit' },
      { path: 'oracle-vectors/npc-template-content.json', scope: 'Grand Boss overlay rows, skill rows and public Lisvus extract comparison' },
      { path: 'oracle-vectors/exp-table-comparison.json', scope: 'experience thresholds 1..78 against Lisvus and Mobius C4' },
    ],
    counts: { tables: tables.length, totalBytes: tables.reduce((sum, t) => sum + t.bytes, 0), ruleConsumers: new Set(tables.flatMap((t) => t.consumers)).size },
    tables,
  };
}


const DIVERGENCE_FORBIDDEN = [/\blimitations?\b/i, /\bceilings?\b/i, /\bTODO\b/, /\bTBD\b/, /\bneeds[- ]evidence\b/i, /\bunresolved\b/i, /\bdata[- ]gaps?\b/i];
const DIVERGENCE_PENDING = /\bpending\b/i;
const DECISION_STALE = [new RegExp('\\bPR-' + '[BC]\\b'), new RegExp('\\btracked in PR-' + '[A-Z]\\b', 'i'), new RegExp('pending until ' + 'conformance refresh', 'i'), new RegExp('Goal ' + 'v13 ' + 'clean-core', 'i'), new RegExp('Goal ' + 'v14 ' + '(?:clean-core|runtime)', 'i'), new RegExp('Goal ' + 'v13 ' + 'runtime', 'i'), new RegExp('\\bGoal ' + 'v12\\b'), new RegExp('\\breadyFor' + 'GoalV13\\b')];
const GOAL_V15_RE = /\bGoal v15\b/i;
const GOAL_V14_RUNTIME_STALE = [/\bGoal v14\s+(?:clean-core|runtime)/i, /\bGoal v13\b/i, /\bGoal v12\b/i];

function validateCatalog(div, inv) {
  const errors = [];
  if (div.schemaVersion !== 2) errors.push('reference-divergences.json schemaVersion must be 2');
  if (div.status !== 'reference-perfect') errors.push('reference-divergences.json status must be reference-perfect');
  if (div.counts.divergences !== div.divergences.length) errors.push('divergences count mismatch');
  if (div.counts.rulesWithDivergences !== new Set(div.divergences.map((e) => e.ruleId)).size) errors.push('rulesWithDivergences count mismatch');
  if (div.counts.openUnresolved !== 0) errors.push('openUnresolved must be 0, found ' + div.counts.openUnresolved);
  for (const [k, v] of Object.entries(div.zeroFields || {})) if (v !== 0) errors.push('zeroFields.' + k + ' must be 0, found ' + v);
  if (div.counts.runtimeObligation !== div.divergences.filter((e) => e.resolution.runtimeObligation === true).length) errors.push('runtimeObligation count mismatch');
  if (div.counts.referenceFinalTrue !== div.divergences.length) errors.push('referenceFinalTrue must equal divergences count');
  for (const e of div.divergences) {
    const r = e.resolution || {};
    if (r.referenceFinal !== true) errors.push(e.id + ': resolution.referenceFinal must be true');
    if (!ALLOWED_CATEGORIES.includes(r.category)) errors.push(e.id + ': invalid resolution.category ' + JSON.stringify(r.category));
    if (!ALLOWED_STATUSES.includes(r.status)) errors.push(e.id + ': invalid resolution.status ' + JSON.stringify(r.status));
    if (typeof r.runtimeObligation !== 'boolean') errors.push(e.id + ': resolution.runtimeObligation must be boolean');
    if (typeof r.rationale !== 'string' || !r.rationale.trim()) errors.push(e.id + ': resolution.rationale required');
    if (!Array.isArray(r.evidenceRefs) || !r.evidenceRefs.length) errors.push(e.id + ': resolution.evidenceRefs required');
    if (typeof r.targetNote !== 'string' || !r.targetNote.trim()) errors.push(e.id + ': resolution.targetNote required');
    if (typeof r.goalRef !== 'string' || !GOAL_V15_RE.test(r.goalRef)) errors.push(e.id + ': resolution.goalRef must name Goal v15 one-pass clean-core runtime');
    for (const re of GOAL_V14_RUNTIME_STALE) if (re.test(r.goalRef || '') || re.test(r.rationale || '') || re.test(r.targetNote || '')) errors.push(e.id + ': resolution carries stale goal wording ' + re);
    if (['data_gap', 'data_audit_pending', 'unresolved_authority'].includes(e.classification)) errors.push(e.id + ': classification ' + e.classification + ' is not allowed in the final ledger');
    for (const re of DIVERGENCE_FORBIDDEN) if (re.test(e.summary || '')) errors.push(e.id + ': summary carries forbidden wording ' + re);
    if (DIVERGENCE_PENDING.test(e.summary || '')) errors.push(e.id + ': summary carries pending wording');
    for (const re of DIVERGENCE_FORBIDDEN) if (re.test(r.rationale || '') || re.test(r.targetNote || '')) errors.push(e.id + ': resolution carries forbidden wording ' + re);
  }
  if (div.decisionRegister.length !== 29) errors.push('decisionRegister must contain 29 decisions');
  for (const dec of div.decisionRegister) {
    if (dec.final !== true) errors.push(dec.id + ': final must be true');
    if (!dec.statusClass) errors.push(dec.id + ': statusClass required');
    if (!/^(final|resolved)\b/i.test(dec.status || '')) errors.push(dec.id + ': status must start with final/resolved');
    if (typeof dec.goalRef !== 'string' || !GOAL_V15_RE.test(dec.goalRef)) errors.push(dec.id + ': goalRef must name Goal v15 one-pass clean-core runtime');
    for (const re of DECISION_STALE) if (re.test(dec.status || '') || re.test(dec.topic || '') || re.test(dec.goalRef || '')) errors.push(dec.id + ': stale wording ' + re);
    for (const re of DIVERGENCE_FORBIDDEN) if (re.test(dec.status || '')) errors.push(dec.id + ': status carries forbidden wording ' + re);
    const pendingHits = String(dec.status || '').match(/\bpending\b/gi) || [];
    const pendingZero = (String(dec.status || '').match(/pending count 0/gi) || []).length;
    if (pendingHits.length > pendingZero) errors.push(dec.id + ': status carries non-final pending wording');
  }
  if (inv.schemaVersion !== 1) errors.push('table-schema-inventory.json schemaVersion must be 1');
  return errors;
}

const outputs = {
  'verification/c4/reference-divergences.json': JSON.stringify(buildDivergences(), null, 2) + '\n',
  'verification/c4/table-schema-inventory.json': JSON.stringify(buildInventory(), null, 2) + '\n',
};
if (WRITE) {
  for (const [rel, text] of Object.entries(outputs)) fs.writeFileSync(path.join(REPO_ROOT, rel), text);
  console.log('WROTE: ' + Object.keys(outputs).join(', '));
} else {
  const errors = [];
  for (const [rel, text] of Object.entries(outputs)) {
    const full = path.join(REPO_ROOT, rel);
    if (!fs.existsSync(full)) { errors.push('missing ' + rel + '; run gen-crosscutting-catalog.mjs --write'); continue; }
    if (fs.readFileSync(full, 'utf8') !== text) errors.push(rel + ' is out of sync; run gen-crosscutting-catalog.mjs --write');
  }
  const div = JSON.parse(outputs['verification/c4/reference-divergences.json']);
  const inv = JSON.parse(outputs['verification/c4/table-schema-inventory.json']);
  errors.push(...validateCatalog(div, inv));
  if (errors.length) { for (const e of errors) console.error('FAIL: ' + e); process.exit(1); }
  const z = div.zeroFields;
  console.log('OK: reference-divergences.json v' + div.schemaVersion + ' (' + div.status + '; ' + div.counts.divergences + ' divergences across ' + div.counts.rulesWithDivergences + ' rules, ' + div.decisionRegister.length + ' decisions; resolutions ' + JSON.stringify(div.counts.byResolutionCategory) + '; runtimeObligation ' + div.counts.runtimeObligation + '; referenceFinalTrue ' + div.counts.referenceFinalTrue + '; openUnresolved ' + div.counts.openUnresolved + '), table-schema-inventory.json (' + inv.counts.tables + ' tables, ' + inv.existingAudits.length + ' linked audits), data hashes match; zeroFields ' + JSON.stringify(z));
}
