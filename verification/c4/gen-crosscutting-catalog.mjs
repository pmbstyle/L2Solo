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
  { id: 'DEC-1', topic: 'Over-cap character policy: preserve vs clamp to effective cap', ruleIds: ['progression.overcap_policy'], issue: null, status: 'documented L2Solo extension; C4 has no contentCap; expanded to kill/party/quest award paths and resurrection level-resolution inconsistency; vectors annotate currentL2SoloBehavior' },
  { id: 'DEC-2', topic: 'Preset parser extension xN vs x1/x10/x50 (G-07) and QA env override', ruleIds: ['rates.preset_normalization', 'rates.progression_profile'], issue: null, status: 'documented intentional native QA extension; standard presets identical; L2NODE_PROGRESSION_RATE is JS QA-only and stripped by the launcher' },
  { id: 'DEC-3', topic: 'C4 non-karma NPC-killer death item-drop branch (PlayerRateDrop)', ruleIds: ['death.npc_kill_item_drop'], issue: 'https://github.com/TON14/L2Solo/issues/342', status: 'open product decision; reference vectors only, runtime absent' },
  { id: 'DEC-4', topic: 'Pet death penalty zone exemption and penalty model (R9: JS unconditional vs public emulator PvP/Siege rules)', ruleIds: ['pet.death_loss'], issue: 'https://github.com/TON14/L2Solo/issues/322', status: 'zone exemption confirmed for Lisvus (!PVP && !SIEGE); Mobius uses (!PVP || SIEGE) and a 30% penalty factor while Lisvus marks its linear penalty TODO; canonical vectors keep the zone exemption and the penalty-factor question stays open' },
  { id: 'DEC-5', topic: 'Command-channel/raid-group reward scope', ruleIds: ['party.group_scope'], issue: null, status: 'negative scope rule; no command-channel or raid-group reward feature exists' },
  { id: 'DEC-6', topic: 'PvP flag duration 15 s vs Lisvus 40 s / 20 s', ruleIds: ['pvp.kill_tally'], issue: 'https://github.com/TON14/L2Solo/issues/332', status: 'intentional L2Solo divergence recorded' },
  { id: 'DEC-7', topic: 'Pet damage-share/level-penalty/reward pipeline policy vs public emulator models', ruleIds: ['pet.damage_share', 'pet.level_penalty', 'pet.reward_pipeline', 'servitor.exp_penalty', 'pet.owner_share', 'pet.xp_rates_and_caps'], issue: 'https://github.com/TON14/L2Solo/issues/322', status: 'L2Solo policy: per-pet damage shares and diff>5/diff>8 table are approximations; public emulators use generic level gap, owner_exp_taken/get_exp_type tables, EXP-only solo servitor penalty (EXP+SP in party); runtime absent' },
  { id: 'DEC-8', topic: 'f64 bit-level / interval error-bound model for runtime formulas', ruleIds: ['math.f64_rounding'], issue: 'https://github.com/TON14/L2Solo/issues/287', status: 'tested-only per f64 policy; exact rational model proved' },
  { id: 'DEC-9', topic: 'Authority order and emulator disagreements (C4 public > Lisvus/Mobius > pre-cutover JS)', ruleIds: [], issue: null, status: 'policy; per-rule divergences are recorded below' },
  { id: 'DEC-10', topic: 'PK-drop non-droppable item list and item taxonomy (D2)', ruleIds: ['death.karma_item_drop'], issue: 'https://github.com/TON14/L2Solo/issues/295', status: 'D2 cross-link; fixed native exclusions narrower than Lisvus list' },
  { id: 'DEC-11', topic: 'Clan quest SP (Q501 floor / Q503 round) and clan-level SP spend absent from runtime', ruleIds: ['quest.clan_sp_reward'], issue: 'https://github.com/TON14/L2Solo/issues/292', status: 'runtime gap; pure constants and vectors exist' },
  { id: 'DEC-12', topic: 'Party bonus table 9 entries vs Mobius 8 entries', ruleIds: ['exp.party_bonus_table'], issue: null, status: 'Lisvus/JS 9-entry table canonical; Mobius divergence recorded' },
  { id: 'DEC-13', topic: 'Party reward radius/ownership decision (R4: 2500 2-D / 400 height vs public 3-D radii)', ruleIds: ['party.reward_scope'], issue: 'https://github.com/TON14/L2Solo/issues/363', owner: 'lead', status: 'open authority/ownership decision; current vectors encode 2500 2-D and 400 height; Lisvus 1600 attackable / 1400 loot / 1600 quest (3-D with collision radii) and Mobius 1500 3-D recorded; 2500 2-D is an L2Solo extension; D1 owns the formula decision, D5 owns the row' },
  { id: 'DEC-14', topic: 'Manual player clan-war member minimum (R-D6-2: manual exemption vs 15-member minimum)', ruleIds: ['clan_war.declaration_requirements'], issue: 'https://github.com/TON14/L2Solo/issues/364', owner: 'lead', status: 'resolved: public C4 patch notes, client string 1564 and both pinned emulators require clan level >= 3 and >= 15 members for manual declarations too; target member minimum is waived only on a return declaration (Mobius); outgoing cap 30; the manual exemption in vectors/CLAN_WARS.md is non-C4 and needs a follow-up vector/spec update' },
  { id: 'DEC-15', topic: 'Automatic clan-war duration/redeclare cooldown (R-D6-3)', ruleIds: ['clan_war.period_and_cooldown'], issue: 'https://github.com/TON14/L2Solo/issues/364', owner: 'lead', status: 'partially resolved: no automatic expiry in pinned emulators; C4 client strings 245/247/628 state a 5-day re-declaration restriction; enforcement mechanism remains an open question; bot timers (1 h quiet withdraw, 6 h redeclare, 15 min operation) are simulation policy' },
  { id: 'DEC-16', topic: 'Alliance size cap (R-D6-4: public sources disagree 3/5/12)', ruleIds: ['alliance.management'], issue: 'https://github.com/TON14/L2Solo/issues/364', owner: 'lead', status: 'open authority decision; no alliance management or cap enforced in pre-cutover JS or native' },
  { id: 'DEC-17', topic: 'D4 geodata/planner/wish prototype boundary scoping (no standalone issue)', ruleIds: ['prototype.geodata_model'], issue: null, owner: 'lead', status: 'scoping decision; promoted geodata integer components are modeled-invariant/proven, planner/wish/bot prototypes are out-of-scope boundaries; related runtime gaps tracked by issues 296/357/356/323/324; DEC-17 records the no-issue boundary row' },
  { id: 'DEC-18', topic: 'Death EXP-loss formula: 10/7/4 brackets vs public emulator models', ruleIds: ['death.exp_loss_brackets'], issue: 'https://github.com/TON14/L2Solo/issues/295', owner: 'lead', status: 'open authority decision; 10/7/4 brackets lack a public citation; pinned public emulators disagree (Lisvus linear taper -0.07*level+6.5; Mobius per-level gradient 10% falling to 4%, levels 76-78 2.5/2/1.5); internal review supports a linear taper; oracle vectors remain provisional pending a retail tie-break' },
  { id: 'DEC-19', topic: 'expMul/rExp scope: L2Solo EXP-only vs public emulator EXP+SP', ruleIds: ['exp.exp_mul_application'], issue: null, owner: 'lead', status: 'resolved reference: Lisvus, Mobius and NodeL2 apply the rate/EXPSP_RATE multiplier to both EXP and SP (C4 Grade Penalty 4267 is the rExp source); L2Solo EXP-only scaling is a parity divergence; runtime fix is tracked outside this evidence track' },
  { id: 'DEC-20', topic: 'Clan hall auction: 10% fee/deposit/7-day round canonical vs 1-day round/protected reserve policy', ruleIds: ['clan_hall.auction_and_rent'], issue: 'https://github.com/TON14/L2Solo/issues/349', owner: 'lead', status: '10% transaction tax, listing deposit, 7-day NPC auction round, 1/3/7-day seller listings, 7-day cancel block and weekly rent/repossession are public-reference confirmed; 1-day JS round and autonomous protected-reserve policy are L2Solo simulation policy' },
  { id: 'DEC-21', topic: 'Manor treasury reservation/refund accounting, 5% fee and 90% harvest', ruleIds: ['manor.order_and_trade', 'manor.sow_chance'], issue: 'https://github.com/TON14/L2Solo/issues/348', owner: 'lead', status: 'direction confirmed: seed sales credit treasury, crop procurement debits treasury, unspent reserved amount credited back; pre-cutover JS debit sign is correct; C4 06:00 reserve/20:00 refund, 5% cross-territory commission, 90% mature-crop transfer vs JS per-sale/no-fee/100%-harvest policy; per-level sow -5 stays provisional pending retail tie-break' },
  { id: 'DEC-22', topic: 'Pet owner-share and pet death-penalty model', ruleIds: ['pet.owner_share', 'pet.death_loss', 'pet.damage_share', 'pet.level_penalty', 'pet.reward_pipeline', 'pet.xp_rates_and_caps'], issue: 'https://github.com/TON14/L2Solo/issues/322', owner: 'lead', status: 'public references disagree: Lisvus owner_exp_taken (0.1 general, babies 0.3 L1-19 then 0.1, Sin Eater 1.0); Mobius per-level get_exp_type; pre-cutover JS partial table plus damage-share is a third model; pet death penalty Mobius 30% factor and zone variant vs Lisvus linear TODO; runtime absent' },
  { id: 'DEC-23', topic: 'Weight penalty Lv3-4 regen, combat mute and Lv4 wire run-speed', ruleIds: ['inventory.weight_limit_and_penalty'], issue: 'https://github.com/TON14/L2Solo/issues/340', owner: 'lead', status: 'public emulators give run speed 100/100/50/50/0 and regeneration 50% at all four grades with no combat mute in skill 4270 XML; pre-cutover JS/C4Spec uses 10% regen at Lv3-4 and physical/magic mute; decide parity vs policy; runtime gap remains' },
  { id: 'DEC-24', topic: 'Combat failure/minimum ordering and C4 dispel effect model', ruleIds: ['damage.magic_formula', 'damage.rounding_and_minimum', 'magic.resist_outcome', 'magic.success_rate', 'hit.shield_block', 'skill.cleanse_cancel_bane'], issue: 'https://github.com/TON14/L2Solo/issues/330', owner: 'lead', status: 'emulator consensus and public C4 l2hub effect data recorded: resisted magic = 1, min 1 physical/blow, magic crit only on full success, ignore levelDepend in magic failure roll, block-first shield order, Purify/Cancel/Bane public thresholds/rates; JS/native divergences remain under their runtime issues' },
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
