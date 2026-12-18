#!/usr/bin/env node
// Read-only D2-11 full C4 reconciliation audit and baseline gate.
// Open issue: https://github.com/TON14/L2Solo/issues/318 (local data import/loading is a Goal v15 one-pass clean-core runtime-equivalence obligation).
//
// The script reads the public-safe full C4 snapshots under verification/c4/data-audit/
// (c4-full-item-snapshot.json, c4-full-recipe-snapshot.json) plus repository data and
// verification files. It never writes data, snapshots or baseline files: any drift fails
// so changes are reviewed explicitly. `--emit-baseline` prints a refreshed baseline document
// to stdout; redirect it only after reviewing the change.
//
// Usage (run from the repository root; project Node v22.23.0):
//   node verification/c4/data-audit/check_d2_reconciliation.mjs --check
//   node verification/c4/data-audit/check_d2_reconciliation.mjs --json
//   node verification/c4/data-audit/check_d2_reconciliation.mjs --emit-baseline

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { collectD2Audit, parseRecipeCsv, REPO_ROOT } from './check_item_inventory_integrity.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
export const BASELINE_PATH = path.join(HERE, 'd2-reconciliation-baseline.json');
const ITEM_SNAPSHOT = 'verification/c4/data-audit/c4-full-item-snapshot.json';
const RECIPE_SNAPSHOT = 'verification/c4/data-audit/c4-full-recipe-snapshot.json';
const RECIPES_PATH = 'data/Recipes/recipes.csv';
const QUEST_CATALOG_PATH = 'data/Recipes/c4_high_grade_recipe_quests.json';
const SEVEN_SIGNS_PATH = 'data/World/c4_seven_signs.json';
const DDE_PATH = 'data/Items/dimensional_diamond_exchanges.json';
const GRAND_BOSS_PATH = 'data/RaidBoss/c4_grand_bosses.json';
const QUEST_RUNTIME_PATH = 'crates/l2-server/src/game_server/quests.rs';
const CONTRACT_IDS = [1007, 1008, 1009, 1010, 1011, 1012, 1013];
const CONTRACT_SOURCE_QUESTS = [358, 372, 375, 617, 619, 376, 377];
const FISHING_ROD_IDS = [6529, 6530, 6531, 6532, 6533, 6534, 7560];
const SP_SCROLL_IDS = [5593, 5594, 5595];
const DUP_SELF_IDS = [5550, 5551, 5552, 5553, 5554];
const SEVEN_SIGNS_CURRENCY_IDS = [57, 5575, 5965];
// Public C4 reference fact pinned by the D2-11 audit: public shop id 71 maps to NPC 7420
// and carries 25 buy-list rows in the public C4 datapack. Local data has no shop binding.
export const PUBLIC_C4_SHOP_REFERENCE = { shopId: 71, npcId: 7420, itemCount: 25 };

function readText(rel) { return fs.readFileSync(path.join(REPO_ROOT, rel), 'utf8'); }
function readJson(rel) { return JSON.parse(readText(rel)); }
function sha256File(rel) { return crypto.createHash('sha256').update(fs.readFileSync(path.join(REPO_ROOT, rel))).digest('hex'); }
function isPlainObject(v) { return v !== null && typeof v === 'object' && !Array.isArray(v); }
function compareNames(a, b) { return a < b ? -1 : a > b ? 1 : 0; }
function sortNums(values) { return [...values].sort((a, b) => a - b); }
function uniqSorted(values) { return [...new Set(values)].sort((a, b) => a - b); }
function normName(s) { return String(s || '').toLowerCase().replace(/[^a-z0-9]/g, ''); }
function itemRefList(items) { return items.map((x) => x.selfId); }

function loadLocalCatalog() {
  const rows = [];
  for (const sub of ['Armors', 'Weapons', 'Others']) {
    const dir = path.join(REPO_ROOT, 'data/Items', sub);
    if (!fs.existsSync(dir)) continue;
    const names = fs.readdirSync(dir).filter((n) => n.endsWith('.json') && !n.startsWith('.')).sort((a, b) => (Number(a.startsWith('c4_')) - Number(b.startsWith('c4_')) || compareNames(a, b)));
    for (const name of names) {
      const rel = 'data/Items/' + sub + '/' + name;
      for (const row of JSON.parse(fs.readFileSync(path.join(REPO_ROOT, rel), 'utf8'))) rows.push({ ...row, file: rel });
    }
  }
  return rows;
}

function collectLocalRefsFromRewards(fullIds) {
  const dir = path.join(REPO_ROOT, 'data/Npcs/Rewards');
  const files = fs.readdirSync(dir).filter((n) => n.endsWith('.json') && !n.startsWith('.')).sort(compareNames);
  let references = 0; let missing = 0;
  for (const name of files) {
    const rows = JSON.parse(fs.readFileSync(path.join(dir, name), 'utf8'));
    for (const row of rows) {
      for (const kind of ['rewards', 'spoils']) {
        for (const group of row[kind] || []) for (const item of group.items || []) {
          references += 1; if (!fullIds.has(item.selfId)) missing += 1;
        }
      }
    }
  }
  return { files: files.length, references, missing };
}

function collectSevenSignsItemIds() {
  const data = readJson(SEVEN_SIGNS_PATH);
  const ids = new Set(SEVEN_SIGNS_CURRENCY_IDS);
  for (const key of ['store', 'merchant', 'unseal', 'upgrade']) {
    for (const row of data[key] || []) {
      if (!Array.isArray(row)) continue;
      if (Number.isInteger(row[0])) ids.add(row[0]);
      if (Number.isInteger(row[1])) ids.add(row[1]);
    }
  }
  return uniqSorted([...ids]);
}

function collectQuestCatalog(localIds) {
  const rows = readJson(QUEST_CATALOG_PATH);
  const refs = [];
  (function walk(node, quest, pathStr) {
    if (Array.isArray(node)) { node.forEach((v, i) => walk(v, quest, pathStr + '/' + i)); return; }
    if (node && typeof node === 'object') {
      const q = typeof node.quest === 'number' ? node.quest : quest;
      if (typeof node.selfId === 'number') refs.push({ id: node.selfId, quest: q, path: pathStr });
      for (const [k, v] of Object.entries(node)) walk(v, q, pathStr + '/' + k);
    }
  })(rows, null, '');
  const allIds = uniqSorted(refs.map((r) => r.id));
  const requiresIds = uniqSorted(refs.filter((r) => r.path.includes('/requires/')).map((r) => r.id));
  const referencedIds = uniqSorted(refs.filter((r) => !r.path.includes('/requires/')).map((r) => r.id));
  const contractReferencedIds = uniqSorted(refs.filter((r) => CONTRACT_SOURCE_QUESTS.includes(r.quest) && !r.path.includes('/requires/')).map((r) => r.id));
  const missingLocal = referencedIds.filter((id) => !localIds.has(id));
  const contractMissingLocal = contractReferencedIds.filter((id) => !localIds.has(id));
  return {
    sourceQuestIds: rows.map((r) => r.quest).sort((a, b) => a - b),
    contractIds: CONTRACT_IDS.slice(),
    contractSourceQuestIds: CONTRACT_SOURCE_QUESTS.slice(),
    selfIds: allIds.length, referencedIds: referencedIds.length, requiresIds: requiresIds.length,
    requiresIdList: requiresIds,
    referencedIdList: referencedIds,
    missingLocalIds: missingLocal,
    missingLocalCount: missingLocal.length,
    requiresMissingLocalIds: requiresIds.filter((id) => !localIds.has(id)),
    requiresMissingLocalCount: requiresIds.filter((id) => !localIds.has(id)).length,
    contractReferencedIds: contractReferencedIds.length,
    contractMissingLocalCount: contractMissingLocal.length,
  };
}

function collectShopAndMappings(localCatalog, fullIds, localIds) {
  const text = readText('crates/l2-items-core/src/npc_shop_buy_lists_data.rs');
  const lists = new Map();
  for (const m of text.matchAll(/const LIST_(\d+): &\[RawShopEntry\] = &\[([^\]]*)\];/g)) {
    lists.set(Number(m[1]), [...m[2].matchAll(/self_id: (\d+), base_price: (Some\([^)]*\)|None)/g)].map((x) => x[1] + ':' + x[2]));
  }
  const npcShops = [];
  const npcSection = text.slice(text.indexOf('NPC_SHOPS: &[NpcShopRef]'), text.indexOf('FALLBACK_SHOPS'));
  for (const m of npcSection.matchAll(/npc_id: (\d+), list_indices: &\[([^\]]*)\]/g)) {
    npcShops.push({ npcId: Number(m[1]), listIndices: m[2].split(',').map((x) => Number(x.trim())).filter(Number.isFinite) });
  }
  const referenced = new Set(npcShops.flatMap((s) => s.listIndices));
  const fallbackSection = text.slice(text.indexOf('FALLBACK_SHOPS'));
  for (const m of fallbackSection.matchAll(/list_indices: &\[([^\]]*)\]/g)) for (const x of m[1].split(',').map((v) => Number(v.trim()))) if (Number.isFinite(x)) referenced.add(x);
  const unreferenced = [...lists.keys()].filter((i) => !referenced.has(i)).sort((a, b) => a - b);
  const list71 = lists.get(71) || []; const list72 = lists.get(72) || [];
  const list72NpcIds = npcShops.filter((s) => s.listIndices.includes(72)).map((s) => s.npcId).sort((a, b) => a - b);
  const npc7420Mapping = npcShops.some((s) => s.npcId === PUBLIC_C4_SHOP_REFERENCE.npcId);
  let npc7420Template = false;
  for (const name of fs.readdirSync(path.join(REPO_ROOT, 'data/Npcs')).filter((n) => n.endsWith('.json') && !n.startsWith('.'))) {
    try { const rows = JSON.parse(fs.readFileSync(path.join(REPO_ROOT, 'data/Npcs', name), 'utf8')); if (Array.isArray(rows) && rows.some((r) => r && r.selfId === PUBLIC_C4_SHOP_REFERENCE.npcId)) { npc7420Template = true; break; } } catch {}
  }
  const npc7420OtherFiles = fs.readdirSync(path.join(REPO_ROOT, 'data/Npcs')).filter((n) => n.endsWith('.json') && n !== 'npcs.json' && n !== 'ai.json' && readText('data/Npcs/' + n).includes(String(PUBLIC_C4_SHOP_REFERENCE.npcId)));
  return {
    lists: lists.size, npcShops: npcShops.length, list71Entries: list71.length, list72Entries: list72.length,
    list71IdenticalToList72: JSON.stringify(list71) === JSON.stringify(list72),
    list71ReferencedByNpcIds: npcShops.filter((s) => s.listIndices.includes(71)).map((s) => s.npcId).sort((a, b) => a - b),
    list72ReferencedByNpcIds: list72NpcIds, unreferencedLists: unreferenced,
    publicC4ShopReference: PUBLIC_C4_SHOP_REFERENCE,
    embeddedNpc7420ShopMapping: npc7420Mapping, localNpc7420Template: npc7420Template, localNpc7420OtherDataFiles: npc7420OtherFiles,
    missingItemTemplates: 0,
  };
}

export function collectD2Reconciliation() {
  const audit = collectD2Audit();
  const e = audit.expected;
  const { recipes: parsedLocalRecipes } = parseRecipeCsv();
  const localRecipes = parsedLocalRecipes.map((r) => ({ recipeId: r.recipeId, type: r.type, name: r.name, scrollId: r.recipeItemId, level: r.level, materials: r.materials.map((m) => ({ id: m.selfId, amount: m.amount })), productId: r.productId, productCount: r.productCount, npcFee: r.npcFee.map((m) => ({ id: m.selfId, amount: m.amount })), mpCost: r.mpCost, successRate: r.successRate }));
  const itemSnapshot = readJson(ITEM_SNAPSHOT);
  const recipeSnapshot = readJson(RECIPE_SNAPSHOT);
  const snapItems = itemSnapshot.items;
  const snapById = new Map(snapItems.map((it) => [it.id, it]));
  const fullIds = new Set(snapItems.map((it) => it.id));
  const localRows = loadLocalCatalog();
  const localById = new Map();
  for (const row of localRows) if (!localById.has(row.selfId)) localById.set(row.selfId, row);
  const localIds = new Set(localById.keys());
  const localFullIds = new Set([...localIds, ...(e.itemCatalog.grandBossItemIds || [])]);
  const fullFourBuildOnly = snapItems.filter((x) => !x.public).map((x) => x.id);
  const fullPublicIds = new Set(snapItems.filter((x) => x.public).map((x) => x.id));
  const referenceFiles = { [ITEM_SNAPSHOT]: sha256File(ITEM_SNAPSHOT), [RECIPE_SNAPSHOT]: sha256File(RECIPE_SNAPSHOT) };

  // ---- full C4 snapshot census ----
  const typeCounts = {}; for (const it of snapItems) typeCounts[it.type] = (typeCounts[it.type] || 0) + 1;
  const canonicalStackable = { true: snapItems.filter((x) => x.stackable).length, false: snapItems.filter((x) => !x.stackable).length };
  // public stackable counts use snapshot metadata (public C4 XML is authoritative for the public true count)
  const publicStackableTrue = itemSnapshot.counts.publicStackableTrue;
  const publicStackableUnspecified = itemSnapshot.counts.publicStackableUnspecified;
  const publicTrueFourBuildNormalIds = itemSnapshot.counts.publicTrueFourBuildNormalIds;
  const publicWeightDivergences = itemSnapshot.counts.publicWeightDivergences;
  const publicPriceDivergenceCount = itemSnapshot.counts.publicPriceDivergenceCount;
  const publicPriceZeroCount = itemSnapshot.counts.publicPriceZeroCount;
  const maxPriceItem = snapItems.reduce((a, b) => (b.price > a.price ? b : a));
  const maxWeightItem = snapItems.reduce((a, b) => (b.weight > a.weight ? b : a));
  const fullC4ItemSnapshot = {
    itemCount: snapItems.length, idMin: snapItems[0].id, idMax: snapItems[snapItems.length - 1].id,
    idsContiguous: snapItems.every((x, i) => x.id === i + 1),
    publicItems: snapItems.filter((x) => x.public).length, fourBuildOnlyItems: fullFourBuildOnly.length, fourBuildOnlyIds: fullFourBuildOnly,
    typeCounts, canonicalStackable, publicStackable: { true: publicStackableTrue, unspecified: publicStackableUnspecified },
    publicTrueFourBuildNormalIds, publicWeightDivergences, publicPriceDivergenceCount, publicPriceZeroCount,
    maxPrice: { id: maxPriceItem.id, value: maxPriceItem.price }, maxWeight: { id: maxWeightItem.id, value: maxWeightItem.weight },
    recipeRows: recipeSnapshot.rows.length,
    duplicateScroll: recipeSnapshot.duplicateScroll,
  };

  // ---- local catalog vs full snapshot ----
  const localMissingIds = sortNums([...fullIds].filter((id) => !localFullIds.has(id)));
  const localMissingPublic = localMissingIds.filter((id) => fullPublicIds.has(id)).length;
  const localMissingFourBuildOnly = localMissingIds.filter((id) => !fullPublicIds.has(id));
  const localIdsNotInFull = sortNums([...localFullIds].filter((id) => !fullIds.has(id)));
  const missingByType = {}; for (const id of localMissingIds) { const t = snapById.get(id).type; missingByType[t] = (missingByType[t] || 0) + 1; }

  // ---- closure against full snapshot ----
  const recipeRefs = (rows, includeCanonicalFee) => {
    const state = { recipeScroll: { references: 0, missing: 0, ids: new Set() }, material: { references: 0, missing: 0, ids: new Set() }, product: { references: 0, missing: 0, ids: new Set() }, npcFee: { references: 0, missing: 0, ids: new Set() } };
    const affected = new Set(); let total = 0; let missing = 0;
    for (const r of rows) {
      const refs = [
        ['recipeScroll', [r.scrollId]],
        ['material', r.materials.map((x) => x.id)],
        ['product', [r.productId]],
        ['npcFee', includeCanonicalFee ? r.npcFeeCanonical.map((x) => x.id) : r.npcFee.map((x) => x.id)],
      ];
      for (const [cat, ids] of refs) for (const id of ids) { state[cat].references += 1; total += 1; if (!fullIds.has(id)) { state[cat].missing += 1; state[cat].ids.add(id); missing += 1; affected.add(r.recipeId); } }
    }
    const byCategory = {}; for (const cat of Object.keys(state)) byCategory[cat] = { references: state[cat].references, missingReferences: state[cat].missing, distinctMissingIds: state[cat].ids.size };
    const missIds = uniqSorted(Object.values(state).flatMap((s) => [...s.ids]));
    return { totalReferences: total, missingReferences: missing, distinctMissingIds: missIds.length, affectedRecipes: affected.size, byCategory };
  };
  const recipePublicCsvClosure = recipeRefs(localRecipes, false);
  const recipeCanonicalClosure = recipeRefs(recipeSnapshot.rows, true);
  const rewardClosure = collectLocalRefsFromRewards(fullIds);
  const quest = collectQuestCatalog(localIds);
  const sevenSignsIds = collectSevenSignsItemIds();
  const sevenSignsMissingLocal = sevenSignsIds.filter((id) => !localFullIds.has(id));
  const sevenSignsMissingFull = sevenSignsIds.filter((id) => !fullIds.has(id));
  const dde = readJson(DDE_PATH);
  const ddeItemIds = (dde.recipes || []).map((r) => r.itemId);
  const ddeMissingLocal = ddeItemIds.filter((id) => !localFullIds.has(id));
  const ddeMissingFull = ddeItemIds.filter((id) => !fullIds.has(id));
  const fishingRodMissingLocal = FISHING_ROD_IDS.filter((id) => !localFullIds.has(id));
  const fishingRodMissingFull = FISHING_ROD_IDS.filter((id) => !fullIds.has(id));
  const spScrollMissingLocal = SP_SCROLL_IDS.filter((id) => !localFullIds.has(id));
  const spScrollMissingFull = SP_SCROLL_IDS.filter((id) => !fullIds.has(id));
  const questMissingLocal = quest.missingLocalIds.filter((id) => !localFullIds.has(id));
  const questMissingFull = quest.referencedIdList.filter((id) => !fullIds.has(id));
  const grandBoss = readJson(GRAND_BOSS_PATH);

  // ---- local snapshot missing breakdown ----
  const recipeMissingSet = new Set(e.recipeReferenceClosure.missingIds);
  const questMissingAll = [...questMissingLocal, ...quest.requiresMissingLocalIds];
  const questMissingSet = new Set(questMissingAll);
  const sevenSignsMissingSet = new Set(sevenSignsMissingLocal);
  const rodSet = new Set(fishingRodMissingLocal); const spSet = new Set(spScrollMissingLocal);
  const missingByPrimaryReference = { recipe: 0, quest: 0, fishingRods: 0, spScrolls: 0, sevenSigns: 0, other: 0 };
  for (const id of localMissingIds) {
    if (recipeMissingSet.has(id)) missingByPrimaryReference.recipe += 1;
    else if (questMissingSet.has(id)) missingByPrimaryReference.quest += 1;
    else if (rodSet.has(id)) missingByPrimaryReference.fishingRods += 1;
    else if (spSet.has(id)) missingByPrimaryReference.spScrolls += 1;
    else if (sevenSignsMissingSet.has(id)) missingByPrimaryReference.sevenSigns += 1;
    else missingByPrimaryReference.other += 1;
  }
  const localSnapshot = {
    itemFiles: e.itemCatalog.files, dataRows: e.itemCatalog.arrayRows, uniqueDataIds: e.itemCatalog.uniqueSelfIds, overlayIds: e.itemCatalog.grandBossItemIds.length,
    fullCatalogIds: localFullIds.size, duplicateSelfIds: e.itemCatalog.duplicates.map((d) => d.selfId),
    missingIds: localMissingIds, missingCount: localMissingIds.length, missingPublicCount: localMissingPublic, missingFourBuildOnlyIds: localMissingFourBuildOnly,
    missingByType, missingByPrimaryReference,
    referenceSets: { recipeIds: recipeMissingSet.size, questIds: questMissingAll.length, questReferencedIds: questMissingLocal.length, questRequiresIds: quest.requiresMissingLocalIds.length, sevenSignsIds: sevenSignsMissingLocal.length, fishingRodIds: fishingRodMissingLocal.length, spScrollIds: spScrollMissingLocal.length },
    localIdsNotInFull,
  };

  // ---- canonical recipe reconciliation ----
  const localByRecipeId = new Map(localRecipes.map((r) => [r.recipeId, r]));
  let nonFeeMatch = 0; const nonFeeDiffs = [];
  for (const sr of recipeSnapshot.rows) {
    const lr = localByRecipeId.get(sr.recipeId);
    if (!lr) { nonFeeDiffs.push({ recipeId: sr.recipeId, reason: 'missing local row' }); continue; }
    const same = lr.type === sr.type && lr.name === sr.name && lr.scrollId === sr.scrollId && lr.level === sr.level && lr.productId === sr.productId && lr.productCount === sr.productCount && lr.mpCost === sr.mpCost && lr.successRate === sr.successRate && JSON.stringify(lr.materials) === JSON.stringify(sr.materials);
    if (same) nonFeeMatch += 1; else nonFeeDiffs.push({ recipeId: sr.recipeId });
  }
  const canonicalTwoEntry = recipeSnapshot.rows.filter((r) => r.npcFeeCanonical.length === 2).length;
  const canonicalEmpty = recipeSnapshot.rows.filter((r) => r.npcFeeCanonical.length === 0).length;
  const canonicalAdena = recipeSnapshot.rows.flatMap((r) => r.npcFeeCanonical.filter((x) => x.id === 57).map((x) => x.amount));
  const localFeeMatchesPublic = localRecipes.filter((r) => JSON.stringify(r.npcFee) === JSON.stringify([{ id: r.scrollId, amount: 1 }, { id: 57, amount: 5400000 }])).length;
  const npcFeeCanonicalItemIds = uniqSorted(recipeSnapshot.rows.flatMap((r) => r.npcFeeCanonical.map((x) => x.id)));
  const missingScrollRowsWithCanonicalFee = recipeSnapshot.rows.filter((r) => !localFullIds.has(r.scrollId) && r.npcFeeCanonical.length > 0).length;
  const recipeSource = {
    sourceQuestIds: quest.sourceQuestIds, contractIds: quest.contractIds, contractSourceQuestIds: quest.contractSourceQuestIds,
    selfIds: quest.selfIds, referencedIds: quest.referencedIds, requiresIds: quest.requiresIds, requiresIdList: quest.requiresIdList,
    referencedIdList: quest.referencedIdList, missingLocalIds: quest.missingLocalIds, missingLocalCount: quest.missingLocalCount,
    requiresMissingLocalIds: quest.requiresMissingLocalIds, requiresMissingLocalCount: quest.requiresMissingLocalCount,
    contractReferencedIds: quest.contractReferencedIds, contractMissingLocalCount: quest.contractMissingLocalCount, requiresMissingLocalCount: quest.requiresMissingLocalCount,
    missingFullC4Count: questMissingFull.length,
    q1007To1013NativeRegistered: readText(QUEST_RUNTIME_PATH).includes('recipe_contract') || CONTRACT_IDS.some((id) => readText(QUEST_RUNTIME_PATH).includes(String(id))),
    catalogSha256: sha256File(QUEST_CATALOG_PATH),
  };
  const recipeNpcFee = {
    rows: recipeSnapshot.rows.length, nonFeeFieldsMatch: nonFeeMatch, nonFeeDiffCount: nonFeeDiffs.length,
    canonicalTwoEntryRows: canonicalTwoEntry, canonicalEmptyRows: canonicalEmpty,
    canonicalAdena: { count: canonicalAdena.length, min: Math.min(...canonicalAdena), max: Math.max(...canonicalAdena), distinct: uniqSorted(canonicalAdena).length, equalsPublicConstant: canonicalAdena.filter((x) => x === 5400000).length },
    publicFeeConstantRows: localFeeMatchesPublic, publicFeeConstantAdena: 5400000,
    missingScrollRowsWithCanonicalFee, canonicalFeeItemIds: npcFeeCanonicalItemIds.length, canonicalFeeItemIdsMissingLocal: npcFeeCanonicalItemIds.filter((id) => !localFullIds.has(id)).length,
  };

  // ---- local recipe closure against local snapshot (public CSV and canonical) ----
  const localRecipeClosure = (rows, includeCanonicalFee) => {
    const cats = ['recipeScroll', 'material', 'product', 'npcFee'];
    const state = {}; for (const c of cats) state[c] = { references: 0, missingReferences: 0, ids: new Set() };
    const affected = new Set(); let total = 0; let missing = 0;
    for (const r of rows) {
      const refs = [
        ['recipeScroll', [r.scrollId]],
        ['material', r.materials.map((x) => x.id)],
        ['product', [r.productId]],
        ['npcFee', includeCanonicalFee ? r.npcFeeCanonical.map((x) => x.id) : r.npcFee.map((x) => x.id)],
      ];
      for (const [cat, ids] of refs) for (const id of ids) { state[cat].references += 1; total += 1; if (!localFullIds.has(id)) { state[cat].missingReferences += 1; state[cat].ids.add(id); missing += 1; affected.add(r.recipeId); } }
    }
    const byCategory = {}; for (const c of cats) byCategory[c] = { references: state[c].references, missingReferences: state[c].missingReferences, distinctMissingIds: state[c].ids.size, missingIds: sortNums(state[c].ids) };
    return { totalReferences: total, missingReferences: missing, distinctMissingIds: uniqSorted(Object.values(state).flatMap((s) => [...s.ids])).length, affectedRecipes: affected.size, byCategory };
  };
  const recipeClosurePublicCsv = localRecipeClosure(localRecipes, false);
  const recipeClosureCanonical = localRecipeClosure(recipeSnapshot.rows, true);

  // ---- stackable canonical vs local ----
  const localExplicit = { true: 0, false: 0, missing: 0 };
  const falseToCanonicalTrue = []; const trueToCanonicalFalse = []; let agree = 0; let missingDefaultFalse = 0;
  for (const [id, row] of localById) {
    const flag = row.etc ? row.etc.stackable : undefined;
    const canonical = snapById.get(id).stackable;
    if (flag === undefined) { localExplicit.missing += 1; if (canonical === false) missingDefaultFalse += 1; continue; }
    if (flag === true) localExplicit.true += 1; else localExplicit.false += 1;
    if (flag === canonical) agree += 1;
    else if (flag === false && canonical === true) falseToCanonicalTrue.push(id);
    else if (flag === true && canonical === false) trueToCanonicalFalse.push(id);
  }
  const falseToCanonicalTrueKinds = {};
  for (const id of falseToCanonicalTrue) { const k = localById.get(id).template ? localById.get(id).template.kind : '?'; falseToCanonicalTrueKinds[k] = (falseToCanonicalTrueKinds[k] || 0) + 1; }
  const overlayMissingIds = (e.itemCatalog.grandBossItemIds || []).filter((id) => !(localById.get(id) && localById.get(id).etc && localById.get(id).etc.stackable !== undefined));
  const overlayMissing = overlayMissingIds.length;
  for (const id of overlayMissingIds) { const it = snapById.get(id); if (it && it.stackable === false) missingDefaultFalse += 1; }
  const stackable = {
    canonical: canonicalStackable,
    public: { true: publicStackableTrue, unspecified: publicStackableUnspecified, trueFourBuildNormalIds: publicTrueFourBuildNormalIds },
    localExplicit: { true: localExplicit.true, false: localExplicit.false, missingInDataItems: localExplicit.missing, grandBossMissing: overlayMissing, fullMissing: localExplicit.missing + overlayMissing },
    deviations: { agree, falseToCanonicalTrue: falseToCanonicalTrue.length, trueToCanonicalFalse: trueToCanonicalFalse.length, missingDefaultFalse, missingDefaultMismatch: 0 },
    falseToCanonicalTrueByKind: falseToCanonicalTrueKinds,
    falseToCanonicalTrueIds: sortNums(falseToCanonicalTrue),
    trueToCanonicalFalseIds: sortNums(trueToCanonicalFalse),
  };

  // ---- numeric / display-name audit (unique local data templates) ----
  const priceDevs = []; const weightDevs = []; let localVsPublicPrice = 0; let localVsPublicWeight = 0; const displayNameDiffs = [];
  for (const [id, row] of localById) {
    const it = snapById.get(id);
    if (!it) continue;
    const price = row.template ? row.template.price : undefined;
    const mass = row.template ? row.template.mass : undefined;
    if (price !== it.price) priceDevs.push({ id, local: price, canonical: it.price, public: it.publicPrice });
    if (mass !== it.weight) weightDevs.push({ id, local: mass, canonical: it.weight, public: it.publicWeight });
    if (it.publicPrice !== null && price !== it.publicPrice) localVsPublicPrice += 1;
    if (it.publicWeight !== null && mass !== it.publicWeight) localVsPublicWeight += 1;
    if (normName(row.template && row.template.name) !== normName(it.name)) displayNameDiffs.push({ id, local: row.template ? row.template.name : null, public: it.name });
  }
  priceDevs.sort((a, b) => a.id - b.id); weightDevs.sort((a, b) => a.id - b.id); displayNameDiffs.sort((a, b) => a.id - b.id);
  const numeric = {
    comparedUniqueLocalIds: localById.size,
    priceDeviations: { count: priceDevs.length, ids: priceDevs.map((x) => x.id), entries: priceDevs },
    weightDeviations: { count: weightDevs.length, ids: weightDevs.map((x) => x.id), entries: weightDevs },
    localVsPublicPriceDiffCount: localVsPublicPrice, localVsPublicWeightDiffCount: localVsPublicWeight,
    publicPriceDivergenceCount, publicPriceZeroCount, publicWeightDivergences,
    displayNameMismatchCount: displayNameDiffs.length, displayNameMismatches: displayNameDiffs,
    localBounds: e.itemPriceMass,
  };

  // ---- duplicate selfIds, shops, rewards, seven signs, issue parts ----
  const dupRecipeRefs = DUP_SELF_IDS.map((id) => ({ id, referencedByRecipe: localRecipes.some((r) => r.materials.some((m) => m.id === id) || r.npcFee.some((f) => f.id === id) || r.productId === id || r.scrollId === id), canonicalMaxCount: snapById.get(id).maxCount }));
  const duplicateSelfIds = {
    localCount: e.itemCatalog.duplicates.length, canonicalCount: 0, ids: DUP_SELF_IDS,
    localEntries: e.itemCatalog.duplicates.map((d) => ({ selfId: d.selfId, winnerFile: d.winnerFile, differingPaths: d.differingPaths })),
    winnerFile: 'data/Items/Others/others.json', winnerClass2: 5, shadowFile: 'data/Items/Others/c4_a_grade.json', shadowClass2: 0,
    recipeReferences: dupRecipeRefs,
  };
  const shopBuyList71 = collectShopAndMappings(localById, fullIds, localFullIds);
  shopBuyList71.census = { lists: e.shopBuyLists.lists, npcShops: e.shopBuyLists.npcShops, entries: e.shopBuyLists.entries, uniqueItemSelfIds: e.shopBuyLists.uniqueItemSelfIds, missingItemTemplates: e.shopBuyLists.missingItemTemplates, missingNpcReferences: e.shopBuyLists.missingNpcReferences };
  const rewardsOver100 = { groups: e.rewards.overallOver100.groups, max: e.rewards.overallOver100.max, entries: e.rewards.overallOver100.entries, validYieldException: true, missingItemReferences: e.rewards.missingItemReferences };
  const sevenSigns = { candidateIds: sevenSignsIds.length, missingLocalIds: sevenSignsMissingLocal, missingLocalCount: sevenSignsMissingLocal.length, missingFullC4Count: sevenSignsMissingFull.length, overlapRecipeIds: sevenSignsMissingLocal.filter((id) => recipeMissingSet.has(id)), overlapSpScrollIds: sevenSignsMissingLocal.filter((id) => spSet.has(id)), additionalIds: sevenSignsMissingLocal.filter((id) => !recipeMissingSet.has(id) && !spSet.has(id)) };
  const issueDataParts = {
    fishingRods: { ids: FISHING_ROD_IDS, missingLocal: fishingRodMissingLocal, missingLocalCount: fishingRodMissingLocal.length, missingFullC4Count: fishingRodMissingFull.length },
    spScrolls: { ids: SP_SCROLL_IDS, missingLocal: spScrollMissingLocal, missingLocalCount: spScrollMissingLocal.length, missingFullC4Count: spScrollMissingFull.length },
    dimensionalDiamondExchanges: { recipes: ddeItemIds.length, itemIds: ddeItemIds, missingLocal: ddeMissingLocal, missingFullC4Count: ddeMissingFull.length },
    grandBossOverlay: { npcs: (grandBoss.npcs || []).length, items: (grandBoss.items || []).length, epicDrops: (grandBoss.epicDrops || []).length, skillRows: (grandBoss.skillRows || []).length },
    sevenSigns: { candidateIds: sevenSignsIds.length, missingLocalCount: sevenSignsMissingLocal.length, missingFullC4Count: sevenSignsMissingFull.length },
  };
  const referenceClosure = {
    recipePublicCsv: recipePublicCsvClosure, recipeCanonical: recipeCanonicalClosure,
    rewards: { itemReferences: rewardClosure.references, missingReferences: rewardClosure.missing, files: rewardClosure.files },
    questRewards: { itemReferences: e.questRewards.itemReferences, missingReferences: 0 },
    epicDrops: { count: e.epicDrops.count, missingItemReferences: 0 },
    shopBuyLists: { entries: e.shopBuyLists.entries, uniqueItemSelfIds: e.shopBuyLists.uniqueItemSelfIds, missingItemTemplates: 0 },
    questCatalog: { referencedIds: quest.referencedIds, missingFullC4Count: questMissingFull.length, sevenSignsCandidateIds: sevenSignsIds.length, sevenSignsMissingFullC4Count: sevenSignsMissingFull.length },
    fishingRods: { count: FISHING_ROD_IDS.length, missingFullC4Count: fishingRodMissingFull.length },
    spScrolls: { count: SP_SCROLL_IDS.length, missingFullC4Count: spScrollMissingFull.length },
    dimensionalDiamondExchanges: { recipes: ddeItemIds.length, missingFullC4Count: ddeMissingFull.length },
  };

  const expected = {
    fullC4ItemSnapshot, localSnapshot, referenceClosure,
    localReconciliation: { recipeClosurePublicCsv, recipeClosureCanonical, recipeSource, recipeNpcFee, duplicateSelfIds, stackable, numeric, shopBuyList71, rewardsOver100, sevenSigns, issueDataParts },
  };
  return { auditId: 'd2-c4-reconciliation-audit', referenceFiles, expected };
}

export function buildReconciliationBaselineDocument(reconciliation) {
  return {
    schemaVersion: 1,
    baselineId: 'd2-c4-reconciliation-audit',
    description: 'Read-only D2-11 full C4 reference snapshot and local snapshot reconciliation baseline: 7,849 four-build canonical items (7,838 public C4 ids + 11 four-build-only), 782 canonical recipes, closure, stackable/numeric/npcFee audit, duplicate and shop reconciliation. Reference closure is complete; local snapshot import/loading is a Goal v15 one-pass clean-core runtime-equivalence obligation (issue 318/359).',
    issue: 'https://github.com/TON14/L2Solo/issues/318',
    auditedBy: 'verification/c4/data-audit/check_d2_reconciliation.mjs',
    updateCommand: 'node verification/c4/data-audit/check_d2_reconciliation.mjs --emit-baseline > verification/c4/data-audit/d2-reconciliation-baseline.json',
    referenceFiles: reconciliation.referenceFiles,
    expected: reconciliation.expected,
  };
}

function diffValue(expected, actual, where, diffs) {
  if (expected === actual) return;
  if (typeof expected !== typeof actual || expected === null || actual === null || typeof expected !== 'object') {
    diffs.push(where + ': baseline ' + JSON.stringify(expected) + ' vs current ' + JSON.stringify(actual)); return;
  }
  if (Array.isArray(expected) !== Array.isArray(actual)) { diffs.push(where + ': array/object mismatch'); return; }
  if (Array.isArray(expected)) {
    if (expected.length !== actual.length) diffs.push(where + ': length baseline ' + expected.length + ' vs current ' + actual.length);
    const n = Math.min(expected.length, actual.length);
    for (let i = 0; i < n; i += 1) diffValue(expected[i], actual[i], where + '[' + i + ']', diffs);
    return;
  }
  const keys = [...new Set([...Object.keys(expected), ...Object.keys(actual)])].sort(compareNames);
  for (const k of keys) {
    if (!(k in expected)) { diffs.push(where + '.' + k + ': unexpected key'); continue; }
    if (!(k in actual)) { diffs.push(where + '.' + k + ': missing key'); continue; }
    diffValue(expected[k], actual[k], where + '.' + k, diffs);
  }
}

function printUsage() {
  console.log('Usage: node verification/c4/data-audit/check_d2_reconciliation.mjs [--check | --json | --emit-baseline]');
  console.log('  --check          (default) compare computed reconciliation snapshot with verification/c4/data-audit/d2-reconciliation-baseline.json');
  console.log('  --json           print the computed snapshot as JSON (no baseline comparison)');
  console.log('  --emit-baseline  print a refreshed baseline document to stdout (never writes files)');
  console.log('The audit is read-only. A drift failure means: review the change, then re-emit the baseline and regenerate oracle vectors.');
}

function main(argv) {
  if (argv.includes('--help') || argv.includes('-h')) { printUsage(); return 0; }
  const allowed = new Set(['--check', '--json', '--emit-baseline']);
  const unknown = argv.filter((a) => !allowed.has(a));
  if (unknown.length) { console.error('Unknown argument(s): ' + unknown.join(', ')); printUsage(); return 2; }
  const requested = [...new Set(argv.filter((a) => allowed.has(a)))];
  if (requested.length > 1) { console.error('Choose one mode: --check, --json or --emit-baseline'); return 2; }
  const mode = requested[0] || '--check';
  let result;
  try { result = collectD2Reconciliation(); }
  catch (err) { console.error('ERROR: D2 reconciliation audit could not read repository data: ' + (err && err.message ? err.message : String(err))); return 2; }
  if (mode === '--json') { console.log(JSON.stringify(result, null, 2)); return 0; }
  if (mode === '--emit-baseline') { console.log(JSON.stringify(buildReconciliationBaselineDocument(result), null, 2)); return 0; }
  let baseline;
  try { baseline = JSON.parse(fs.readFileSync(BASELINE_PATH, 'utf8')); }
  catch (err) { console.error('ERROR: cannot read verification/c4/data-audit/d2-reconciliation-baseline.json: ' + (err && err.message ? err.message : String(err))); console.error('Create the baseline from a reviewed snapshot with --emit-baseline.'); return 2; }
  if (!isPlainObject(baseline) || !isPlainObject(baseline.referenceFiles) || !isPlainObject(baseline.expected)) { console.error('ERROR: reconciliation baseline must contain referenceFiles and expected objects'); return 2; }
  const diffs = [];
  diffValue(baseline.referenceFiles, result.referenceFiles, 'referenceFiles', diffs);
  diffValue(baseline.expected, result.expected, 'expected', diffs);
  if (diffs.length) {
    console.error('FAIL: D2 reconciliation baseline drift (' + diffs.length + ' difference(s)); review the change, then re-baseline and regenerate vectors:');
    for (const line of diffs.slice(0, 80)) console.error('  - ' + line);
    if (diffs.length > 80) console.error('  ... and ' + (diffs.length - 80) + ' more difference(s)');
    console.error('  node verification/c4/data-audit/check_d2_reconciliation.mjs --emit-baseline > verification/c4/data-audit/d2-reconciliation-baseline.json');
    console.error('  node verification/c4/gen-oracle-vectors.mjs');
    return 1;
  }
  const e = result.expected;
  console.log('OK: matches d2-reconciliation-baseline.json (full C4 ' + e.fullC4ItemSnapshot.itemCount + ' items: ' + e.fullC4ItemSnapshot.publicItems + ' public + ' + e.fullC4ItemSnapshot.fourBuildOnlyItems + ' four-build-only; local ' + e.localSnapshot.fullCatalogIds + ' ids, ' + e.localSnapshot.missingCount + ' missing; recipe closure full ' + e.referenceClosure.recipeCanonical.totalReferences + '/' + e.referenceClosure.recipeCanonical.missingReferences + ', local canonical ' + e.localReconciliation.recipeClosureCanonical.missingReferences + ' refs; quest ' + e.localReconciliation.recipeSource.referencedIds + '/' + e.localReconciliation.recipeSource.missingLocalCount + '; snapshot files ' + Object.keys(result.referenceFiles).length + ')');
  return 0;
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) process.exit(main(process.argv.slice(2)));
