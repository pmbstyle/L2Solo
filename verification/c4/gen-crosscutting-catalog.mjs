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
  {"id":"DEC-1","topic":"Over-cap character policy: preserve vs clamp to effective cap","ruleIds":["progression.overcap_policy"],"issue":null,"status":"documented L2Solo extension; C4 has no contentCap; expanded to kill/party/quest award paths and resurrection level-resolution inconsistency; vectors annotate currentL2SoloBehavior"},
  {"id":"DEC-2","topic":"Preset parser extension xN vs x1/x10/x50 (G-07) and QA env override","ruleIds":["rates.preset_normalization","rates.progression_profile"],"issue":null,"status":"documented intentional native QA extension; standard presets identical; L2NODE_PROGRESSION_RATE is JS QA-only and stripped by the launcher"},
  {"id":"DEC-3","topic":"C4 non-karma NPC-killer death item-drop branch (PlayerRateDrop)","ruleIds":["death.npc_kill_item_drop"],"issue":"https://github.com/TON14/L2Solo/issues/342","status":"open product decision; reference vectors only, runtime absent"},
  {"id":"DEC-4","topic":"Pet death penalty zone exemption and penalty model (R9)","ruleIds":["pet.death_loss"],"issue":"https://github.com/TON14/L2Solo/issues/322","status":"zone exemption confirmed for Lisvus (!PVP && !SIEGE); Mobius uses (!PVP || SIEGE) and a 30% penalty factor while Lisvus marks its linear penalty TODO; formula authority remains explicitly open under DEC-4/DEC-22"},
  {"id":"DEC-5","topic":"Command-channel/raid-group reward scope","ruleIds":["party.group_scope"],"issue":null,"status":"negative scope rule; no command-channel or raid-group reward feature exists"},
  {"id":"DEC-6","topic":"PvP flag duration 15 s vs Lisvus 40 s / 20 s","ruleIds":["pvp.kill_tally"],"issue":"https://github.com/TON14/L2Solo/issues/332","status":"intentional L2Solo divergence recorded"},
  {"id":"DEC-7","topic":"Pet damage-share/level-penalty/reward pipeline policy vs public emulator models","ruleIds":["pet.damage_share","pet.level_penalty","pet.reward_pipeline","servitor.exp_penalty","pet.owner_share","pet.xp_rates_and_caps"],"issue":"https://github.com/TON14/L2Solo/issues/322","status":"L2Solo policy: per-pet damage shares and diff>5/diff>8 table are approximations; public emulators use generic level gap, owner_exp_taken/get_exp_type tables, EXP-only solo servitor penalty (EXP+SP in party); runtime absent"},
  {"id":"DEC-8","topic":"f64 bit-level / interval error-bound model for runtime formulas","ruleIds":["math.f64_rounding"],"issue":"https://github.com/TON14/L2Solo/issues/287","status":"tested-only per f64 policy; exact rational model proved"},
  {"id":"DEC-9","topic":"Authority order and emulator disagreements (C4 public > Lisvus/Mobius > pre-cutover JS)","ruleIds":[],"issue":null,"status":"policy; per-rule divergences are recorded below"},
  {"id":"DEC-10","topic":"PK-drop non-droppable item list and item taxonomy (D2)","ruleIds":["death.karma_item_drop"],"issue":"https://github.com/TON14/L2Solo/issues/295","status":"D2 cross-link; fixed native exclusions narrower than Lisvus list"},
  {"id":"DEC-11","topic":"Clan quest SP (Q501 floor / Q503 round) and clan-level SP spend absent from runtime","ruleIds":["quest.clan_sp_reward"],"issue":"https://github.com/TON14/L2Solo/issues/292","status":"runtime gap; pure constants and vectors exist"},
  {"id":"DEC-12","topic":"Party bonus table: internal reference review 10 entries ending 1.72 vs Lisvus/JS 1.71 and Mobius 8 entries 1.67","ruleIds":["exp.party_bonus_table"],"issue":null,"owner":"lead","status":"internal reference review decision (not a public citation; four-build cross-check): 10-entry table index 0..9 = [1.0,1.0,1.3,1.39,1.5,1.54,1.58,1.63,1.67,1.72]; eligible counts 1..9 use partyexprate*table[index]; empty or eligibleCount>9 falls back to exactly 1.0 without partyexprate; public Lisvus/JS 1.71 and Mobius 1.67 recorded; v2.1 model/vectors applied and final in conformance (D-08; pending count 0); frozen runtime 1.71/2500/cutoff+round remains a clean-core follow-up."},
  {"id":"DEC-13","topic":"Party reward radius/ownership decision (v2.1 strict 3-D 1500 kill reward range; quest credit 2500/400 kept separate)","ruleIds":["party.reward_scope"],"issue":"https://github.com/TON14/L2Solo/issues/363","owner":"lead","status":"resolved reference/internal decision (not a public citation; four-build cross-check): internal reference review adopts strict 3-D range 1500 (dx^2+dy^2+dz^2 < 1500^2) for EXP/SP kill rewards; public references Lisvus 1600 attackable/1400 loot plus 1600 quest and Mobius 1500 3-D are recorded; frozen L2Solo runtime 2500 2-D and 400 height remain a recorded divergence, while party quest kill-credit keeps its separate 2-D 2500/400 gate unchanged; v2.1 model/vectors applied and final in conformance (D-08; pending count 0); frozen runtime remains a clean-core follow-up."},
  {"id":"DEC-14","topic":"Manual player clan-war member minimum (R-D6-2: manual exemption vs 15-member minimum)","ruleIds":["clan_war.declaration_requirements"],"issue":"https://github.com/TON14/L2Solo/issues/364","owner":"lead","status":"resolved: public C4 patch notes, client string 1564 and both pinned emulators require clan level >= 3 and >= 15 members for manual declarations too; target threshold is waived only when the target already declared war on the declarer (return declaration); max 30 outgoing wars; admin switch can disable the member-count check; the manual exemption in vectors/CLAN_WARS.md is non-C4 and needs a follow-up vector/spec update"},
  {"id":"DEC-15","topic":"Automatic clan-war duration/redeclare cooldown (R-D6-3)","ruleIds":["clan_war.period_and_cooldown"],"issue":"https://github.com/TON14/L2Solo/issues/364","owner":"lead","status":"partially resolved (D-03 revision): the public Gamechosis C4 clan-wars guide and C4 client strings 245/247/628 (mobius-system-messages) support a 5-day restriction on declaring new wars after war end/refusal; canonical C4 rule = 5 days; internal reference review (not public proof) observed a 24-hour default war timeout and no server-enforced 5-day check, treated as an implementation difference with the enforcement mechanism (client/DB/server) open; bot timers are simulation policy"},
  {"id":"DEC-16","topic":"Alliance size cap (R-D6-4: public sources disagree 3/5/12)","ruleIds":["alliance.management"],"issue":"https://github.com/TON14/L2Solo/issues/364","owner":"lead","status":"open authority decision; no alliance management or cap enforced in pre-cutover JS or native"},
  {"id":"DEC-17","topic":"D4 geodata/planner/wish prototype boundary scoping (no standalone issue)","ruleIds":["prototype.geodata_model"],"issue":null,"owner":"lead","status":"scoping decision; promoted geodata integer components are modeled-invariant/proven, planner/wish/bot prototypes are out-of-scope boundaries; related runtime gaps tracked by issues 296/357/356/323/324; DEC-17 records the no-issue boundary row"},
  {"id":"DEC-18","topic":"Death EXP-loss formula and death-penalty model: internal reference review adopts linear taper, enemy/war quartering and retires 10/7/4","ruleIds":["death.exp_loss_brackets","death.lucky_protection"],"issue":"https://github.com/TON14/L2Solo/issues/295","owner":"lead","status":"internal reference review decision (not a public citation; four-build cross-check; provisional medium-high): percent = max(4, 10 - (level-1)/8) of the current-level EXP span (halfBps = max(800, 2000-25*(level-1)), integer truncation normal /20000 and quarter /80000); an enemy/war relation in either direction (outgoing || incoming || real-enemy || victim flags) or festival quarters to 25%; same pledge/alliance is friendly and does not quarter; gated peaceCell zero only when enemy relation && peaceCell; special-zone rational multiplier; global [event] dontDecexp skips; Lucky level<5 && knowsLuckySkill (second user-info counter info+0x1cc meaning open); 10/7/4 retired; v2.1 model/vectors applied and final in conformance (D-01; pending count 0); frozen runtime/context wiring keeps the legacy 10/7/4 model and remains a clean-core follow-up."},
  {"id":"DEC-19","topic":"expMul/rExp scope: L2Solo EXP-only vs public emulator EXP+SP","ruleIds":["exp.exp_mul_application"],"issue":null,"owner":"lead","status":"resolved reference/internal: Lisvus, Mobius, NodeL2 and internal reference review apply the rate/EXPSP_RATE multiplier to both EXP and SP (C4 Grade Penalty 4267 is the rExp source); L2Solo EXP-only scaling is a parity divergence with a clean-core runtime parity follow-up outside this evidence PR"},
  {"id":"DEC-20","topic":"Clan hall auction: 10% tax/lockout/min-bid canonical vs protected-reserve policy; rent schedule resolved at data level","ruleIds":["clan_hall.auction_and_rent"],"issue":"https://github.com/TON14/L2Solo/issues/349","owner":"lead","status":"confirmed by public emulators, C4 pages and internal reference review: 10% manual bid-cancel tax (automatic cancel 0), 10% sale tax, no system protected-reserve floor, 7-day sale-cancel lockout, seller-set min bid; protected reserve is L2Solo simulation policy; public C4 DB resolves the per-hall rent schedule at data level (grade C Dion 8,000,000/500,000/200,000; grade B Gludio 20,000,000/1,000,000/500,000; grade A Giran 50,000,000/1,500,000/1,000,000 auction base/security deposit/weekly rent; per-hall data, not a formula); remaining auction-round/deposit edge details remain open"},
  {"id":"DEC-21","topic":"Manor treasury direction/accounting, 5% commission, 10% crop reduction and sow chance","ruleIds":["manor.order_and_trade","manor.sow_chance"],"issue":"https://github.com/TON14/L2Solo/issues/348","owner":"lead","status":"direction confirmed: seed sales credit treasury, crop procurement debits treasury, unspent reserve credited back; pre-cutover JS debit sign is correct; 5% commission on crop sale and 10% crop-count reduction (90% transfer) confirmed; C4 reservation/refund schedule and JS per-sale/no-fee/100%-harvest differences recorded as policy; manor sow chance resolved publicly: base 90/20, -5 per target level outside seed +/-5, -5 per level beyond |player-target|-5, floor 1% (Czech C4 manor guide + Mobius C4 Sow.calcSuccess); Lisvus flat -5 and stale pre-cutover JS annotated; runtime absent (issue 348)"},
  {"id":"DEC-22","topic":"Pet owner-share and pet death-penalty model (partial; authority open)","ruleIds":["pet.owner_share","pet.death_loss","pet.damage_share","pet.level_penalty","pet.reward_pipeline","pet.xp_rates_and_caps"],"issue":"https://github.com/TON14/L2Solo/issues/322","owner":"lead","status":"partially answered; open: internal reference review: C4 reference data get_exp_type defines owner-retained % (Sin Eater 0, baby pets 70 L1-19 / 90 L20+, normal pets/hatchlings/striders/wyvern -1 sentinel); Mobius C4 and Lisvus agree on Sin Eater and baby bands (Mobius adds 95 L50+) but disagree on normal pets (Mobius Wolf owner 73%/pet 27% vs Lisvus pet 10%), and -1 semantics remain open; pet death: Mobius C4 30%-of-linear round(delta*(6.5-0.07L)*0.3/100) with !PVP||SIEGE vs Lisvus un-scaled TODO with !PVP&&!SIEGE (current vectors follow Lisvus un-scaled), internal reference review found no death/restore table, skill 2179 restores 100% (effect param 200); formula/zone/normal-pet share remain open; no silent resolution"},
  {"id":"DEC-23","topic":"Weight penalty thresholds, Lv3-4 regen, combat mute and Lv4 wire run-speed","ruleIds":["inventory.weight_limit_and_penalty"],"issue":"https://github.com/TON14/L2Solo/issues/340","owner":"lead","status":"partially answered; open: C4 client pages/emulator XML show skill 4270 has four passive levels with no effect body; C4 client descriptions and both emulators give cut-points 50% / 66.6% / 80% / 100% with Lv3 quest suspension and Lv4 move/quest suspension; emulators give regen 50% all grades, runSpd 100/100/50/50/0, no physical/magic mute in 4270 and overloaded >=100% action block; current JS/C4Spec 10% regen at Lv3-4 and Lv3 physical/magic mute are L2Solo-derived and uncorroborated; 82% attack/cast block is later-chronicle, not C4; exact regen/mute/quest behavior needs binary RE; runtime gap remains"},
  {"id":"DEC-24","topic":"Combat failure/minimum ordering, C4 dispel effect model and Magic Paralyze data","ruleIds":["damage.magic_formula","damage.rounding_and_minimum","magic.resist_outcome","magic.success_rate","hit.shield_block","skill.cleanse_cancel_bane","sa.weapon_procs"],"issue":"https://github.com/TON14/L2Solo/issues/330","owner":"lead","status":"emulator consensus and public C4 l2hub effect data recorded: resisted magic = 1, min 1 physical/blow, magic crit only on full success, ignore levelDepend in magic failure roll, block-first shield order, Purify/Cancel/Bane public thresholds/rates; JS/native divergences remain under their runtime issues; internal reference review of C4 data for weapon SA 3075/3079 (Magic Paralyze): p_block_act paralyze, activate_rate 20, lv_bonus_rate 1, abnormal_time 120 s (unit-calibrated; lineage2wiki C4 mirror lists Abnormal Time 120 / Activate Rate 20 / P Block Act); C4 item data + Mobius C4 item XML bind 5639 -> 3075-1 5%, 6315/7718 -> 3079-3 5%; 15 s remains the current L2Solo compatibility policy, Mobius C4 30 s is an outlier (other chronicle/emulator values vary); data/runtime adoption open under issue #329"},
  {"id":"DEC-25","topic":"Party model correction (D-08): strict 3-D 1500, 10-entry bonus table, >=20 bonus-only exclusion, pool-before-bonus truncation+remainder, post-share order","ruleIds":["party.reward_scope","exp.party_bonus_table","exp.party_valid_cutoff","exp.party_shares"],"issue":"https://github.com/TON14/L2Solo/issues/363","owner":"lead","status":"internal reference review decision (not a public citation; four-build cross-check): strict 3-D range 1500; 10-entry bonus table index 0..9 ending at 1.72; no marginal/sqLevel cutoff; members >=20 levels below the top are excluded from the bonus count only and remain in level^2 weights/shares/remainder; pool = (partyDamage/totalDamage)*base with bonus NOT in pool; per-member truncation plus one-unit random remainder from trunc(pool) (EXP/SP independently; bonus>1 can yield remainder 0 and total>pool); post-share per-member gap -> EXP-only overhit -> exprate/spRate -> expMul nested truncations; quest kill-credit keeps 2-D 2500/400 unchanged; v2.1 model/vectors applied and final in conformance (D-08; pending count 0); frozen runtime 1.71/2500/cutoff+round remains a clean-core follow-up."},
  {"id":"DEC-26","topic":"Death penalty model correction (D-01): linear taper replaces retired 10/7/4 brackets","ruleIds":["death.exp_loss_brackets","death.lucky_protection"],"issue":"https://github.com/TON14/L2Solo/issues/295","owner":"lead","status":"internal reference review decision (not a public citation; four-build cross-check): replace 10/7/4 brackets with max(4%, 10% - 0.125%*(level-1)) of current-level EXP span and truncation; enemy/war either-direction relation (or festival) quarters to 25%, same pledge/alliance is friendly, gated enemy peaceCell zero, special-zone rational multiplier, [event] dontDecexp skip, Lucky <5 && knows (counter caveat); C4Spec/DeathPenalty/Clan, proofs, oracle vectors and registry/depth applied; D-01 is final in conformance (pending count 0); frozen runtime/context wiring keeps the legacy 10/7/4 model and remains a clean-core follow-up."},
  {"id":"DEC-27","topic":"Overhit bonus formula family and open rounding/order (D-09)","ruleIds":["exp.overhit_bonus"],"issue":"https://github.com/TON14/L2Solo/issues/361","owner":"lead","status":"internal reference review (not a public citation) confirms the EXP-only double multiplier is stored 1 + min(0.25, overkill/maxHP) (cap 1.25, hit type 7, preserved on the killed creature) and apply it inside nested truncations (internal double-then-truncate); public C4 data has no rounding rule and public emulators round half-up (Lisvus truncates base then rounds bonus; Mobius rounds total/per member); pre-cutover JS/current vectors encode Math.round on the bonus; rounding/order remains explicitly open; current Math.round model stays provisional"},
  {"id":"DEC-28","topic":"Strong Type public C4 resolution (4303=2x, 4304=3x, 4311=1/2; family 4302-4311)","ruleIds":["exp.strong_type_reward","npc.strong_type_max_hp"],"issue":null,"owner":"lead","status":"resolved publicly (2026-12-17): lineage2wiki C4 skill pages document Strong Type 4303 = 2x HP, 4304 = 3x HP and Feeble Type 4311 = 1/2 HP; l2hub covers the 4302-4311 family and the l2get page confirms 4303 = 2x HP; the existing public/emulator-backed model matches and is retained; internal naming-scan limitation closed (D-10); no model change"},
  {"id":"DEC-29","topic":"Second-class / class-transfer quest reward values resolved (Q215/Q216/Q402)","ruleIds":["quest.authored_reward_data"],"issue":"https://github.com/TON14/L2Solo/issues/335","owner":"lead","status":"resolved publicly (2026-12-17): Q215 77,382 EXP / 16,000 SP; Q216 80,993 EXP / 12,250 SP; Q402 3,200 EXP and SP 1,500 + 1,920 per extra coin for 3..6 Coins of Lords (1,500/3,420/5,340/7,260; max 7,260) plus Sword of Ritual item 1161; old l2hub 31,000/3,700 (Q215) and 32,000/3,900 (Q216) pages are pre-patch/legacy; the v2.1 model/vector correction applies Q402 (item 1161), while the l2-quest-core runtime Q402 zero-EXP/SP path remains a clean-core follow-up (D-11)"},
];
function buildDivergences() {
  const entries = [];
  for (const rule of registry.rules) {
    (rule.knownDivergences || []).forEach((d, index) => {
      entries.push({
        id: rule.id + '#' + (index + 1),
        ruleId: rule.id,
        domain: rule.domain,
        classification: d.classification || 'reference_divergence',
        severity: d.severity || 'low',
        summary: d.summary || '',
        citations: (d.citations && d.citations.length) ? d.citations : (rule.citationIds || []),
        canonicalOutcome: rule.oracleVectors || [],
        gapStatus: rule.gapStatus,
        issue: rule.issue || null,
      });
    });
  }
  return {
    schemaVersion: 1,
    generatedFrom: ['verification/c4/rule-registry.json', 'verification/c4/citations.json'],
    authorityOrder: registry.authorityOrder,
    policy: 'Per-rule oracle vectors encode the canonical outcome; reference emulator disagreements are recorded rather than silently merged. The C4/Lisvus canonical rule wins where a public emulator diverges from the C4 rule set. Each entry carries the rule-level citationIds when the divergence has no specific per-divergence citations.',
    decisionRegister,
    counts: { rules: registry.rules.length, rulesWithDivergences: new Set(entries.map((e) => e.ruleId)).size, divergences: entries.length, byClassification: entries.reduce((acc, e) => { acc[e.classification] = (acc[e.classification] || 0) + 1; return acc; }, {}) },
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
  { path: 'data/Recipes/recipes.csv', consumers: ['craft.recipe_data'], invariants: ['782 recipe rows (681 dwarven, 101 common)', '133 recipes reference 179 distinct missing ids in 634 references (known D2 gap #318)', '1 duplicate scroll mapping, 0 duplicate recipe ids'], evidence: ['oracle-vectors/item-data-invariants.json','data-audit/d2-baseline.json'], citationIds: ['l2solo-data-recipes-csv'] },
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
      { path: 'verification/c4/data-audit/d2-baseline.json', scope: 'item/recipe/reward/shop/NPC data manifest', sourceFiles: Object.keys(baseline.sourceFiles || {}).length, sections: Object.keys(baseline.expected || {}).length },
      { path: 'oracle-vectors/item-data-invariants.json', scope: 'item catalog, stackable flags, prices/masses, recipe closure, reward/spoil bounds, shop lists' },
      { path: 'oracle-vectors/npc-strong-type-hp.json', scope: '588 Strong Type NPC rows and maxHpMul audit' },
      { path: 'oracle-vectors/npc-template-content.json', scope: 'Grand Boss overlay rows, skill rows and public Lisvus extract comparison' },
      { path: 'oracle-vectors/exp-table-comparison.json', scope: 'experience thresholds 1..78 against Lisvus and Mobius C4' },
    ],
    counts: { tables: tables.length, totalBytes: tables.reduce((sum, t) => sum + t.bytes, 0), ruleConsumers: new Set(tables.flatMap((t) => t.consumers)).size },
    tables,
  };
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
  if (errors.length) { console.error('FAIL: ' + errors.join('; ')); process.exit(1); }
  const div = JSON.parse(outputs['verification/c4/reference-divergences.json']);
  const inv = JSON.parse(outputs['verification/c4/table-schema-inventory.json']);
  console.log('OK: reference-divergences.json (' + div.counts.divergences + ' divergences across ' + div.counts.rulesWithDivergences + ' rules, ' + div.decisionRegister.length + ' decisions), table-schema-inventory.json (' + inv.counts.tables + ' tables, ' + inv.existingAudits.length + ' linked audits), data hashes match');
}
