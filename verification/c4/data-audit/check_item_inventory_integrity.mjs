#!/usr/bin/env node
// Read-only D2 item/recipe/reward/shop data-invariant audit and baseline gate.
// Open issue: https://github.com/TON14/L2Solo/issues/318
//
// The script only reads repository data and verification files. It never writes
// data, vectors or baseline files: any drift fails so that data fixes and new
// gaps are reviewed explicitly. `--emit-baseline` prints a refreshed baseline
// document to stdout; redirect it only after reviewing the data diff.
//
// Usage (run from the server repository root; project Node v22.23.0):
//   node verification/c4/data-audit/check_item_inventory_integrity.mjs --check
//   node verification/c4/data-audit/check_item_inventory_integrity.mjs --json
//   node verification/c4/data-audit/check_item_inventory_integrity.mjs --emit-baseline
//
// The audit covers the D2 baseline from the D2 discovery pass: item catalog
// duplicate ids, explicit stackable flags, price/mass bounds, recipe CSV fields
// and recipe -> item reference closure, NPC reward/spoil reference closure and
// bounds, quest-NPC rewards, epic drops, and the embedded NPC shop buy lists.
// Expected values come from repository data and public pre-cutover JS semantics,
// never from Rust execution.

import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
export const REPO_ROOT = path.resolve(HERE, "../../..");
export const BASELINE_PATH = path.join(HERE, "d2-baseline.json");
export const ISSUE_URL = "https://github.com/TON14/L2Solo/issues/318";
const ITEM_SUBDIRS = ["Armors", "Weapons", "Others"];
const ITEM_ROOT = "data/Items";
const RECIPES_PATH = "data/Recipes/recipes.csv";
const REWARD_DIR = "data/Npcs/Rewards";
const DATA_LOADER_PATH = "crates/l2-server/src/data_loader.rs";
const SHOP_DATA_PATH = "crates/l2-items-core/src/npc_shop_buy_lists_data.rs";
const QUEST_NPCS_PATH = "data/Pets/c4-quest-npcs.json";
const GRAND_BOSS_PATH = "data/RaidBoss/c4_grand_bosses.json";
const FULL_ITEM_SNAPSHOT_PATH = "verification/c4/data-audit/c4-full-item-snapshot.json";
const FULL_RECIPE_SNAPSHOT_PATH = "verification/c4/data-audit/c4-full-recipe-snapshot.json";
const SOURCE_SCOPE = [
  "data/Items/{Armors,Weapons,Others}/*.json (native load order: base files before c4_* files, then alphabetical)",
  "data/RaidBoss/c4_grand_bosses.json items[] overlay (appended after the item catalogs)",
  "data/Recipes/recipes.csv",
  "data/Npcs/Rewards/*.json (51 files: rewards.json plus the 50 zone reward files in the loader manifest)",
  "data/Pets/c4-quest-npcs.json rewards[]",
  "crates/l2-items-core/src/npc_shop_buy_lists_data.rs (embedded buy-list data table, parsed as data)",
  "data/Npcs/*.json (65 top-level files), data/Pets/c4-quest-npcs.json and crates/l2-server/src/data_loader.rs for shop NPC reference closure, loader manifest closure and inline late-town NPC ids (the loader source and all read NPC files are hashed in sourceFiles)",
  "verification/c4/data-audit/c4-full-item-snapshot.json (public-safe full C4 item snapshot: 7,849 four-build canonical items; 7,838 public C4 ids + 11 four-build-only)",
  "verification/c4/data-audit/c4-full-recipe-snapshot.json (public-safe full C4 recipe snapshot: 782 canonical rows with four-build NPC fees and public CSV fee divergence)",
];

function readText(rel) {
  return fs.readFileSync(path.join(REPO_ROOT, rel), "utf8");
}
function readJson(rel) {
  const text = readText(rel);
  try {
    return JSON.parse(text);
  } catch (err) {
    throw new Error(rel + ": invalid JSON: " + err.message);
  }
}
function readBytes(rel) {
  return fs.readFileSync(path.join(REPO_ROOT, rel));
}
function sha256(rel) {
  return crypto.createHash("sha256").update(readBytes(rel)).digest("hex");
}
function isPlainObject(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}
function compareNames(a, b) {
  return a < b ? -1 : a > b ? 1 : 0;
}
function isFiniteNonNegativeNumber(value) {
  return typeof value === "number" && Number.isFinite(value) && value >= 0;
}
function isNonNegativeInteger(value) {
  return Number.isInteger(value) && value >= 0;
}
function isPositiveInteger(value) {
  return Number.isInteger(value) && value > 0;
}
function flattenLeafPaths(value, prefix, out) {
  const target = out || {};
  if (value === null || typeof value !== "object") {
    target[prefix] = value;
  } else if (Array.isArray(value)) {
    target[prefix] = JSON.stringify(value);
  } else {
    for (const key of Object.keys(value).sort(compareNames)) {
      flattenLeafPaths(value[key], prefix ? prefix + "." + key : key, target);
    }
  }
  return target;
}

// ---- item catalog, stackable flags and price/mass bounds ----
function auditItemCatalog() {
  const sourceFiles = {};
  const itemRootAbs = path.join(REPO_ROOT, ITEM_ROOT);
  const subdirsOnDisk = fs.readdirSync(itemRootAbs, { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .map((entry) => entry.name);
  const unexpectedSubdirectories = subdirsOnDisk.filter((name) => !ITEM_SUBDIRS.includes(name)).sort(compareNames);
  const missingSubdirectories = ITEM_SUBDIRS.filter((name) => !subdirsOnDisk.includes(name));
  const occurrences = new Map();
  const allRows = [];
  const nonArrayFiles = [];
  let files = 0;
  let arrayRows = 0;
  let rowsWithoutValidSelfId = 0;
  for (const sub of ITEM_SUBDIRS) {
    const dirRel = ITEM_ROOT + "/" + sub;
    const dirAbs = path.join(REPO_ROOT, dirRel);
    if (!fs.existsSync(dirAbs)) continue;
    const names = fs.readdirSync(dirAbs, { withFileTypes: true })
      .filter((entry) => entry.isFile() && !entry.name.startsWith(".") && entry.name.endsWith(".json"))
      .map((entry) => entry.name);
    names.sort((a, b) => (Number(a.startsWith("c4_")) - Number(b.startsWith("c4_"))) || compareNames(a, b));
    for (const name of names) {
      const rel = dirRel + "/" + name;
      files += 1;
      sourceFiles[rel] = sha256(rel);
      const root = readJson(rel);
      if (!Array.isArray(root)) {
        nonArrayFiles.push(rel);
        continue;
      }
      for (const row of root) {
        arrayRows += 1;
        const selfId = isPlainObject(row) ? row.selfId : undefined;
        if (!Number.isInteger(selfId) || selfId < 0 || selfId > 4294967295) {
          rowsWithoutValidSelfId += 1;
          continue;
        }
        if (!occurrences.has(selfId)) occurrences.set(selfId, []);
        occurrences.get(selfId).push({ file: rel, row });
        allRows.push({ file: rel, row });
      }
    }
  }
  const grandRoot = readJson(GRAND_BOSS_PATH);
  sourceFiles[GRAND_BOSS_PATH] = sha256(GRAND_BOSS_PATH);
  const grandRows = Array.isArray(grandRoot.items) ? grandRoot.items : [];
  const grandBossEntries = [];
  for (const row of grandRows) {
    const selfId = isPlainObject(row) ? row.selfId : undefined;
    if (!Number.isInteger(selfId) || selfId < 0 || selfId > 4294967295) {
      rowsWithoutValidSelfId += 1;
      continue;
    }
    grandBossEntries.push({ file: GRAND_BOSS_PATH, row });
    allRows.push({ file: GRAND_BOSS_PATH, row });
  }
  const catalog = new Map();
  for (const [selfId, entries] of occurrences) catalog.set(selfId, entries[0]);
  const grandBossItemIds = grandBossEntries.map((entry) => entry.row.selfId);
  const grandBossOverlapsCatalog = grandBossItemIds.filter((selfId) => catalog.has(selfId));
  const fullCatalog = new Map(catalog);
  for (const entry of grandBossEntries) {
    if (!fullCatalog.has(entry.row.selfId)) fullCatalog.set(entry.row.selfId, entry);
  }
  const duplicates = [];
  for (const selfId of [...occurrences.keys()].sort((a, b) => a - b)) {
    const entries = occurrences.get(selfId);
    if (entries.length < 2) continue;
    const firstLeaf = flattenLeafPaths(entries[0].row, "", {});
    const differingPaths = new Set();
    for (const entry of entries.slice(1)) {
      const leaf = flattenLeafPaths(entry.row, "", {});
      const keys = new Set([...Object.keys(firstLeaf), ...Object.keys(leaf)]);
      for (const key of keys) {
        if (JSON.stringify(firstLeaf[key]) !== JSON.stringify(leaf[key])) differingPaths.add(key);
      }
    }
    duplicates.push({
      selfId,
      name: entries[0].row.template && entries[0].row.template.name ? entries[0].row.template.name : "",
      occurrences: entries.map((entry) => ({
        file: entry.file,
        class2: entry.row.template && entry.row.template.class2 !== undefined ? entry.row.template.class2 : null,
        stackable: entry.row.etc && entry.row.etc.stackable !== undefined ? entry.row.etc.stackable : null,
      })),
      differingPaths: [...differingPaths].sort(compareNames),
      winnerFile: entries[0].file,
    });
  }
  // stackable flag census over unique data/Items templates plus the grand-boss overlay
  let explicitTrue = 0;
  let explicitFalse = 0;
  let missingInDataItems = 0;
  let badFlagValues = 0;
  const missingByKind = {};
  for (const { row } of catalog.values()) {
    const etc = isPlainObject(row.etc) ? row.etc : null;
    const hasFlag = etc !== null && Object.prototype.hasOwnProperty.call(etc, "stackable") && etc.stackable !== undefined;
    if (!hasFlag) {
      missingInDataItems += 1;
      const kind = row.template && row.template.kind ? row.template.kind : "(missing)";
      missingByKind[kind] = (missingByKind[kind] || 0) + 1;
    } else if (etc.stackable === true) {
      explicitTrue += 1;
    } else if (etc.stackable === false) {
      explicitFalse += 1;
    } else {
      badFlagValues += 1;
    }
  }
  let grandBossMissing = 0;
  let grandBossBadFlags = 0;
  for (const entry of grandBossEntries) {
    const etc = isPlainObject(entry.row.etc) ? entry.row.etc : null;
    const hasFlag = etc !== null && Object.prototype.hasOwnProperty.call(etc, "stackable") && etc.stackable !== undefined;
    if (!hasFlag) grandBossMissing += 1;
    else if (etc.stackable !== true && etc.stackable !== false) grandBossBadFlags += 1;
  }
  const missingByKindSorted = {};
  for (const kind of Object.keys(missingByKind).sort(compareNames)) missingByKindSorted[kind] = missingByKind[kind];
  // price/mass bounds: scan every physical row (including shadowed duplicate rows) for bad values,
  // and report the maximum over the effective (first-match plus grand-boss) catalog.
  let badPrices = 0;
  let badMasses = 0;
  for (const entry of allRows) {
    const template = isPlainObject(entry.row.template) ? entry.row.template : {};
    if (!isFiniteNonNegativeNumber(template.price)) badPrices += 1;
    if (!isFiniteNonNegativeNumber(template.mass)) badMasses += 1;
  }
  let maxPrice = { value: null, selfId: null, file: null };
  let maxMass = { value: null, selfId: null, file: null };
  for (const entry of fullCatalog.values()) {
    const template = isPlainObject(entry.row.template) ? entry.row.template : {};
    if (isFiniteNonNegativeNumber(template.price) && (maxPrice.value === null || template.price > maxPrice.value)) {
      maxPrice = { value: template.price, selfId: entry.row.selfId, file: entry.file };
    }
    if (isFiniteNonNegativeNumber(template.mass) && (maxMass.value === null || template.mass > maxMass.value)) {
      maxMass = { value: template.mass, selfId: entry.row.selfId, file: entry.file };
    }
  }
  return {
    sourceFiles,
    fullCatalog,
    expected: {
      itemCatalog: {
        subdirectories: ITEM_SUBDIRS,
        unexpectedSubdirectories,
        missingSubdirectories,
        files,
        nonArrayFiles,
        arrayRows,
        rowsWithoutValidSelfId,
        uniqueSelfIds: catalog.size,
        fullCatalogSelfIds: fullCatalog.size,
        grandBossItemIds,
        grandBossOverlapsCatalog,
        duplicates,
      },
      itemStackableFlags: {
        explicitTrue,
        explicitFalse,
        missingInDataItems,
        missingByKind: missingByKindSorted,
        badFlagValues,
        grandBossMissing,
        grandBossBadFlags,
        fullCatalogMissing: missingInDataItems + grandBossMissing,
      },
      itemPriceMass: {
        badPrices,
        badMasses,
        maxPrice,
        maxMass,
      },
    },
  };
}

// ---- recipe CSV parser, census and reference closure ----
function parseItemListStrict(value) {
  const items = [];
  const re = /\[(\d+)\((\d+)\)\]/g;
  let lastIndex = 0;
  for (const match of value.matchAll(re)) {
    const gap = value.slice(lastIndex, match.index);
    if (!/^[\s,]*$/.test(gap)) return { items, malformed: true };
    items.push({ selfId: Number(match[1]), amount: Number(match[2]) });
    lastIndex = match.index + match[0].length;
  }
  const tail = value.slice(lastIndex);
  if (!/^[\s,]*$/.test(tail)) return { items, malformed: true };
  return { items, malformed: false };
}

export function parseRecipeCsv() {
  const text = readText(RECIPES_PATH);
  const rawLines = text.split(/\r?\n/);
  if (rawLines.length > 0 && rawLines[rawLines.length - 1] === "") rawLines.pop();
  const recipes = [];
  const stats = {
    rows: 0,
    malformedRows: 0,
    invalidTypes: 0,
    extraFieldRows: 0,
    badNumericFields: 0,
    malformedItemLists: 0,
    emptyMaterials: 0,
    emptyNpcFees: 0,
    nonPositiveMaterialAmounts: 0,
    negativeNpcFeeAmounts: 0,
    invalidLevels: 0,
    negativeMpCosts: 0,
    nonPositiveProductCounts: 0,
    invalidSuccessRates: 0,
    nonPositiveRecipeIds: 0,
    nonPositiveRecipeItemIds: 0,
    nonPositiveProductIds: 0,
  };
  const numericColumns = [
    ["recipeId", 2],
    ["recipeItemId", 3],
    ["level", 4],
    ["productId", 6],
    ["productCount", 7],
    ["mpCost", 9],
    ["successRate", 10],
  ];
  for (let index = 0; index < rawLines.length; index += 1) {
    const lineNumber = index + 1;
    const trimmed = rawLines[index].trim();
    const parts = trimmed.split(";");
    if (parts.length < 11 || parts[0] === "") {
      stats.malformedRows += 1;
      continue;
    }
    if (parts[0] !== "dwarven" && parts[0] !== "common") stats.invalidTypes += 1;
    if (parts.slice(11).some((value) => value.trim() !== "")) stats.extraFieldRows += 1;
    const numbers = {};
    for (const [key, column] of numericColumns) {
      const rawValue = String(parts[column] === undefined ? "" : parts[column]).trim();
      if (!/^-?\d+$/.test(rawValue)) {
        stats.badNumericFields += 1;
        numbers[key] = 0;
      } else {
        numbers[key] = Number(rawValue);
      }
    }
    const materials = parseItemListStrict(parts[5] || "");
    const npcFee = parseItemListStrict(parts[8] || "");
    if (materials.malformed) stats.malformedItemLists += 1;
    if (npcFee.malformed) stats.malformedItemLists += 1;
    if (materials.items.length === 0) stats.emptyMaterials += 1;
    if (npcFee.items.length === 0) stats.emptyNpcFees += 1;
    for (const item of materials.items) if (item.amount <= 0) stats.nonPositiveMaterialAmounts += 1;
    for (const item of npcFee.items) if (item.amount < 0) stats.negativeNpcFeeAmounts += 1;
    if (numbers.level < 1 || numbers.level > 9) stats.invalidLevels += 1;
    if (numbers.mpCost < 0) stats.negativeMpCosts += 1;
    if (numbers.productCount <= 0) stats.nonPositiveProductCounts += 1;
    if (numbers.successRate < 0 || numbers.successRate > 100) stats.invalidSuccessRates += 1;
    if (numbers.recipeId <= 0) stats.nonPositiveRecipeIds += 1;
    if (numbers.recipeItemId <= 0) stats.nonPositiveRecipeItemIds += 1;
    if (numbers.productId <= 0) stats.nonPositiveProductIds += 1;
    recipes.push({
      lineNumber,
      type: parts[0] === "dwarven" ? "dwarven" : "common",
      name: parts[1] || "",
      recipeId: numbers.recipeId,
      recipeItemId: numbers.recipeItemId,
      level: numbers.level,
      materials: materials.items,
      productId: numbers.productId,
      productCount: numbers.productCount,
      npcFee: npcFee.items,
      mpCost: numbers.mpCost,
      successRate: numbers.successRate,
    });
  }
  stats.rows = recipes.length;
  return { recipes, stats, lineCount: rawLines.length };
}

function recipeSignature(recipe) {
  return JSON.stringify({
    type: recipe.type,
    name: recipe.name,
    recipeItemId: recipe.recipeItemId,
    level: recipe.level,
    materials: recipe.materials,
    productId: recipe.productId,
    productCount: recipe.productCount,
    npcFee: recipe.npcFee,
    mpCost: recipe.mpCost,
    successRate: recipe.successRate,
  });
}

function auditRecipes(fullCatalog) {
  const { recipes, stats } = parseRecipeCsv();
  const typeCounts = { dwarven: 0, common: 0 };
  const successRateMap = {};
  let levelMin = null; let levelMax = null;
  let mpCostMin = null; let mpCostMax = null;
  let productCountMin = null; let productCountMax = null;
  const byRecipeId = new Map();
  const byRecipeItemId = new Map();
  for (const recipe of recipes) {
    typeCounts[recipe.type] += 1;
    successRateMap[recipe.successRate] = (successRateMap[recipe.successRate] || 0) + 1;
    levelMin = levelMin === null ? recipe.level : Math.min(levelMin, recipe.level);
    levelMax = levelMax === null ? recipe.level : Math.max(levelMax, recipe.level);
    mpCostMin = mpCostMin === null ? recipe.mpCost : Math.min(mpCostMin, recipe.mpCost);
    mpCostMax = mpCostMax === null ? recipe.mpCost : Math.max(mpCostMax, recipe.mpCost);
    productCountMin = productCountMin === null ? recipe.productCount : Math.min(productCountMin, recipe.productCount);
    productCountMax = productCountMax === null ? recipe.productCount : Math.max(productCountMax, recipe.productCount);
    if (!byRecipeId.has(recipe.recipeId)) byRecipeId.set(recipe.recipeId, []);
    byRecipeId.get(recipe.recipeId).push(recipe);
    if (!byRecipeItemId.has(recipe.recipeItemId)) byRecipeItemId.set(recipe.recipeItemId, []);
    byRecipeItemId.get(recipe.recipeItemId).push(recipe);
  }
  const successRates = {};
  for (const rate of Object.keys(successRateMap).map(Number).sort((a, b) => a - b)) successRates[String(rate)] = successRateMap[rate];
  const duplicateRecipeIds = [];
  for (const recipeId of [...byRecipeId.keys()].sort((a, b) => a - b)) {
    const rows = byRecipeId.get(recipeId);
    if (rows.length > 1) duplicateRecipeIds.push({ recipeId, lines: rows.map((row) => row.lineNumber) });
  }
  const duplicateRecipeItemIds = [];
  for (const recipeItemId of [...byRecipeItemId.keys()].sort((a, b) => a - b)) {
    const rows = byRecipeItemId.get(recipeItemId);
    if (rows.length < 2) continue;
    const signatures = new Set(rows.map(recipeSignature));
    duplicateRecipeItemIds.push({
      recipeItemId,
      recipeIds: rows.map((row) => row.recipeId).sort((a, b) => a - b),
      lines: rows.map((row) => row.lineNumber).sort((a, b) => a - b),
      otherwiseIdentical: signatures.size === 1,
      winnerRecipeId: rows[0].recipeId,
    });
  }
  const recipeIds = new Set(recipes.map((recipe) => recipe.recipeId));
  const recipeItemIds = new Set(recipes.map((recipe) => recipe.recipeItemId));
  const recipeStats = {
    ...stats,
    lineCount: recipes.length + stats.malformedRows,
    dwarven: typeCounts.dwarven,
    common: typeCounts.common,
    levels: { min: levelMin, max: levelMax },
    mpCost: { min: mpCostMin, max: mpCostMax },
    productCount: { min: productCountMin, max: productCountMax },
    successRates,
    uniqueRecipeIds: recipeIds.size,
    uniqueRecipeItemIds: recipeItemIds.size,
    duplicateRecipeIds,
    duplicateRecipeItemIds,
  };
  // recipe -> item reference closure
  const categories = ["recipeScroll", "material", "product", "npcFee"];
  const state = {};
  for (const category of categories) {
    state[category] = { references: 0, missingReferences: 0, missingIds: new Set() };
  }
  const affected = new Set();
  const missingUnion = new Set();
  let invalidReferenceIds = 0;
  for (const recipe of recipes) {
    const refs = [
      ["recipeScroll", [recipe.recipeItemId]],
      ["material", recipe.materials.map((item) => item.selfId)],
      ["product", [recipe.productId]],
      ["npcFee", recipe.npcFee.map((item) => item.selfId)],
    ];
    for (const [category, ids] of refs) {
      for (const selfId of ids) {
        state[category].references += 1;
        if (!isPositiveInteger(selfId)) invalidReferenceIds += 1;
        if (!fullCatalog.has(selfId)) {
          state[category].missingReferences += 1;
          state[category].missingIds.add(selfId);
          missingUnion.add(selfId);
          affected.add(recipe.recipeId);
        }
      }
    }
  }
  const sortedNumbers = (values) => [...values].sort((a, b) => a - b);
  const byCategory = {};
  let totalReferences = 0;
  let missingReferences = 0;
  for (const category of categories) {
    totalReferences += state[category].references;
    missingReferences += state[category].missingReferences;
    byCategory[category] = {
      references: state[category].references,
      missingReferences: state[category].missingReferences,
      distinctMissingIds: state[category].missingIds.size,
      missingIds: sortedNumbers(state[category].missingIds),
    };
  }
  const scrollMissing = state.recipeScroll.missingIds;
  const feeMissing = state.npcFee.missingIds;
  const scrollAndNpcFeeMissingSetsEqual = scrollMissing.size === feeMissing.size && [...scrollMissing].every((selfId) => feeMissing.has(selfId));
  const closure = {
    totalReferences,
    missingReferences,
    distinctMissingIds: missingUnion.size,
    affectedRecipes: affected.size,
    byCategory,
    scrollAndNpcFeeMissingSetsEqual,
    invalidReferenceIds,
    missingIds: sortedNumbers(missingUnion),
    affectedRecipeIds: sortedNumbers(affected),
  };
  return { sourceFiles: { [RECIPES_PATH]: sha256(RECIPES_PATH) }, recipeStats, closure };
}

// ---- NPC reward and spoil rows, quest rewards and epic drops ----
function scanRewardRows(rows, fullCatalog) {
  const stats = {
    rows: 0,
    rowsWithoutSelfId: 0,
    groups: 0,
    rewardGroups: 0,
    spoilGroups: 0,
    itemReferences: 0,
    missingItemReferences: 0,
    emptyItemGroups: 0,
    badGroupLists: 0,
    badGroups: 0,
    badItemsLists: 0,
    badItemEntries: 0,
    missingOverall: 0,
    badOverall: 0,
    badChance: 0,
    badMin: 0,
    badMax: 0,
    minGreaterThanMax: 0,
    badItemSelfIds: 0,
  };
  const over100 = [];
  let maxOverall = { overall: null, npcId: null, kind: null };
  for (const row of rows) {
    stats.rows += 1;
    if (!isPlainObject(row) || !Number.isInteger(row.selfId)) {
      stats.rowsWithoutSelfId += 1;
      continue;
    }
    const npcId = row.selfId;
    for (const kind of ["rewards", "spoils"]) {
      const groups = row[kind];
      if (groups === undefined) continue;
      if (!Array.isArray(groups)) {
        stats.badGroupLists += 1;
        continue;
      }
      for (const group of groups) {
        if (!isPlainObject(group)) {
          stats.badGroups += 1;
          continue;
        }
        stats.groups += 1;
        if (kind === "spoils") stats.spoilGroups += 1;
        else stats.rewardGroups += 1;
        const hasOverall = Object.prototype.hasOwnProperty.call(group, "overall") && group.overall !== undefined;
        if (!hasOverall) {
          stats.missingOverall += 1;
        } else if (!isFiniteNonNegativeNumber(group.overall)) {
          stats.badOverall += 1;
        } else {
          if (group.overall > 100) over100.push({ npcId, kind, overall: group.overall });
          if (maxOverall.overall === null || group.overall > maxOverall.overall) {
            maxOverall = { overall: group.overall, npcId, kind };
          }
        }
        if (!Array.isArray(group.items)) {
          stats.badItemsLists += 1;
          continue;
        }
        if (group.items.length === 0) stats.emptyItemGroups += 1;
        for (const item of group.items) {
          if (!isPlainObject(item)) {
            stats.badItemEntries += 1;
            continue;
          }
          stats.itemReferences += 1;
          const selfId = item.selfId;
          if (!isPositiveInteger(selfId)) stats.badItemSelfIds += 1;
          if (!fullCatalog.has(selfId)) stats.missingItemReferences += 1;
          if (!(typeof item.chance === "number" && Number.isFinite(item.chance) && item.chance >= 0 && item.chance <= 100)) stats.badChance += 1;
          const minOk = isNonNegativeInteger(item.min);
          const maxOk = isNonNegativeInteger(item.max);
          if (!minOk) stats.badMin += 1;
          if (!maxOk) stats.badMax += 1;
          if (minOk && maxOk && item.min > item.max) stats.minGreaterThanMax += 1;
        }
      }
    }
  }
  over100.sort((a, b) => (a.npcId - b.npcId) || compareNames(a.kind, b.kind) || (a.overall - b.overall));
  return {
    ...stats,
    overallOver100: { groups: over100.length, max: over100.length ? Math.max(...over100.map((entry) => entry.overall)) : 0, entries: over100 },
    maxOverall,
  };
}

function parseRewardManifest() {
  const src = readText(DATA_LOADER_PATH);
  const match = /const NPC_REWARD_ZONE_FILES: &\[&str\] = &\[([\s\S]*?)\];/.exec(src);
  if (!match) throw new Error(DATA_LOADER_PATH + ": NPC_REWARD_ZONE_FILES block not found");
  return [...match[1].matchAll(/"([^"]+)"/g)].map((entry) => entry[1]);
}

function auditRewards(fullCatalog) {
  const sourceFiles = {};
  const dirAbs = path.join(REPO_ROOT, REWARD_DIR);
  const files = fs.readdirSync(dirAbs, { withFileTypes: true })
    .filter((entry) => entry.isFile() && !entry.name.startsWith(".") && entry.name.endsWith(".json"))
    .map((entry) => entry.name)
    .sort(compareNames);
  const zoneFiles = parseRewardManifest();
  const manifestFiles = ["rewards.json", ...zoneFiles];
  const unlistedRewardFiles = files.filter((name) => !manifestFiles.includes(name));
  const missingLoaderFiles = manifestFiles.filter((name) => !files.includes(name));
  const rows = [];
  for (const name of files) {
    const rel = REWARD_DIR + "/" + name;
    sourceFiles[rel] = sha256(rel);
    const root = readJson(rel);
    if (!Array.isArray(root)) throw new Error(rel + ": expected a top-level array of NPC reward rows");
    for (const row of root) rows.push(row);
  }
  const stats = scanRewardRows(rows, fullCatalog);
  const rewardData = {
    directory: REWARD_DIR,
    files: files.length,
    loaderManifestFiles: manifestFiles.length,
    unlistedRewardFiles,
    missingLoaderFiles,
    ...stats,
  };
  // quest-NPC rewards in data/Pets/c4-quest-npcs.json
  sourceFiles[QUEST_NPCS_PATH] = sha256(QUEST_NPCS_PATH);
  const questRoot = readJson(QUEST_NPCS_PATH);
  const questRows = Array.isArray(questRoot.rewards) ? questRoot.rewards : [];
  const questStats = scanRewardRows(questRows, fullCatalog);
  const questRewardData = { file: QUEST_NPCS_PATH, ...questStats };
  // epic drops overlay in data/RaidBoss/c4_grand_bosses.json
  sourceFiles[GRAND_BOSS_PATH] = sha256(GRAND_BOSS_PATH);
  const grandRoot = readJson(GRAND_BOSS_PATH);
  const epicDrops = Array.isArray(grandRoot.epicDrops) ? grandRoot.epicDrops : [];
  const epicStats = { count: epicDrops.length, badBounds: 0, badNpcIds: 0, missingItemReferences: 0, badChance: 0, badMinMax: 0, entries: [] };
  for (const drop of epicDrops) {
    if (!isPlainObject(drop)) {
      epicStats.badBounds += 1;
      continue;
    }
    const npcId = drop.npcId;
    const itemId = drop.itemId;
    const min = drop.min;
    const max = drop.max;
    const chance = drop.chance;
    let bad = false;
    if (!isPositiveInteger(npcId)) { epicStats.badNpcIds += 1; bad = true; }
    if (!isPositiveInteger(itemId) || !fullCatalog.has(itemId)) { epicStats.missingItemReferences += 1; bad = true; }
    if (!isNonNegativeInteger(min) || !isNonNegativeInteger(max) || min > max) { epicStats.badMinMax += 1; bad = true; }
    if (!(typeof chance === "number" && Number.isFinite(chance) && chance >= 0 && chance <= 100)) { epicStats.badChance += 1; bad = true; }
    if (bad) epicStats.badBounds += 1;
    epicStats.entries.push({ npcId, itemId, min, max, chance });
  }
  return { sourceFiles, rewardData, questRewardData, epicDropData: epicStats };
}

// ---- embedded NPC shop buy-list data table ----
function collectRawNpcIds() {
  const ids = new Set();
  const files = [];
  const dirAbs = path.join(REPO_ROOT, "data/Npcs");
  const names = fs.readdirSync(dirAbs, { withFileTypes: true })
    .filter((entry) => entry.isFile() && !entry.name.startsWith(".") && entry.name.endsWith(".json"))
    .map((entry) => entry.name)
    .sort(compareNames);
  for (const name of names) {
    const rel = "data/Npcs/" + name;
    files.push(rel);
    const root = readJson(rel);
    if (Array.isArray(root)) {
      for (const row of root) if (isPlainObject(row) && Number.isInteger(row.selfId)) ids.add(row.selfId);
    } else if (isPlainObject(root)) {
      for (const key of ["npcs", "rows", "templates"]) {
        if (!Array.isArray(root[key])) continue;
        for (const row of root[key]) if (isPlainObject(row) && Number.isInteger(row.selfId)) ids.add(row.selfId);
      }
    }
  }
  const questRoot = readJson(QUEST_NPCS_PATH);
  if (Array.isArray(questRoot.npcs)) {
    for (const row of questRoot.npcs) if (isPlainObject(row) && Number.isInteger(row.selfId)) ids.add(row.selfId);
  }
  return { ids, files };
}

function parseInlineLateTownNpcIds() {
  const src = readText(DATA_LOADER_PATH);
  const match = /const LATE_TOWN_NPC_SPAWNS: &\[\(u32, &str, &str, &str, i32, i32, i32, i32\)\] = &\[([\s\S]*?)\];/.exec(src);
  if (!match) throw new Error(DATA_LOADER_PATH + ": LATE_TOWN_NPC_SPAWNS block not found");
  const block = match[1];
  const ids = [...block.matchAll(/\((\d+),/g)].map((entry) => Number(entry[1]));
  if (ids.length !== (block.match(/\(\d+, "/g) || []).length) throw new Error(DATA_LOADER_PATH + ": unparsed row in LATE_TOWN_NPC_SPAWNS");
  return ids;
}

function auditShopBuyLists(fullCatalog) {
  const src = readText(SHOP_DATA_PATH);
  const lists = new Map();
  for (const match of src.matchAll(/const LIST_(\d+): &\[RawShopEntry\] = &\[([\s\S]*?)\];/g)) {
    const listIndex = Number(match[1]);
    if (lists.has(listIndex)) throw new Error(SHOP_DATA_PATH + ": duplicate LIST_" + listIndex);
    const body = match[2];
    const rawEntryCount = (body.match(/RawShopEntry/g) || []).length;
    const entries = [];
    for (const entry of body.matchAll(/RawShopEntry \{ self_id: (-?\d+), base_price: (Some\(([^)]*)\)|None) \}/g)) {
      const selfId = Number(entry[1]);
      let basePrice = null;
      if (entry[2] !== "None") {
        basePrice = Number(entry[3]);
        if (!Number.isFinite(basePrice)) throw new Error(SHOP_DATA_PATH + ": non-finite base_price in LIST_" + listIndex + " for self_id " + selfId);
      }
      entries.push({ selfId, basePrice });
    }
    if (entries.length !== rawEntryCount) throw new Error(SHOP_DATA_PATH + ": parsed " + entries.length + " of " + rawEntryCount + " entries in LIST_" + listIndex);
    lists.set(listIndex, entries);
  }
  const listIndices = [...lists.keys()].sort((a, b) => a - b);
  const allListRefsMatch = /pub const ALL_LISTS: &\[&\[RawShopEntry\]\] = &\[([\s\S]*?)\];/.exec(src);
  const allListRefs = allListRefsMatch ? [...allListRefsMatch[1].matchAll(/LIST_(\d+)/g)].map((match) => Number(match[1])) : [];
  const allListsClosed = allListRefs.length === listIndices.length && allListRefs.every((value, index) => value === listIndices[index]);
  const npcBlockMatch = /pub const NPC_SHOPS: &\[NpcShopRef\] = &\[([\s\S]*?)\];/.exec(src);
  if (!npcBlockMatch) throw new Error(SHOP_DATA_PATH + ": NPC_SHOPS block not found");
  const npcBlock = npcBlockMatch[1];
  const npcShops = [...npcBlock.matchAll(/NpcShopRef \{ npc_id: (\d+), list_indices: &\[([^\]]*)\] \}/g)].map((match) => ({
    npcId: Number(match[1]),
    listIndices: [...match[2].matchAll(/\d+/g)].map((value) => Number(value[0])),
  }));
  if (npcShops.length !== (npcBlock.match(/NpcShopRef/g) || []).length) throw new Error(SHOP_DATA_PATH + ": unparsed NpcShopRef rows in NPC_SHOPS");
  const fallbackBlockMatch = /pub const FALLBACK_SHOPS: &\[FallbackShopRef\] = &\[([\s\S]*?)\];/.exec(src);
  if (!fallbackBlockMatch) throw new Error(SHOP_DATA_PATH + ": FALLBACK_SHOPS block not found");
  const fallbackBlock = fallbackBlockMatch[1];
  const fallbackShops = [...fallbackBlock.matchAll(/FallbackShopRef \{ key: "([^"]+)", list_indices: &\[([^\]]*)\] \}/g)].map((match) => ({
    key: match[1],
    listIndices: [...match[2].matchAll(/\d+/g)].map((value) => Number(value[0])),
  }));
  if (fallbackShops.length !== (fallbackBlock.match(/FallbackShopRef/g) || []).length) throw new Error(SHOP_DATA_PATH + ": unparsed FallbackShopRef rows in FALLBACK_SHOPS");
  // entry census over every declared list
  let entries = 0;
  let badSelfIds = 0;
  let missingItemTemplates = 0;
  let basePriceSome = 0;
  let basePriceNone = 0;
  let badBasePrices = 0;
  let minBasePrice = { value: null, listIndex: null, selfId: null };
  let maxBasePrice = { value: null, listIndex: null, selfId: null };
  const uniqueItemSelfIds = new Set();
  for (const listIndex of listIndices) {
    for (const entry of lists.get(listIndex)) {
      entries += 1;
      uniqueItemSelfIds.add(entry.selfId);
      if (!isPositiveInteger(entry.selfId)) badSelfIds += 1;
      if (!fullCatalog.has(entry.selfId)) missingItemTemplates += 1;
      if (entry.basePrice === null) {
        basePriceNone += 1;
      } else {
        basePriceSome += 1;
        if (!isFiniteNonNegativeNumber(entry.basePrice)) {
          badBasePrices += 1;
        } else {
          if (minBasePrice.value === null || entry.basePrice < minBasePrice.value) minBasePrice = { value: entry.basePrice, listIndex, selfId: entry.selfId };
          if (maxBasePrice.value === null || entry.basePrice > maxBasePrice.value) maxBasePrice = { value: entry.basePrice, listIndex, selfId: entry.selfId };
        }
      }
    }
  }
  // list index closure and unreferenced lists
  const referencedLists = new Set();
  let badListIndices = 0;
  let emptyListRefs = 0;
  for (const shop of npcShops) {
    if (shop.listIndices.length === 0) emptyListRefs += 1;
    for (const listIndex of shop.listIndices) {
      referencedLists.add(listIndex);
      if (!lists.has(listIndex)) badListIndices += 1;
    }
  }
  for (const shop of fallbackShops) {
    for (const listIndex of shop.listIndices) {
      referencedLists.add(listIndex);
      if (!lists.has(listIndex)) badListIndices += 1;
    }
  }
  const unreferencedLists = listIndices.filter((listIndex) => !referencedLists.has(listIndex));
  const npcIds = npcShops.map((shop) => shop.npcId);
  const duplicateNpcIds = npcIds.filter((value, index) => npcIds.indexOf(value) !== index).sort((a, b) => a - b);
  const npcShopsSorted = npcIds.every((value, index) => index === 0 || npcIds[index - 1] < value);
  const fallbackKeys = fallbackShops.map((shop) => shop.key);
  const fallbackKeysSorted = fallbackKeys.every((value, index) => index === 0 || fallbackKeys[index - 1] < value);
  const rawNpcScan = collectRawNpcIds();
  const rawNpcIds = rawNpcScan.ids;
  const rawNpcSourceFiles = rawNpcScan.files;
  const inlineLateTownNpcIds = parseInlineLateTownNpcIds();
  const inlineNpcIds = new Set(inlineLateTownNpcIds);
  let resolvedNpcReferencesInData = 0;
  let resolvedNpcReferencesInline = 0;
  let missingNpcReferences = 0;
  for (const npcId of npcIds) {
    if (rawNpcIds.has(npcId)) resolvedNpcReferencesInData += 1;
    else if (inlineNpcIds.has(npcId)) resolvedNpcReferencesInline += 1;
    else missingNpcReferences += 1;
  }
  const sourceFiles = { [SHOP_DATA_PATH]: sha256(SHOP_DATA_PATH), [DATA_LOADER_PATH]: sha256(DATA_LOADER_PATH) };
  for (const rel of rawNpcSourceFiles) sourceFiles[rel] = sha256(rel);
  return {
    sourceFiles,
    expected: {
      source: SHOP_DATA_PATH,
      lists: listIndices.length,
      allListsClosed,
      npcShops: npcShops.length,
      uniqueNpcShops: new Set(npcIds).size,
      duplicateNpcIds,
      npcShopsSorted,
      fallbackShops: fallbackShops.length,
      fallbackKeys,
      fallbackKeysSorted,
      entries,
      uniqueItemSelfIds: uniqueItemSelfIds.size,
      badSelfIds,
      missingItemTemplates,
      basePriceSome,
      basePriceNone,
      badBasePrices,
      minBasePrice,
      maxBasePrice,
      badListIndices,
      emptyListRefs,
      unreferencedLists,
      npcSourceFiles: rawNpcSourceFiles.length,
      inlineLateTownNpcIds,
      resolvedNpcReferencesInData,
      resolvedNpcReferencesInline,
      missingNpcReferences,
    },
  };
}

// ---- full C4 reference snapshot cross-check (D2-11 reconciliation) ----
function auditFullSnapshotReference(fullCatalog, localExpected) {
  const itemDoc = readJson(FULL_ITEM_SNAPSHOT_PATH);
  const recipeDoc = readJson(FULL_RECIPE_SNAPSHOT_PATH);
  if (!isPlainObject(itemDoc) || !Array.isArray(itemDoc.items) || !isPlainObject(recipeDoc) || !Array.isArray(recipeDoc.rows)) throw new Error("full C4 reference snapshots are malformed");
  const items = itemDoc.items;
  const fullIds = new Set(items.map((it) => it.id));
  const publicIds = new Set(items.filter((it) => it.public).map((it) => it.id));
  const fullFourBuildOnly = items.filter((it) => !it.public).map((it) => it.id);
  const localMissingIds = [...fullIds].filter((id) => !fullCatalog.has(id));
  const localIdsNotInFull = [...fullCatalog.keys()].filter((id) => !fullIds.has(id));
  const closeRecipes = (rows, getRefs) => {
    let references = 0; let missing = 0;
    for (const row of rows) for (const id of getRefs(row)) { references += 1; if (!fullIds.has(id)) missing += 1; }
    return { references, missingReferences: missing };
  };
  const localRows = parseRecipesOnlyRows();
  const recipePublicCsv = closeRecipes(localRows, (r) => [r.recipeItemId, ...r.materials.map((x) => x.selfId), r.productId, ...r.npcFee.map((x) => x.selfId)]);
  const recipeCanonical = closeRecipes(recipeDoc.rows, (r) => [r.scrollId, ...r.materials.map((x) => x.id), r.productId, ...r.npcFeeCanonical.map((x) => x.id)]);
  return {
    referenceFiles: { [FULL_ITEM_SNAPSHOT_PATH]: sha256(FULL_ITEM_SNAPSHOT_PATH), [FULL_RECIPE_SNAPSHOT_PATH]: sha256(FULL_RECIPE_SNAPSHOT_PATH) },
    expected: {
      itemCount: items.length, idMin: items[0].id, idMax: items[items.length - 1].id,
      idsContiguous: items.every((it, index) => it.id === index + 1),
      publicItemCount: publicIds.size, fourBuildOnlyItemCount: fullFourBuildOnly.length, fourBuildOnlyIds: fullFourBuildOnly,
      canonicalStackable: { true: items.filter((it) => it.stackable).length, false: items.filter((it) => !it.stackable).length },
      publicStackableTrue: itemDoc.counts.publicStackableTrue, publicStackableUnspecified: itemDoc.counts.publicStackableUnspecified,
      publicTrueFourBuildNormalIds: itemDoc.counts.publicTrueFourBuildNormalIds,
      localSnapshot: { fullCatalogIds: fullCatalog.size, missingIds: localMissingIds.length, missingPublicIds: localMissingIds.filter((id) => publicIds.has(id)).length, missingFourBuildOnlyIds: localMissingIds.filter((id) => !publicIds.has(id)).length, localIdsNotInFull: localIdsNotInFull.length },
      closureAgainstFullC4: {
        recipePublicCsv, recipeCanonical,
        rewards: { itemReferences: localExpected.rewards.itemReferences, missingReferences: localExpected.rewards.missingItemReferences },
        questRewards: { itemReferences: localExpected.questRewards.itemReferences, missingReferences: localExpected.questRewards.missingItemReferences },
        epicDrops: { count: localExpected.epicDrops.count, missingItemReferences: localExpected.epicDrops.missingItemReferences },
        shopBuyLists: { entries: localExpected.shopBuyLists.entries, missingItemTemplates: localExpected.shopBuyLists.missingItemTemplates },
      },
      recipeSnapshotRows: recipeDoc.rows.length,
      duplicateScroll5008: recipeDoc.duplicateScroll,
    },
  };
}

function parseRecipesOnlyRows() {
  // parseRecipeCsv() is defined below in this module; the helper is called at audit time.
  return parseRecipeCsv().recipes;
}

// ---- audit snapshot, baseline comparison and CLI ----
export function collectD2Audit() {
  const items = auditItemCatalog();
  const recipes = auditRecipes(items.fullCatalog);
  const rewards = auditRewards(items.fullCatalog);
  const shops = auditShopBuyLists(items.fullCatalog);
  const merged = {};
  for (const group of [items.sourceFiles, recipes.sourceFiles, rewards.sourceFiles, shops.sourceFiles]) {
    for (const rel of Object.keys(group)) merged[rel] = group[rel];
  }
  const sourceFiles = {};
  for (const rel of Object.keys(merged).sort(compareNames)) sourceFiles[rel] = merged[rel];
  const expected = {
    itemCatalog: items.expected.itemCatalog,
    itemStackableFlags: items.expected.itemStackableFlags,
    itemPriceMass: items.expected.itemPriceMass,
    recipes: recipes.recipeStats,
    recipeReferenceClosure: recipes.closure,
    rewards: rewards.rewardData,
    questRewards: rewards.questRewardData,
    epicDrops: rewards.epicDropData,
    shopBuyLists: shops.expected,
  };
  const fullRef = auditFullSnapshotReference(items.fullCatalog, expected);
  return { sourceFiles, referenceFiles: fullRef.referenceFiles, fullC4Reference: fullRef.expected, expected };
}

export function baselineMetadata() {
  return {
    schemaVersion: 2,
    baselineId: "d2-item-inventory-data-audit",
    description: "Read-only D2 item, recipe, reward and shop data-invariant and C4 reference-closure baseline; local snapshot reconciliation/loading is a Goal v15 one-pass clean-core runtime-equivalence obligation (issue 318/359). Counts and known-gap sets come from repository data, and sourceFiles pins the audited data snapshot with SHA-256; referenceFiles pins the public-safe full C4 item/recipe snapshots.",
    issue: ISSUE_URL,
    auditedBy: "verification/c4/data-audit/check_item_inventory_integrity.mjs",
    updateCommand: "node verification/c4/data-audit/check_item_inventory_integrity.mjs --emit-baseline > verification/c4/data-audit/d2-baseline.json",
    sourceScope: SOURCE_SCOPE,
  };
}

export function buildBaselineDocument(audit) {
  return { ...baselineMetadata(), sourceFiles: audit.sourceFiles, referenceFiles: audit.referenceFiles, fullC4Reference: audit.fullC4Reference, expected: audit.expected };
}

function formatValue(value) {
  const text = JSON.stringify(value);
  return text.length > 180 ? text.slice(0, 177) + "..." : text;
}

function diffPrimitiveArrays(expected, actual, where, out) {
  const expKeys = expected.map((value) => JSON.stringify(value));
  const actKeys = actual.map((value) => JSON.stringify(value));
  const expSet = new Set(expKeys);
  const actSet = new Set(actKeys);
  const added = actual.filter((value, index) => !expSet.has(actKeys[index]));
  const removed = expected.filter((value, index) => !actSet.has(expKeys[index]));
  if (added.length === 0 && removed.length === 0 && expKeys.length === actKeys.length) return;
  const parts = [];
  if (added.length) parts.push("new: [" + added.slice(0, 20).map(formatValue).join(", ") + (added.length > 20 ? ", ..." : "") + "]");
  if (removed.length) parts.push("no longer present: [" + removed.slice(0, 20).map(formatValue).join(", ") + (removed.length > 20 ? ", ..." : "") + "]");
  if (parts.length === 0) parts.push("order or duplicate count changed");
  out.push(where + ": count " + expected.length + " -> " + actual.length + " (" + parts.join("; ") + ")");
}

function diffArrays(expected, actual, where, out) {
  const primitive = expected.every((value) => value === null || typeof value !== "object") && actual.every((value) => value === null || typeof value !== "object");
  if (primitive) {
    diffPrimitiveArrays(expected, actual, where, out);
    return;
  }
  const expKeys = expected.map((value) => JSON.stringify(value));
  const actKeys = actual.map((value) => JSON.stringify(value));
  if (expKeys.length === actKeys.length && expKeys.every((value, index) => value === actKeys[index])) return;
  const expSet = new Set(expKeys);
  const actSet = new Set(actKeys);
  const added = actual.filter((value, index) => !expSet.has(actKeys[index]));
  const removed = expected.filter((value, index) => !actSet.has(expKeys[index]));
  const parts = [];
  if (added.length) parts.push("new: [" + added.slice(0, 8).map(formatValue).join(", ") + (added.length > 8 ? ", ..." : "") + "]");
  if (removed.length) parts.push("no longer present: [" + removed.slice(0, 8).map(formatValue).join(", ") + (removed.length > 8 ? ", ..." : "") + "]");
  if (parts.length === 0) parts.push("order changed");
  out.push(where + ": count " + expected.length + " -> " + actual.length + " (" + parts.join("; ") + ")");
}

function diffValue(expected, actual, where, out) {
  if (Array.isArray(expected) || Array.isArray(actual)) {
    if (!Array.isArray(expected) || !Array.isArray(actual)) {
      out.push(where + ": baseline " + formatValue(expected) + ", current " + formatValue(actual));
      return;
    }
    diffArrays(expected, actual, where, out);
    return;
  }
  if (isPlainObject(expected) || isPlainObject(actual)) {
    if (!isPlainObject(expected) || !isPlainObject(actual)) {
      out.push(where + ": baseline " + formatValue(expected) + ", current " + formatValue(actual));
      return;
    }
    const keys = new Set([...Object.keys(expected), ...Object.keys(actual)]);
    for (const key of [...keys].sort(compareNames)) {
      const childPath = where ? where + "." + key : key;
      if (!(key in expected)) out.push(childPath + ": new field with value " + formatValue(actual[key]));
      else if (!(key in actual)) out.push(childPath + ": field removed (baseline " + formatValue(expected[key]) + ")");
      else diffValue(expected[key], actual[key], childPath, out);
    }
    return;
  }
  if (!Object.is(expected, actual)) out.push(where + ": baseline " + formatValue(expected) + ", current " + formatValue(actual));
}

function diffSourceFiles(expected, actual, out) {
  const keys = new Set([...Object.keys(expected), ...Object.keys(actual)]);
  for (const rel of [...keys].sort(compareNames)) {
    if (!(rel in expected)) out.push("sourceFiles: added " + rel);
    else if (!(rel in actual)) out.push("sourceFiles: removed " + rel);
    else if (expected[rel] !== actual[rel]) out.push("sourceFiles: changed " + rel);
  }
}

function printSummary(expected, fullC4Reference) {
  const ic = expected.itemCatalog;
  const sf = expected.itemStackableFlags;
  const pm = expected.itemPriceMass;
  const rc = expected.recipeReferenceClosure;
  const r = expected.recipes;
  const rw = expected.rewards;
  const qr = expected.questRewards;
  const ed = expected.epicDrops;
  const sh = expected.shopBuyLists;
  console.log("D2 item/recipe/reward/shop data-invariant audit (read-only; open gaps tracked by issue 318)");
  console.log("  item catalog: " + ic.files + " files, " + ic.arrayRows + " data rows, " + ic.duplicates.length + " duplicate selfIds -> " + ic.uniqueSelfIds + " unique ids (+" + ic.grandBossItemIds.length + " grand-boss = " + ic.fullCatalogSelfIds + "); " + pm.badPrices + " bad prices, " + pm.badMasses + " bad masses; max price " + pm.maxPrice.value + " (item " + pm.maxPrice.selfId + "), max mass " + pm.maxMass.value + " (item " + pm.maxMass.selfId + ")");
  console.log("  stackable flags: " + sf.explicitTrue + " true, " + sf.explicitFalse + " false, " + sf.missingInDataItems + " missing in data/Items, " + sf.badFlagValues + " bad values (+" + sf.grandBossMissing + " grand-boss missing = " + sf.fullCatalogMissing + " full catalog)");
  console.log("  recipes: " + r.rows + " rows (" + r.dwarven + " dwarven, " + r.common + " common); " + rc.affectedRecipes + " recipes reference " + rc.distinctMissingIds + " distinct missing ids in " + rc.missingReferences + " references; " + r.duplicateRecipeItemIds.length + " duplicate scroll mapping(s), " + r.duplicateRecipeIds.length + " duplicate recipe ids");
  console.log("  rewards: " + rw.files + " files, " + rw.rows + " rows, " + rw.groups + " groups (" + rw.spoilGroups + " spoil), " + rw.itemReferences + " item refs, " + rw.missingItemReferences + " missing refs, " + (rw.badOverall + rw.badChance + rw.badMin + rw.badMax + rw.minGreaterThanMax + rw.missingOverall + rw.badGroupLists + rw.badGroups + rw.badItemsLists + rw.badItemEntries + rw.badItemSelfIds) + " bound/structure issues, " + rw.overallOver100.groups + " overall>100 (max " + rw.overallOver100.max + ")");
  console.log("  quest rewards: " + qr.rows + " rows, " + qr.groups + " groups (" + qr.spoilGroups + " spoil), " + qr.itemReferences + " refs, " + qr.missingItemReferences + " missing refs; epic drops: " + ed.count + " rows, " + ed.missingItemReferences + " missing item refs, " + ed.badBounds + " bound issues");
  console.log("  shops: " + sh.lists + " lists, " + sh.npcShops + " NPCs, " + sh.fallbackShops + " fallback keys, " + sh.entries + " entries, " + sh.uniqueItemSelfIds + " unique items, " + sh.missingItemTemplates + " missing templates, " + sh.basePriceNone + " fallback prices, " + sh.badBasePrices + " bad prices, " + sh.badListIndices + " bad list indices; NPC refs " + sh.resolvedNpcReferencesInData + " data + " + sh.resolvedNpcReferencesInline + " inline, " + sh.missingNpcReferences + " missing (" + sh.npcSourceFiles + " NPC data files hashed)");
  const fr = fullC4Reference;
  console.log("  full C4 reference: " + fr.itemCount + " items (" + fr.publicItemCount + " public + " + fr.fourBuildOnlyItemCount + " four-build-only), canonical stackable " + fr.canonicalStackable.true + "/" + fr.canonicalStackable.false + "; local " + fr.localSnapshot.fullCatalogIds + " ids, " + fr.localSnapshot.missingIds + " missing (" + fr.localSnapshot.missingPublicIds + " public + " + fr.localSnapshot.missingFourBuildOnlyIds + " four-build-only); closure missing: recipes " + fr.closureAgainstFullC4.recipePublicCsv.missingReferences + "/" + fr.closureAgainstFullC4.recipeCanonical.missingReferences + ", rewards " + fr.closureAgainstFullC4.rewards.missingReferences + ", shops " + fr.closureAgainstFullC4.shopBuyLists.missingItemTemplates);
}

function printUsage() {
  console.log("Usage: node verification/c4/data-audit/check_item_inventory_integrity.mjs [--check | --json | --emit-baseline]");
  console.log("  --check          (default) compare computed audit snapshot with verification/c4/data-audit/d2-baseline.json");
  console.log("  --json           print the computed source manifest and snapshot as JSON (no baseline comparison)");
  console.log("  --emit-baseline  print a refreshed baseline document to stdout (never writes files)");
  console.log("The audit is read-only. A drift failure means: review the data change, then emit a new baseline and regenerate oracle vectors.");
}

function main(argv) {
  if (argv.includes("--help") || argv.includes("-h")) {
    printUsage();
    return 0;
  }
  const allowed = new Set(["--check", "--json", "--emit-baseline"]);
  const unknown = argv.filter((arg) => !allowed.has(arg));
  if (unknown.length) {
    console.error("Unknown argument(s): " + unknown.join(", "));
    printUsage();
    return 2;
  }
  const requested = [...new Set(argv.filter((arg) => allowed.has(arg)))];
  if (requested.length > 1) {
    console.error("Choose one mode: --check, --json or --emit-baseline");
    return 2;
  }
  const mode = requested[0] || "--check";
  let audit;
  try {
    audit = collectD2Audit();
  } catch (err) {
    console.error("ERROR: D2 data audit could not read repository data: " + (err && err.message ? err.message : String(err)));
    return 2;
  }
  if (mode === "--json") {
    console.log(JSON.stringify({ sourceFiles: audit.sourceFiles, referenceFiles: audit.referenceFiles, fullC4Reference: audit.fullC4Reference, expected: audit.expected }, null, 2));
    return 0;
  }
  if (mode === "--emit-baseline") {
    console.log(JSON.stringify(buildBaselineDocument(audit), null, 2));
    return 0;
  }
  let baseline;
  try {
    baseline = readJson("verification/c4/data-audit/d2-baseline.json");
  } catch (err) {
    console.error("ERROR: cannot read verification/c4/data-audit/d2-baseline.json: " + (err && err.message ? err.message : String(err)));
    console.error("Create the baseline from a reviewed snapshot with --emit-baseline.");
    return 2;
  }
  if (!isPlainObject(baseline) || !isPlainObject(baseline.sourceFiles) || !isPlainObject(baseline.referenceFiles) || !isPlainObject(baseline.fullC4Reference) || !isPlainObject(baseline.expected)) {
    console.error("ERROR: verification/c4/data-audit/d2-baseline.json must contain sourceFiles, referenceFiles, fullC4Reference and expected objects");
    return 2;
  }
  printSummary(audit.expected, audit.fullC4Reference);
  const diffs = [];
  diffSourceFiles(baseline.sourceFiles, audit.sourceFiles, diffs);
  diffSourceFiles(baseline.referenceFiles, audit.referenceFiles, diffs);
  diffValue(baseline.fullC4Reference, audit.fullC4Reference, "fullC4Reference", diffs);
  diffValue(baseline.expected, audit.expected, "expected", diffs);
  if (diffs.length) {
    console.error("");
    console.error("FAIL: D2 data-invariant baseline drift (" + diffs.length + " difference(s)); review the data change, then re-baseline and regenerate vectors:");
    for (const line of diffs.slice(0, 80)) console.error("  - " + line);
    if (diffs.length > 80) console.error("  ... and " + (diffs.length - 80) + " more difference(s)");
    console.error("  node verification/c4/data-audit/check_item_inventory_integrity.mjs --emit-baseline > verification/c4/data-audit/d2-baseline.json");
    console.error("  node verification/c4/gen-oracle-vectors.mjs");
    return 1;
  }
  console.log("OK: matches d2-baseline.json (" + Object.keys(audit.sourceFiles).length + " source files, " + Object.keys(audit.expected).length + " audit sections; baselineId " + String(baseline.baselineId) + ")");
  return 0;
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) process.exit(main(process.argv.slice(2)));
