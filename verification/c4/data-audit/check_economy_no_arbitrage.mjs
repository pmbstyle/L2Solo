#!/usr/bin/env node
// NPC economy no-arbitrage audit over real C4 item, shop buy-list, and recipe data.
//
// Properties verified (with taxPct in 0..=15):
//   1. Shop round-trip: for every shop entry with basePrice > 0 and item template price > 0,
//      npcBuyPrice(item.price) <= shopSellPrice(basePrice, taxPct).
//      (If npcBuyPrice > shopSellPrice, a player prints infinite Adena buying and immediately selling back.)
//   2. Recipe craft-to-NPC-vendor loop (100% deterministic recipes whose ingredients are ALL sold
//      in NPC shops): product npcBuyPrice <= sum(ingredient shopSellPrice).
//
// Usage:
//   node verification/c4/data-audit/check_economy_no_arbitrage.mjs [--check | --json | --emit-baseline | --selftest]

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, "../../..");
const BASELINE_PATH = path.join(__dirname, "economy-arbitrage-baseline.json");

const EXCLUDED_ITEM_FILES = new Set([
  "dimensional_diamond_exchanges.json",
  "soul_crystals.json",
  "weapon_sa.json",
  "weapon_sa_exchanges.json",
  "c4_unseal.json",
]);

function npcBuyPrice(itemPrice) {
  if (!Number.isFinite(itemPrice) || itemPrice <= 0) return 0;
  return Math.max(1, Math.floor(itemPrice / 2));
}

function shopSellPrice(basePrice, taxPct) {
  if (!Number.isFinite(basePrice) || basePrice <= 0) return 0;
  const base = Math.floor(basePrice);
  const tax = Math.floor((base * taxPct) / 100);
  return base + tax;
}

function loadItemPrices(itemsDir) {
  const prices = new Map();
  let files = 0;
  function walk(dir) {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        walk(full);
      } else if (entry.name.endsWith(".json") && !EXCLUDED_ITEM_FILES.has(entry.name)) {
        const parsed = JSON.parse(fs.readFileSync(full, "utf8"));
        if (!Array.isArray(parsed)) continue;
        files += 1;
        for (const row of parsed) {
          const id = row?.selfId;
          const price = row?.template?.price;
          const name = row?.template?.name ?? "";
          if (typeof id === "number" && typeof price === "number" && !prices.has(id)) {
            prices.set(id, { price, name });
          }
        }
      }
    }
  }
  walk(itemsDir);
  return { prices, files };
}

function loadShopEntries(buyListsPath) {
  const src = fs.readFileSync(buyListsPath, "utf8");
  const listMatches = [...src.matchAll(/const (LIST_\d+): &\[RawShopEntry\] = &\[([^\]]*)\];/g)];
  const entries = [];
  const cheapestShopPrice = new Map();
  for (const [, listName, body] of listMatches) {
    for (const m of body.matchAll(/RawShopEntry\s*\{\s*self_id:\s*(-?\d+),\s*base_price:\s*(None|Some\(([\d.]+)\))\s*\}/g)) {
      const itemId = Number(m[1]);
      const basePrice = m[2] === "None" ? null : Number(m[3]);
      entries.push({ listName, itemId, basePrice });
      if (basePrice !== null && basePrice > 0) {
        const prev = cheapestShopPrice.get(itemId);
        if (prev === undefined || basePrice < prev) {
          cheapestShopPrice.set(itemId, basePrice);
        }
      }
    }
  }
  return { listCount: listMatches.length, entries, cheapestShopPrice };
}

function parseMaterialList(raw) {
  const out = [];
  for (const m of raw.matchAll(/\[(\d+)\((\d+)\)\]/g)) {
    out.push({ itemId: Number(m[1]), count: Number(m[2]) });
  }
  return out;
}

function loadRecipes(recipesCsvPath) {
  const lines = fs.readFileSync(recipesCsvPath, "utf8").split(/\r?\n/).filter((l) => l.trim() && !l.startsWith("#"));
  const recipes = [];
  for (const line of lines) {
    const parts = line.split(";");
    if (parts.length < 12) continue;
    const recipeId = Number(parts[2]);
    const materials = parseMaterialList(parts[5]);
    const productItemId = Number(parts[6]);
    const productCount = Number(parts[7]);
    const successRate = Number(parts[11]);
    if (!Number.isFinite(recipeId) || !Number.isFinite(productItemId) || !Number.isFinite(productCount)) {
      continue;
    }
    recipes.push({
      recipeId,
      name: parts[1],
      materials,
      productItemId,
      productCount,
      successRate,
    });
  }
  return recipes;
}

export function evaluateEconomy(itemPrices, shopEntries, cheapestShopPrice, recipes, taxPct = 0) {
  const shopArbitrage = [];
  const shopEffectivePrices = new Map(cheapestShopPrice);
  for (const entry of shopEntries) {
    const item = itemPrices.get(entry.itemId);
    if (!item || item.price <= 0) continue;
    const effectiveBase = entry.basePrice !== null && entry.basePrice > 0 ? entry.basePrice : item.price;
    const prev = shopEffectivePrices.get(entry.itemId);
    if (prev === undefined || effectiveBase < prev) {
      shopEffectivePrices.set(entry.itemId, effectiveBase);
    }
    const buyFromPlayer = npcBuyPrice(item.price);
    const sellToPlayer = shopSellPrice(effectiveBase, taxPct);
    if (buyFromPlayer > sellToPlayer) {
      shopArbitrage.push({
        list: entry.listName,
        itemId: entry.itemId,
        name: item.name,
        buyFromPlayer,
        sellToPlayer,
        profit: buyFromPlayer - sellToPlayer,
      });
    }
  }
  shopArbitrage.sort((a, b) => a.itemId - b.itemId || a.list.localeCompare(b.list));

  const recipeArbitrage = [];
  let fullyVendorableRecipes = 0;
  for (const rec of recipes) {
    if (rec.materials.length === 0 || rec.productCount <= 0) continue;
    const prod = itemPrices.get(rec.productItemId);
    if (!prod || prod.price <= 0) continue;
    let totalCost = 0;
    let allSold = true;
    for (const mat of rec.materials) {
      const unitBase = shopEffectivePrices.get(mat.itemId);
      if (unitBase === undefined) {
        allSold = false;
        break;
      }
      totalCost += shopSellPrice(unitBase, taxPct) * mat.count;
    }
    if (!allSold) continue;
    fullyVendorableRecipes += 1;
    const expectedRevenue = npcBuyPrice(prod.price) * rec.productCount * (rec.successRate / 100);
    if (expectedRevenue > totalCost) {
      recipeArbitrage.push({
        recipeId: rec.recipeId,
        name: rec.name,
        productItemId: rec.productItemId,
        productCount: rec.productCount,
        successRate: rec.successRate,
        expectedRevenue,
        totalCost,
        profit: expectedRevenue - totalCost,
      });
    }
  }
  recipeArbitrage.sort((a, b) => a.recipeId - b.recipeId);

  return {
    taxPct,
    shopArbitrage,
    recipeArbitrage,
    fullyVendorableRecipes,
  };
}

function computeSnapshot() {
  const { prices, files } = loadItemPrices(path.join(REPO_ROOT, "data/Items"));
  const { listCount, entries, cheapestShopPrice } = loadShopEntries(
    path.join(REPO_ROOT, "crates/l2-items-core/src/npc_shop_buy_lists_data.rs"),
  );
  const recipes = loadRecipes(path.join(REPO_ROOT, "data/Recipes/recipes.csv"));
  const zeroTax = evaluateEconomy(prices, entries, cheapestShopPrice, recipes, 0);
  const maxTax = evaluateEconomy(prices, entries, cheapestShopPrice, recipes, 15);
  return {
    auditId: "c4-economy-no-arbitrage",
    counts: {
      itemFiles: files,
      uniqueItems: prices.size,
      shopLists: listCount,
      shopEntries: entries.length,
      recipes: recipes.length,
      fullyVendorableRecipes: zeroTax.fullyVendorableRecipes,
      shopArbitrageAt0Tax: zeroTax.shopArbitrage.length,
      shopArbitrageAt15Tax: maxTax.shopArbitrage.length,
      recipeArbitrageAt0Tax: zeroTax.recipeArbitrage.length,
    },
    witnesses: {
      shopArbitrage: zeroTax.shopArbitrage,
      recipeArbitrage: zeroTax.recipeArbitrage,
    },
  };
}

function runSelftest() {
  const prices = new Map([
    [1, { price: 100, name: "Normal Sword" }],
    [2, { price: 100, name: "Bad Arbitrage Sword" }],
    [3, { price: 10, name: "Cheap Ore" }],
    [4, { price: 500, name: "Overpriced Crafted" }],
  ]);
  const shops = [
    { listName: "LIST_0", itemId: 1, basePrice: 100 },
    { listName: "LIST_0", itemId: 2, basePrice: 10 },
    { listName: "LIST_0", itemId: 3, basePrice: 10 },
  ];
  const cheapest = new Map([
    [1, 100],
    [2, 10],
    [3, 10],
  ]);
  const recipes = [
    {
      recipeId: 1,
      name: "arb_recipe",
      materials: [{ itemId: 3, count: 2 }],
      productItemId: 4,
      productCount: 1,
      successRate: 100,
    },
  ];
  const res = evaluateEconomy(prices, shops, cheapest, recipes, 0);
  if (res.shopArbitrage.length !== 1 || res.shopArbitrage[0].itemId !== 2) {
    throw new Error(`selftest expected shop arbitrage witness item 2, got ${JSON.stringify(res.shopArbitrage)}`);
  }
  if (res.recipeArbitrage.length !== 1 || res.recipeArbitrage[0].recipeId !== 1) {
    throw new Error(`selftest expected recipe arbitrage witness 1, got ${JSON.stringify(res.recipeArbitrage)}`);
  }
  const clean = evaluateEconomy(prices, [shops[0], shops[2]], new Map([[1, 100], [3, 10]]), [], 0);
  if (clean.shopArbitrage.length !== 0 || clean.recipeArbitrage.length !== 0) {
    throw new Error(`selftest expected clean economy, got ${JSON.stringify(clean)}`);
  }
  // Taxed shop check (15% tax raises price 10 -> 11, still arbitrage vs buyback 50).
  const taxed = evaluateEconomy(prices, shops, cheapest, recipes, 15);
  if (taxed.shopArbitrage.length !== 1 || taxed.shopArbitrage[0].sellToPlayer !== 11) {
    throw new Error(`selftest expected taxed sellPrice 11, got ${JSON.stringify(taxed.shopArbitrage)}`);
  }
  // basePrice === null falls back to item.price; partial-vendorable recipe is skipped.
  const fallbackShops = [{ listName: "LIST_1", itemId: 1, basePrice: null }];
  const partialRecipes = [
    {
      recipeId: 2,
      name: "partial_recipe",
      materials: [{ itemId: 3, count: 1 }, { itemId: 999, count: 1 }],
      productItemId: 4,
      productCount: 1,
      successRate: 100,
    },
  ];
  const fbRes = evaluateEconomy(prices, fallbackShops, new Map([[1, 100], [3, 10]]), partialRecipes, 0);
  if (fbRes.shopArbitrage.length !== 0 || fbRes.fullyVendorableRecipes !== 0) {
    throw new Error(`selftest expected fallback clean + partial skipped, got ${JSON.stringify(fbRes)}`);
  }
  // Fractional successRate (<100%) still flags positive expected profit accurately.
  const fracRecipes = [
    {
      recipeId: 3,
      name: "frac_recipe",
      materials: [{ itemId: 3, count: 2 }],
      productItemId: 4,
      productCount: 1,
      successRate: 60,
    },
  ];
  const fracRes = evaluateEconomy(prices, [shops[2]], new Map([[3, 10]]), fracRecipes, 0);
  if (fracRes.recipeArbitrage.length !== 1 || fracRes.recipeArbitrage[0].profit !== 130) {
    throw new Error(`selftest expected frac profit 130, got ${JSON.stringify(fracRes.recipeArbitrage)}`);
  }
  console.log("SELFTEST OK: check_economy_no_arbitrage (0%/15% tax, null fallback, partial & fractional recipes, clean control)");
}

function main() {
  const args = process.argv.slice(2);
  if (args.includes("--selftest")) {
    runSelftest();
    return;
  }
  const snapshot = computeSnapshot();
  if (args.includes("--json") || args.includes("--emit-baseline")) {
    console.log(JSON.stringify(snapshot, null, 2));
    return;
  }
  if (args.length > 0 && !args.includes("--check")) {
    console.error(`Unknown arg(s): ${args.join(" ")}`);
    process.exit(2);
  }
  if (!fs.existsSync(BASELINE_PATH)) {
    console.error(`Missing baseline: ${BASELINE_PATH}`);
    process.exit(1);
  }
  const baseline = JSON.parse(fs.readFileSync(BASELINE_PATH, "utf8"));
  const curJson = JSON.stringify(snapshot);
  const baseJson = JSON.stringify(baseline);
  if (curJson !== baseJson) {
    console.error("FAIL: economy no-arbitrage snapshot drifted from baseline");
    console.error("  baseline counts:", JSON.stringify(baseline.counts));
    console.error("  current  counts:", JSON.stringify(snapshot.counts));
    process.exit(1);
  }
  console.log(
    `OK: economy no-arbitrage matches baseline (${snapshot.counts.uniqueItems} items, ${snapshot.counts.shopEntries} shop entries, ${snapshot.counts.fullyVendorableRecipes} vendorable recipes; shopArb=${snapshot.counts.shopArbitrageAt0Tax}, recipeArb=${snapshot.counts.recipeArbitrageAt0Tax})`,
  );
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main();
}
