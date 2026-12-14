'use strict';

const { isMainThread } = require('node:worker_threads');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const ClanCrafting = require('../../Clan/ClanCraftingPolicy');
const DataCache = invoke('GameServer/DataCache');
const BotMarketPricing = invoke('GameServer/Bot/Economy/BotMarketPricing');
const C4RecipeItems = invoke('GameServer/Items/C4RecipeItems');
const origByItem = C4RecipeItems.resolve;
const origById = C4RecipeItems.resolveByRecipeId;
const origByProduct = C4RecipeItems.resolveByProductId;
const C4EnchantScrolls = invoke('GameServer/Items/C4EnchantScrolls');
const C4Unseal = invoke('GameServer/Items/C4Unseal');
const CraftShopService = invoke('GameServer/Bot/Economy/CraftShopService');
const ClanSimulationConfig = invoke('GameServer/Clan/ClanSimulationConfig');
const InventoryLimits = require('../../Inventory/InventoryLimits');
const ArrowStock = require('../../Inventory/ArrowStock');
const Diagnostics = require('./EconomyDiagnostics');
const { isBotAccount } = require('../../AfkTrade/BoardRules');
const { eventEnabled: christmasEnabled } = require('../../Events/Christmas');
const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'NativeItemDisposition', 'botEcoDispGradeIndex', 'botEcoDispGnomeStock', 'botEcoDispInventorySlotCount',
    'botEcoDispSoloSaleSlotLimit', 'botEcoDispReservedCombinationAmounts', 'botEcoDispCapDeferredInputs',
    'botEcoDispKitGear', 'botEcoDispKeptStock', 'botEcoDispSaleSummary'
]);

const INVENTORY_SLOT_LIMIT = 80, NPC_ONLY_CLEANUP_MIN_SLOTS = 20, NPC_LIQUIDATION_MAX_UNIT_PRICE = 1000;
const WAREHOUSE_GEAR_MIN_BASE_PRICE = 1000, SALE_WALKS = 4;
const NPC_ONLY_KINDS = ['Other.Recipe', 'Other.Spellbook'];
const CLAN_PROGRESSION_ITEM_IDS = new Set([1419]);
const NO_OPTIONS = Object.freeze({}), EMPTY_ARR = Object.freeze([]);
const saleWalks = new WeakMap();

let reservationScope = null, StarterItemCatalog = null, CraftWarehousePolicy = null, skillBookIds = null;
let boardSource = () => isMainThread ? invoke('GameServer/AfkTrade/AfkTradeService').boardIndex() : null;
function useBoard(source) { boardSource = source; }

const toU32 = v => { const n = Number(v); return Number.isSafeInteger(n) && n >= 0 && n <= 0xffffffff ? n : 0; };
const optU32 = v => { const n = Number(v); return Number.isSafeInteger(n) && n > 0 && n <= 0xffffffff ? n : undefined; };
const optI32 = v => { const n = Number(v); return Number.isSafeInteger(n) && n >= -0x80000000 && n <= 0x7fffffff ? n : undefined; };
const optStr = v => v == null || v === '' ? undefined : String(v);
const optNum = v => { const n = Number(v); return Number.isFinite(n) && n > 0 ? n : undefined; };
const safeInt = v => { const n = Number(v); return Number.isSafeInteger(n) ? n : 0; };
const actorVal = (item, prop, method) => item?.[method] ? item[method]() : item?.[prop];
const itemId = (item, tpl) => toU32(actorVal(item, 'selfId', 'fetchSelfId') ?? tpl?.selfId);
const itemKind = item => optStr(actorVal(item, 'kind', 'fetchKind'));
const itemName = (item, tpl) => optStr(item?.name ?? tpl?.template?.name);
const itemTplKind = (item, tpl) => optStr(item?.template?.kind ?? tpl?.template?.kind);
const templateFor = selfId => ItemTemplateIndex.findLast(DataCache.items, selfId, templateFor) || null;
const gradeIndex = rank => loadNative().botEcoDispGradeIndex(optStr(rank));

let catalog = null, itemsRef = null, itemsLen = -1, recipesRef = null, newbieRef = null, newbieLen = -1;
let unsealRef = null, enchantRef = null, npcPricesRef = null;
let acqRev = -1, acqHasSource = null, acqAllowsRecipe = null, acqOverrideSig = '';
let acqAdmitted = new Set(), acqCheckedExtra = new Set(), acqAllowedRecipes = [];
const loadedRecipeIds = new Set();
let lastOverrideSig = '', overrideRawRecipes = [];

const packRecipe = r => ({
    recipeId: toU32(r?.recipeId), recipeItemId: toU32(r?.recipeItemId), productId: toU32(r?.productId),
    productCount: Number(r?.productCount || 0), recipeType: String(r?.type || ''),
    materials: (r?.materials || []).map(m => ({ selfId: toU32(m?.selfId), amount: Number(m?.amount || 0) }))
});
const hasUnknownRid = rid => { const id = toU32(rid); return id > 0 && !loadedRecipeIds.has(id); };
const planHasUnknown = p => Boolean(p && (hasUnknownRid(p.recipeId) || Object.values(p.componentRecipes || {}).some(hasUnknownRid)));
function stateHasUnknown(state) {
    const s = state?.stats;
    if (!s) return false;
    for (let r = s.equipmentPlan, d = 0; r && d < 16; r = r.inputPreparation, d++) if (planHasUnknown(r)) return true;
    return [s.shotCraft?.preparing?.recipeId, s.wealthCraft?.recipeId, s.shotCraft?.series?.recipeId, s.shotRecipeDemand?.recipeId].some(hasUnknownRid);
}
function syncRecipeOverrides(opts) {
    const byItemP = C4RecipeItems.resolve !== origByItem, byIdP = C4RecipeItems.resolveByRecipeId !== origById, byProdP = C4RecipeItems.resolveByProductId !== origByProduct;
    const patched = byItemP || byIdP || byProdP;
    if (!opts.itemId && !opts.recipeId && !opts.plan && !opts.state && !opts.candidates) {
        if (!patched && lastOverrideSig) { lastOverrideSig = ''; overrideRawRecipes = []; catalog.setOverrideRecipes([]); }
        return;
    }
    if (!patched && !lastOverrideSig && !hasUnknownRid(opts.recipeId) && !planHasUnknown(opts.plan) && !stateHasUnknown(opts.state)) return;
    const collected = new Map(), seen = new Set();
    const visit = (r, isOvr, depth) => {
        if (!r || typeof r !== 'object') return;
        const rid = toU32(r.recipeId), pid = toU32(r.productId), iid = toU32(r.recipeItemId), key = `${rid}:${pid}:${iid}`;
        if (!rid && !pid && !iid) return;
        if (isOvr && !collected.has(key)) collected.set(key, r);
        if (depth >= 4 || seen.has(key) || !Array.isArray(r.materials)) return;
        seen.add(key);
        for (const m of r.materials) {
            const mid = toU32(m?.selfId), sub = mid ? C4RecipeItems.resolveByProductId(mid) : null;
            if (sub) visit(sub, !loadedRecipeIds.has(toU32(sub.recipeId)) || (byProdP && sub !== origByProduct(mid)), depth + 1);
        }
    };
    const check = (fn, orig, isP, skipLoaded, raw) => {
        const id = toU32(raw), r = id && (isP || (skipLoaded && !loadedRecipeIds.has(id))) ? fn(id) : null;
        if (r) visit(r, !loadedRecipeIds.has(toU32(r.recipeId)) || (isP && r !== orig(id)), 0);
    };
    const checkPlan = p => {
        if (!p) return;
        check(C4RecipeItems.resolveByRecipeId, origById, byIdP, true, p.recipeId);
        for (const rid of Object.values(p.componentRecipes || {})) check(C4RecipeItems.resolveByRecipeId, origById, byIdP, true, rid);
        if (byProdP) for (const m of p.materials || []) check(C4RecipeItems.resolveByProductId, origByProduct, true, false, m?.selfId);
    };
    check(C4RecipeItems.resolve, origByItem, byItemP, false, opts.itemId);
    check(C4RecipeItems.resolveByRecipeId, origById, byIdP, true, opts.recipeId);
    checkPlan(opts.plan);
    if (opts.state) {
        const s = opts.state.stats;
        for (let r = s?.equipmentPlan, d = 0; r && d < 16; r = r.inputPreparation, d++) checkPlan(r);
        for (const rid of [s?.shotCraft?.preparing?.recipeId, s?.wealthCraft?.recipeId, s?.shotCraft?.series?.recipeId, s?.shotRecipeDemand?.recipeId]) {
            check(C4RecipeItems.resolveByRecipeId, origById, byIdP, true, rid);
        }
        if (byItemP) for (const id of Object.keys(opts.state.inventory || {})) check(C4RecipeItems.resolve, origByItem, true, false, id);
    }
    if (byItemP && opts.candidates) for (const c of opts.candidates) check(C4RecipeItems.resolve, origByItem, true, false, c?.selfId);
    const rawList = [...collected.values()].sort((a, b) => toU32(a.recipeId) - toU32(b.recipeId) || toU32(a.productId) - toU32(b.productId) || toU32(a.recipeItemId) - toU32(b.recipeItemId));
    const overrides = rawList.map(packRecipe);
    const sig = overrides.map((r, i) => `${r.recipeId}:${r.recipeItemId}:${r.productId}:${r.productCount}:${r.recipeType}:${Number(rawList[i]?.successRate || 0)}:${r.materials.map(m => `${m.selfId}*${m.amount}`).join(',')}`).join(';');
    if (sig !== lastOverrideSig) { lastOverrideSig = sig; overrideRawRecipes = rawList; catalog.setOverrideRecipes(overrides); }
}

function cat(opts = NO_OPTIONS) {
    const { npc = false, acq = false, extraIds = null } = opts;
    const items = Array.isArray(DataCache.items) ? DataCache.items : EMPTY_ARR;
    const newbie = DataCache.newbieItems || EMPTY_ARR;
    const recipesObj = C4RecipeItems.loadRecipeItems();
    const nativeSrc = C4RecipeItems.nativeSource?.();
    const rawRecipes = nativeSrc?.recipeItems === recipesObj ? nativeSrc.rows : Object.values(recipesObj || {});
    if (!catalog || itemsRef !== items || itemsLen !== items.length || recipesRef !== recipesObj || newbieRef !== newbie || newbieLen !== newbie.length) {
        StarterItemCatalog ||= require('../../Knowledge/StarterItemCatalog');
        skillBookIds ||= [...new Set(require('../../../../data/Skills/c4-skill-books.json').skills.map(([, id]) => toU32(id)).filter(Boolean))];
        const packedItems = items.map(e => ({
            selfId: toU32(e?.selfId), name: String(e?.template?.name || ''), kind: String(e?.template?.kind || ''),
            class2: optI32(e?.template?.class2), price: Number(e?.template?.price || 0), mass: Number(e?.template?.mass || 0),
            stackable: typeof e?.etc?.stackable === 'boolean' ? e.etc.stackable : undefined,
            rank: String(e?.etc?.rank || ''), slot: toU32(e?.etc?.slot), cristals: Number(e?.etc?.cristals || 0)
        }));
        const packedRecipes = rawRecipes.map(packRecipe);
        loadedRecipeIds.clear();
        for (const r of packedRecipes) if (r.recipeId > 0) loadedRecipeIds.add(r.recipeId);
        catalog = new (loadNative().NativeItemDisposition)(packedItems, packedRecipes,
            [...StarterItemCatalog.snapshotIds(newbie, isStarterEquipment)], skillBookIds);
        itemsRef = items; itemsLen = items.length; recipesRef = recipesObj; newbieRef = newbie; newbieLen = newbie.length;
        unsealRef = null; enchantRef = null; npcPricesRef = null; acqRev = -1; acqOverrideSig = ''; lastOverrideSig = ''; overrideRawRecipes = [];
    }
    if (unsealRef !== C4Unseal.recipes) {
        unsealRef = C4Unseal.recipes;
        catalog.setUnsealPairs((unsealRef || EMPTY_ARR).map(r => ({ sourceId: toU32(r.sourceId), productId: toU32(r.productId) })));
    }
    if (enchantRef !== C4EnchantScrolls.ENCHANT_SCROLLS) {
        enchantRef = C4EnchantScrolls.ENCHANT_SCROLLS;
        catalog.setEnchantScrollIds(Object.keys(enchantRef || {}).map(toU32));
    }
    if (npc) {
        const rows = BotMarketPricing.npcPriceRows();
        if (npcPricesRef !== rows) {
            npcPricesRef = rows;
            catalog.setNpcPrices((rows || []).map(r => ({ selfId: toU32(r.selfId), price: Number(r.price || 0) })));
        }
    }
    syncRecipeOverrides(opts);
    if (acq) {
        const Sources = invoke('GameServer/Items/ItemAcquisitionCatalog'), rev = Sources.revision?.() ?? 0;
        if (acqRev !== rev || acqHasSource !== Sources.hasSource || acqAllowsRecipe !== Sources.allowsRecipe || acqOverrideSig !== lastOverrideSig) {
            const admitted = new Set();
            const tryId = raw => { const id = toU32(raw); if (id > 0 && !admitted.has(id) && Sources.hasSource(id)) admitted.add(id); };
            for (const e of items) tryId(e?.selfId);
            for (const r of rawRecipes) { tryId(r?.recipeItemId); tryId(r?.productId); }
            for (const r of overrideRawRecipes) { tryId(r?.recipeItemId); tryId(r?.productId); }
            for (const id of extraIds || EMPTY_ARR) tryId(id);
            acqAdmitted = admitted; acqCheckedExtra = new Set();
            const overById = new Map(overrideRawRecipes.map(r => [toU32(r?.recipeId), r])), allowed = new Set();
            for (const r of rawRecipes) { const rid = toU32(r?.recipeId), eff = overById.get(rid) || r; if (rid > 0 && Sources.allowsRecipe(eff)) allowed.add(rid); }
            for (const r of overrideRawRecipes) { const rid = toU32(r?.recipeId); if (rid > 0 && Sources.allowsRecipe(r)) allowed.add(rid); }
            acqAllowedRecipes = [...allowed];
            acqRev = rev; acqHasSource = Sources.hasSource; acqAllowsRecipe = Sources.allowsRecipe; acqOverrideSig = lastOverrideSig;
            catalog.setAcquisitionSources([...acqAdmitted], acqAllowedRecipes);
        } else if (extraIds) {
            let added = false;
            for (const raw of extraIds) {
                const id = toU32(raw);
                if (id > 0 && !acqAdmitted.has(id) && !acqCheckedExtra.has(id)) {
                    acqCheckedExtra.add(id);
                    if (Sources.hasSource(id)) { acqAdmitted.add(id); added = true; }
                }
            }
            if (added) catalog.setAcquisitionSources([...acqAdmitted], acqAllowedRecipes);
        }
    }
    return catalog;
}

const packIdAmountMap = obj => Object.entries(obj || {}).flatMap(([k, v]) => toU32(k) > 0 ? [{ selfId: toU32(k), amount: Number(v || 0) }] : []);
const unpackIdAmountMap = rows => Object.fromEntries(rows.map(r => [r.selfId, r.amount]));
const packRows = rows => (rows || []).map(r => ({ selfId: toU32(r?.selfId), amount: Number(r?.amount || 0) }));
const packGnomeRow = (state, selfId) => {
    const row = state?.stats?.gnomeStock?.[Number(selfId)];
    return row ? { cost: Number(row.cost), ceiling: optNum(row.ceiling) } : undefined;
};
const packItem = (item, tpl) => ({
    selfId: itemId(item, tpl), name: itemName(item, tpl), kind: itemKind(item),
    templateKind: tpl !== undefined ? String(tpl?.template?.kind || '') : itemTplKind(item, tpl),
    templatePrice: tpl !== undefined ? (Math.max(0, Number(tpl?.template?.price || 0)) || 0) : undefined,
    rank: optStr(item?.rank), amount: Number(item?.amount || 0), enchant: Number(item?.enchant || 0),
    stackable: typeof item?.stackable === 'boolean' ? item.stackable : undefined, equipped: Boolean(item?.equipped),
    equippedCount: item?.equippedCount != null ? Number(item.equippedCount) : undefined,
    instances: Array.isArray(item?.instances) ? item.instances.map(i => ({
        id: Number(i?.id || 0), enchant: Number(i?.enchant || 0), amount: Number(i?.amount || 0), equipped: Boolean(i?.equipped)
    })) : undefined,
    npcComparable: typeof item?.npcComparable === 'boolean' ? item.npcComparable : undefined,
    starterMobLootAmount: Number(item?.starterMobLootAmount || 0), protected: Boolean(item?.protected),
    acceptedCustomer: Boolean(item?.acceptedCustomer), assignedClan: Boolean(item?.assignedClan),
    available: typeof item?.available === 'boolean' ? item.available : undefined,
    protectedAmount: Number(item?.protectedAmount || 0), reservedAmount: Number(item?.reservedAmount || 0)
});
const packInventory = state => Object.values(state?.inventory || {}).map(item => packItem(item));
const packEventCfg = state => {
    const ss = require('../../Events/SevenSigns/Rules').settings();
    return { isBotAccount: isBotAccount(state?.accountName), christmasEventEnabled: Boolean(christmasEnabled()),
        sevenSignsBotParticipation: Boolean(ss.enabled && ss.botParticipation) };
};
const packPlan = plan => !plan ? undefined : ({
    status: String(plan.status || ''), reason: String(plan.reason || ''), strategy: String(plan.strategy || ''),
    targetSelfId: toU32(plan.target?.selfId), recipeId: toU32(plan.recipeId), clanGoalClanId: toU32(plan.clanGoal?.clanId),
    isLuxuryExchange: plan.exchange?.kind === 'luxury_exchange', hasCombine: Boolean(plan.combine),
    combineResultId: toU32(plan.combine?.resultId), combineRequirements: packRows(plan.combine?.requirements),
    materials: (plan.materials || []).map(m => ({ selfId: toU32(m?.selfId), amount: Number(m?.amount || 0), owned: m?.owned != null ? Number(m.owned) : undefined })),
    crystalPreparationMaterials: packRows(plan.crystalPreparation?.materials),
    craftProviders: Object.entries(plan.craftProviders || {}).flatMap(([id, p]) => p ? [{
        recipeId: toU32(id), publicStation: Boolean(p.publicStation), known: Boolean(p.known), workshop: Boolean(p.workshop) }] : []),
    componentRecipes: Object.entries(plan.componentRecipes || {}).map(([id, r]) => ({ selfId: toU32(id), amount: toU32(r) })),
    heldInputs: plan.heldInputs && typeof plan.heldInputs === 'object' ? packIdAmountMap(plan.heldInputs) : undefined,
    unseal: plan.unseal ? { sourceId: toU32(plan.unseal.sourceId), productId: toU32(plan.unseal.productId) } : undefined
});
function planTargetEligible(state, plan) {
    if (plan?.status !== 'deferred' || plan.reason !== 'wish_focus' || !Number(plan.target?.selfId)) return false;
    if (plan.exchange?.kind !== 'luxury_exchange' && !plan.recipeId && !plan.combine) return false;
    const Planner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
    const target = templateFor(plan.combine?.resultId || plan.target.selfId);
    return Boolean(target && Planner.considerable(target, state) && !Planner.equipmentTargetFulfilled(state, plan));
}
function planClanOverride(state, plan) {
    if (!plan?.clanGoal?.clanId || !plan.recipeId) return undefined;
    if (plan.strategy !== 'craft' && !(plan.status === 'deferred' && plan.reason === 'wish_focus')) return undefined;
    return packIdAmountMap(Object.fromEntries(ClanCrafting.requirements(
        ClanCrafting.resolveRecipe(plan.recipeId), state?.inventory, null, 1, plan.craftProviders, plan.componentRecipes)));
}
function packRetainedChain(state) {
    const out = [], seen = new Set();
    for (let r = state?.stats?.equipmentPlan?.inputPreparation; r && !seen.has(r); r = r.inputPreparation) {
        seen.add(r);
        out.push({ plan: packPlan(r), targetEligible: planTargetEligible(state, r), clanCraftOverride: planClanOverride(state, r) });
    }
    return out;
}
function packProduction(state, timestamp = Date.now()) {
    const shot = state?.stats?.shotCraft?.preparing, wealth = state?.stats?.wealthCraft;
    const series = state?.stats?.shotCraft?.series, demand = state?.stats?.shotRecipeDemand;
    return {
        shotPreparingAt: shot?.at != null ? Number(shot.at) : undefined, shotPreparingRecipeId: toU32(shot?.recipeId),
        shotPreparingBatches: safeInt(shot?.batches), shotPreparingCrystalGear: toU32(shot?.crystalGear),
        wealthCraftBuying: wealth?.outcome === 'buying', wealthCraftAt: wealth?.at != null ? Number(wealth.at) : undefined,
        wealthCraftRecipeId: toU32(wealth?.recipeId), wealthCraftBatches: safeInt(wealth?.batches),
        seriesRecipeId: toU32(series?.recipeId),
        seriesRetainedBatches: series ? safeInt(require('./ShotProductionHorizon').retainedBatches(state, boardSource(), timestamp)) : 0,
        shotRecipeDemandRecipeId: optU32(demand?.recipeId), shotRecipeDemandItemId: optU32(demand?.itemId)
    };
}
const packStoredWh = stored => Object.entries(stored || {}).flatMap(([id, r]) => toU32(id) > 0
    ? [{ selfId: toU32(id), amount: Number(r?.amount || 0), reservedAmount: Number(r?.reservedAmount || 0) }] : []);
function packHennaDye(state) {
    const match = typeof state?.stats?.wishFocus?.[0] === 'string' && /^henna:(\d+)$/.exec(state.stats.wishFocus[0]);
    if (!match) return undefined;
    const Henna = invoke('GameServer/Henna/HennaRules'), classId = state.stats?.classId || state.classId;
    const slots = state.stats?.hennas || [], symbol = Henna.symbol(Number(match[1]));
    if (!symbol || slots.includes(symbol.id) || slots.filter(Boolean).length >= Henna.slotsForClass(classId)
        || !Henna.availableForClass(classId).some(row => row.id === symbol.id)) return undefined;
    return { selfId: toU32(symbol.dyeSelfId), amount: Number(symbol.dyeAmount) };
}
function packReservedEqInput(state, invPacked, options = NO_OPTIONS) {
    const Warehouse = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex'), Planner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
    const role = Planner.roleFor(state), classId = Number(state?.stats?.classId || state?.classId || 0);
    const allowedRank = gradeIndex(Planner.gradeForLevel(state?.level)), upgradeEntries = [];
    for (const entry of Object.values(state?.inventory || {})) {
        const tpl = templateFor(entry?.selfId), slot = toU32(tpl?.etc?.slot);
        if (!cat().isEquipmentItem(toU32(entry?.selfId), optStr(entry?.kind)) || ![6, 9, 10, 11, 12, 15].includes(slot)) continue;
        const rank = gradeIndex(tpl?.etc?.rank), equipped = Boolean(entry?.equipped || Number(entry?.equippedCount || 0) > 0);
        upgradeEntries.push({
            selfId: toU32(entry?.selfId), slot, rank, score: Number(Planner.itemScore(tpl, role, classId) || 0),
            equipped, amount: Number(entry?.amount || 0),
            suitable: equipped || (Number(entry?.amount || 0) >= 1 && rank <= allowedRank && Boolean(Planner.suitable(tpl, state, role, tpl?.etc?.rank)))
        });
    }
    const plan = state?.stats?.equipmentPlan, stockIncluded = Boolean(state?.[Warehouse.STOCK_INCLUDED]);
    return {
        inventory: invPacked, primaryPlan: packPlan(plan),
        primaryTargetEligible: planTargetEligible(state, plan), primaryClanCraftOverride: planClanOverride(state, plan),
        retainedChain: packRetainedChain(state),
        storedWarehouse: !stockIncluded && Warehouse.ready() ? packStoredWh(Warehouse.inventory(state)) : [],
        stockIncluded, upgradeEntries, hennaDye: packHennaDye(state),
        preparedAmounts: packIdAmountMap(invoke('GameServer/Bot/AI/PersonalGearProgression').preparedAmounts(state)),
        requiredBookIds: invoke('GameServer/Skills/SkillBookCatalog').requiredBooks(state).map(b => toU32(b.selfId)),
        clanReserved: options.clan === false ? [] : packIdAmountMap(invoke('GameServer/Clan/ClanSupplyPolicy').reservedAmounts(state)),
        includeCraft: options.craft !== false, includeClan: options.clan !== false
    };
}
const packSaleCand = c => ({
    selfId: toU32(c.selfId), name: String(c.name || ''), kind: String(c.kind || ''), rank: String(c.rank || 'none'),
    count: Number(c.count || 0), enchant: Number(c.enchant || 0), npcComparable: c.npcComparable !== false,
    price: Number(c.price || 0), basePrice: Number(c.basePrice || 0),
    objectId: c.objectId != null ? Number(c.objectId) : undefined,
    objectIds: Array.isArray(c.objectIds) ? c.objectIds.map(Number) : undefined
});
const unpackSaleCand = c => ({
    selfId: c.selfId, name: c.name, kind: c.kind, rank: c.rank, count: c.count, enchant: c.enchant,
    npcComparable: c.npcComparable, price: c.price, basePrice: c.basePrice,
    ...(c.objectId != null ? { objectId: c.objectId } : {}), ...(c.objectIds != null ? { objectIds: c.objectIds } : {})
});
const packBoardLines = (board, ids) => !board ? undefined : (ids || []).flatMap(id =>
    (board.list(id, 3) || []).map(l => ({ selfId: toU32(id), ownerId: Number(l.ownerId || 0), price: Number(l.price || 0), count: Number(l.count || 0) })));
const packSeen = seen => Array.isArray(seen?.items) ? { items: seen.items.map(toU32),
    buyers: Array.isArray(seen.buyers) ? seen.buyers.map(b => [Number(b?.[0] || 0), Number(b?.[1] || 0)]) : undefined } : undefined;

const packTpl = tpl => tpl === undefined ? undefined : {
    kind: String(tpl?.template?.kind || ''), name: String(tpl?.template?.name || ''),
    price: Math.max(0, Number(tpl?.template?.price || 0)) || 0
};
const basePrice = (item, template) => template !== undefined ? Math.max(0, Number(template?.template?.price || 0)) : cat().basePrice(itemId(item));
const isQuestItem = (item, template) => cat().isQuestItem(itemId(item, template), itemKind(item), itemTplKind(item, template), packTpl(template));
const isClanProgressionItem = item => cat().isClanProgressionItem(itemId(item));
const isGradeCrystal = item => cat().isGradeCrystal(itemId(item));
const isStarterEquipment = (item, template) => cat().isStarterEquipment(itemId(item, template), itemKind(item), packTpl(template));
const isSkillBookItem = (item, template) => cat().isSkillBookItem(itemId(item, template), itemKind(item), itemName(item, template), itemTplKind(item, template), packTpl(template));
const byItem = (item, tpl, fn) => { const id = itemId(item, tpl); return fn(cat({ itemId: id }), id); };
const isRecipeItem = (item, tpl) => byItem(item, tpl, (c, id) => c.isRecipeItem(id, itemKind(item), itemName(item, tpl), packTpl(tpl)));
const recipeProductRank = item => byItem(item, undefined, (c, id) => c.recipeProductRank(id));
const isBelowCGrade = item => cat().isBelowCGrade(itemId(item));
const isShotRecipeItem = item => byItem(item, undefined, (c, id) => c.isShotRecipeItem(id, itemKind(item), optStr(item?.name)));
const isMarketRecipeItem = item => byItem(item, undefined, (c, id) => c.isMarketRecipeItem(id, itemKind(item), optStr(item?.name)));
const isSpareConsumable = (item, template) => cat().isSpareConsumable(itemId(item, template), itemKind(item), packTpl(template));
const isNpcOnlyItem = (item, tpl) => byItem(item, tpl, (c, id) => c.isNpcOnlyItem(id, itemKind(item), itemName(item, tpl), itemTplKind(item, tpl), packTpl(tpl)));
const isWarehouseCandidate = (item, tpl) => byItem(item, tpl, (c, id) => c.isWarehouseCandidate(id, Number(item?.amount || 0), Boolean(item?.equipped), itemKind(item), itemName(item, tpl), itemTplKind(item, tpl), packTpl(tpl)));

function recipeInfo(item) {
    const id = itemId(item), meta = cat({ itemId: id }).recipeInfoMeta(id);
    return meta ? { recipe: C4RecipeItems.resolve(id), product: templateFor(meta.productId), productRank: meta.productRank } : null;
}
function canLearnRecipe(state, item) {
    const id = itemId(item);
    return cat({ acq: true, extraIds: [id], itemId: id }).canLearnRecipeMeta(id) && CraftShopService.canCraft(state, C4RecipeItems.resolve(id));
}
function recipeDisposition(state, item, knownRecipeIds = []) {
    const id = itemId(item), recipe = C4RecipeItems.resolve(id), canCraft = recipe ? CraftShopService.canCraft(state, recipe) : false;
    const res = cat({ acq: true, extraIds: [id], itemId: id }).recipeDisposition(id, itemKind(item), optStr(item?.name), canCraft, (knownRecipeIds || []).map(toU32));
    return !res ? null : res.action === 'learn' ? { action: 'learn', reason: res.reason, recipe } : { action: res.action, reason: res.reason };
}

function gnomeStock(state, selfId) {
    const row = state?.stats?.gnomeStock?.[Number(selfId)];
    return row && loadNative().botEcoDispGnomeStock({ cost: Number(row.cost), ceiling: optNum(row.ceiling) }) ? row : null;
}
const gnomeAsk = (state, selfId, price) => cat().gnomeAsk(packGnomeRow(state, selfId), toU32(selfId), Number(price));
const gnomeFloor = (state, selfId) => cat().gnomeFloor(packGnomeRow(state, selfId), toU32(selfId));
function priceFor(state, item, template) {
    if (!template) return 0;
    const rate = invoke('GameServer/Bot/Economy/BotEconomyPricing').economyRate();
    return cat({ npc: true, itemId: itemId(item, template) }).priceFor(Number(state?.characterId || 0), optU32(state?.stats?.shotCraft?.productId),
        Number(state?.stats?.shotCraft?.unitPrice || 0), packItem(item, template), rate);
}

const inventorySlotCount = (state = {}, skip = null) => loadNative().botEcoDispInventorySlotCount(packInventory(state), skip ? [...skip].map(toU32) : undefined);
const npcOnlySlotCount = (state = {}, candidates) => { const cands = (candidates || saleCandidates(state, { unlimited: true })).map(packSaleCand); return cat({ acq: true, npc: true, state }).npcOnlySlotCount(packInventory(state), cands); };
const saleSlots = (state, candidates) => cat().saleSlots(packInventory(state), (state?.stats?.marketSellSeen?.items || []).map(toU32), (candidates || []).map(packSaleCand));
const clearingRows = state => { const cands = saleCandidates(state, { unlimited: true }).map(packSaleCand); return cat({ acq: true, npc: true, state }).clearingRows(packInventory(state), cands).map(r => ({ selfId: r.selfId, enchant: r.enchant, count: r.count, ...(r.objectIds != null ? { objectIds: r.objectIds } : {}), slots: r.slots, value: r.value })); };
const cleanupCounted = (state = {}) => cat().cleanupCounted(packInventory(state), Boolean(state?.party?.partyId || state?.partyId));
function retryKinds(state) {
    const keptAmounts = { ...invoke('GameServer/Bot/AI/HealingPotionStock').keptAmounts(state, { targetAmount: Infinity }),
        ...invoke('GameServer/Inventory/ShotStock').keptAmounts(state), 736: Number(state.inventory?.[736]?.amount || 0) };
    return [...new Set(saleCandidates(state, { unlimited: true, keptAmounts }).map(item => Number(item.selfId)))].sort((a, b) => a - b);
}
function saleSeen(state) {
    const items = retryKinds(state), res = cat().saleSeen(items.map(toU32), packBoardLines(boardSource(), items), Number(state?.characterId || 0));
    return { items: res.items, buyers: res.buyers ?? null };
}
function openSaleKinds(state, ids) {
    const seen = state?.stats?.marketSellSeen, kinds = [...new Set((ids || []).map(toU32))];
    if (!Array.isArray(seen?.items)) return new Set(kinds);
    const board = Array.isArray(seen.buyers) && kinds.some(id => seen.items.includes(id)) ? boardSource() : null;
    return new Set(cat().openSaleKinds(packSeen(seen), kinds, packBoardLines(board, kinds), Number(state?.characterId || 0)));
}
function saleRetryHolds(state) {
    const seen = state?.stats?.marketSellSeen;
    if (!Array.isArray(seen?.items)) return false;
    const kinds = retryKinds(state), board = Array.isArray(seen.buyers) ? boardSource() : null;
    return cat().saleRetryHolds(packSeen(seen), kinds.map(toU32), packBoardLines(board, kinds), Number(state?.characterId || 0));
}
const soloSaleSlotLimit = (state = {}, retry) => loadNative().botEcoDispSoloSaleSlotLimit(
    Boolean(state?.party?.partyId || state?.partyId), retry !== undefined ? Boolean(retry) : saleRetryHolds(state)) ?? null;
function inventoryCleanupNeed(state = {}) {
    const cands = saleCandidates(state, { unlimited: true }).map(packSaleCand), inParty = Boolean(state?.party?.partyId || state?.partyId);
    const seen = Array.isArray(state?.stats?.marketSellSeen?.items) ? state.stats.marketSellSeen.items.map(toU32) : undefined, retry = !inParty && saleRetryHolds(state);
    const r = cat({ acq: true, npc: true, state }).inventoryCleanupNeed(packInventory(state), cands, InventoryLimits.forState(state), inParty, retry, seen);
    return !r ? null : { reason: r.reason, slots: r.slots, npcOnlySlots: r.npcOnlySlots, ...(r.surplusGearSlots != null ? { surplusGearSlots: r.surplusGearSlots } : {}), limit: r.limit };
}

function equipmentInputPlan(state, plan = state?.stats?.equipmentPlan) {
    if (plan?.status !== 'deferred' || plan.reason !== 'wish_focus') return plan;
    const p = packPlan(plan), eligible = planTargetEligible(state, plan), res = cat({ plan }).equipmentInputPlan(p, eligible);
    return res.status !== plan.status || res.strategy !== plan.strategy ? { ...plan, strategy: res.strategy, status: res.status } : plan;
}
const reservedCraftAmounts = (state, plan = equipmentInputPlan(state)) => !plan ? {} : (() => { const p = packPlan(plan), inv = packInventory(state), ovr = planClanOverride(state, plan); return unpackIdAmountMap(cat({ plan }).reservedCraftAmounts(p, inv, ovr)); })();
const reservedCombinationAmounts = (state, plan = equipmentInputPlan(state)) => !plan ? {} : unpackIdAmountMap(loadNative().botEcoDispReservedCombinationAmounts(packPlan(plan)));
const capDeferredInputs = (plan, amounts) => plan?.status !== 'deferred' || plan.reason !== 'wish_focus' || !plan.heldInputs
    ? amounts : unpackIdAmountMap(loadNative().botEcoDispCapDeferredInputs(String(plan.status), String(plan.reason), packIdAmountMap(plan.heldInputs), packIdAmountMap(amounts)));
const equipmentMaterialAmounts = (state, original = state?.stats?.equipmentPlan, options = {}) => !original ? {} : (() => { const inv = packInventory(state), p = packPlan(original), el = planTargetEligible(state, original), ovr = planClanOverride(state, original); return unpackIdAmountMap(cat({ plan: original }).equipmentMaterialAmounts(inv, p, el, options.craft !== false, ovr)); })();
const collectedEquipmentInputs = (state, plan = state?.stats?.equipmentPlan) => !plan ? {} : (() => { const inv = packInventory(state), p = packPlan(plan), el = planTargetEligible(state, plan), ovr = planClanOverride(state, plan); return unpackIdAmountMap(cat({ plan }).collectedEquipmentInputs(inv, p, el, ovr)); })();
const kitGear = (state, timestamp = Date.now()) => loadNative().botEcoDispKitGear(packProduction(state, timestamp), Number(timestamp));
const recipeInputAmounts = (recipeId, batches) => { const rid = toU32(recipeId); return unpackIdAmountMap(cat({ recipeId: rid }).recipeInputAmounts(rid, safeInt(batches))); };
const productionInputAmounts = (state, timestamp = Date.now()) => { const prod = packProduction(state, timestamp); return unpackIdAmountMap(cat({ state }).productionInputAmounts(prod, Number(timestamp))); };
const retainedEquipmentAmounts = state => { const chain = packRetainedChain(state), inv = packInventory(state); return unpackIdAmountMap(cat({ state }).retainedEquipmentAmounts(state?.stats?.equipmentPlan?.reason === 'cancelled', chain, inv)); };
function storedEquipmentAmounts(state, stored = null) {
    let wh = stored;
    if (!wh) { const Warehouse = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex'); wh = Warehouse.ready() ? Warehouse.inventory(state) : {}; }
    const plan = state?.stats?.equipmentPlan, inv = packInventory(state), swh = packStoredWh(wh), p = packPlan(plan), el = planTargetEligible(state, plan), ovr = planClanOverride(state, plan), chain = packRetainedChain(state);
    const res = cat({ state }).storedEquipmentAmounts(inv, swh, p, el, ovr, chain);
    return { primary: unpackIdAmountMap(res.primary), retained: unpackIdAmountMap(res.retained) };
}
function withReservations(fn) {
    if (reservationScope) return fn();
    reservationScope = new WeakMap();
    try { return fn(); } finally { reservationScope = null; }
}
function reservedEquipmentAmounts(state, options = NO_OPTIONS) {
    if (!state) return {};
    if (!reservationScope || options !== NO_OPTIONS) { const input = packReservedEqInput(state, packInventory(state), options); return unpackIdAmountMap(cat({ state }).reservedEquipmentAmounts(input)); }
    let held = reservationScope.get(state);
    if (!held) { const input = packReservedEqInput(state, packInventory(state), options); reservationScope.set(state, held = unpackIdAmountMap(cat({ state }).reservedEquipmentAmounts(input))); }
    return held;
}
const saleReservations = (state, reserved = reservedEquipmentAmounts(state), timestamp = Date.now(), plannedKit = null) => { const res = packIdAmountMap(reserved), prod = packProduction(state, timestamp), kit = plannedKit ? packIdAmountMap(plannedKit) : undefined; return unpackIdAmountMap(cat({ state }).saleReservations(res, prod, Number(timestamp), kit)); };
function reservationInputKey(state = {}) {
    const plan = equipmentInputPlan(state), craft = ['active', 'component_ready', 'ready_to_craft'].includes(plan?.status) && plan.strategy === 'craft';
    const quantities = rows => (rows || []).map(row => [Number(row.selfId || 0), Number(row.amount || 0)]);
    const craftInputs = !craft ? null : plan.clanGoal?.clanId && plan.recipeId
        ? [Number(plan.recipeId), Object.entries(plan.craftProviders || {}).map(([id, p]) => [Number(id), Boolean(p) && !p.known]).sort((a, b) => a[0] - b[0]),
            Object.entries(plan.componentRecipes || {}).map(([id, r]) => [Number(id), Number(r)]).sort((a, b) => a[0] - b[0])]
        : (plan.materials || []).map(r => [Number(r.selfId || 0), Number(r.amount || 0), state.inventory?.[r.selfId]?.amount == null ? Number(r.owned || 0) : null]);
    const combine = plan?.combine && ['active', 'component_ready', 'ready_to_craft', 'blocked'].includes(plan.status) ? quantities(plan.combine.requirements) : null;
    const Warehouse = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex'), dye = packHennaDye(state);
    return JSON.stringify([Number(plan?.target?.selfId || 0), craftInputs, combine,
        plan?.strategy === 'luxury_exchange' && plan.status === 'active' ? quantities(plan.materials) : null,
        invoke('GameServer/Clan/ClanSupplyPolicy').version(state), retainedEquipmentAmounts(state), dye ? { [dye.selfId]: dye.amount } : {},
        state.stats?.equipmentPlan?.heldInputs ?? null, productionInputAmounts(state), Warehouse.contentIdentity(state), Boolean(state[Warehouse.STOCK_INCLUDED])]);
}

function unreservedActorItems(state, items = []) {
    const list = items || [], reserved = packIdAmountMap(saleReservations(state));
    const packed = list.map(i => ({ selfId: toU32(actorVal(i, 'selfId', 'fetchSelfId')), amount: Number(actorVal(i, 'amount', 'fetchAmount') || 0), equipped: Boolean(actorVal(i, 'equipped', 'fetchEquipped')) }));
    return cat().unreservedActorItemIndices(packEventCfg(state), reserved, packed).map(idx => list[idx]);
}
const protectedStarterLootAmount = (item, kind) => cat().protectedStarterLootAmount(packItem(item), String(kind || ''));
const saleFreeAmount = (state, item, reserved = {}) => !item ? 0 : cat().saleFreeAmount(packEventCfg(state), packItem(item), packIdAmountMap(reserved), packIdAmountMap(state?.stats?.clanMaterialDemand));
function keptStock(state) {
    const targets = invoke('GameServer/Bot/Economy/EconomyContext').keptTargets(state);
    const shotKept = invoke('GameServer/Inventory/ShotStock').keptAmounts(state, null, targets.shots);
    return unpackIdAmountMap(loadNative().botEcoDispKeptStock(packInventory(state), toU32(state?.level || 0), Number(targets.potions?.target || 0), packIdAmountMap(shotKept)));
}
const entriesKey = map => Object.keys(map || {}).sort().map(id => `${id}:${map[id]}`).join(',');
const saleCopy = r => Array.isArray(r) ? r.map(row => row.objectIds ? { ...row, objectIds: row.objectIds.slice() } : { ...row }) : r;
function saleCandidates(state, options = {}) {
    if (require('../Population/RaidSupplyPolicy').siege(state, options.now)) return [];
    const now = options.now != null ? Number(options.now) : Date.now(), limit = options.unlimited ? undefined : Math.max(1, Math.min(20, Number(options.limit) || 8));
    const prepRes = options.preparedReservations ?? (reservationScope ? reservedEquipmentAmounts(state) : undefined);
    const hasKept = options.keptAmounts !== undefined && options.keptAmounts !== null;
    const targets = hasKept ? null : invoke('GameServer/Bot/Economy/EconomyContext').keptTargets(state);
    const shotKeptObj = hasKept ? null : invoke('GameServer/Inventory/ShotStock').keptAmounts(state, null, targets.shots);
    const potionTarget = hasKept ? 0 : Number(targets.potions?.target || 0);
    const Shots = invoke('GameServer/Inventory/ShotStock'), shot = Shots.planForState(state).selfId;
    const personalShotId = Shots.isPersonalShot(state, shot) ? toU32(shot) : 0, arrowMap = ArrowStock.saleAmounts(state);
    const inventory = state?.inventory, Sources = invoke('GameServer/Items/ItemAcquisitionCatalog');
    const acqRevVal = Sources.revision?.() ?? 0, rate = invoke('GameServer/Bot/Economy/BotEconomyPricing').economyRate();
    const eventCfg = packEventCfg(state), crafted = state?.stats?.shotCraft, demand = state?.stats?.clanMarketDemand;
    const prodTimed = Boolean(crafted?.preparing || state?.stats?.wealthCraft?.outcome === 'buying' || crafted?.series);
    const eqPlan = state?.stats?.equipmentPlan;
    const crysMatKey = (eqPlan?.crystalPreparation?.materials || []).map(m => `${toU32(m?.selfId)}:${Number(m?.amount || 0)}`).join(',');
    const unsealKey = eqPlan?.unseal ? `${eqPlan?.status || ''}:${toU32(eqPlan.unseal.sourceId)}:${toU32(eqPlan.unseal.productId)}` : '';
    const prepAmtKey = state ? entriesKey(invoke('GameServer/Bot/AI/PersonalGearProgression').preparedAmounts(state)) : '';
    const reqBooksKey = state ? invoke('GameServer/Skills/SkillBookCatalog').requiredBooks(state).map(b => toU32(b.selfId)).sort((a, b) => a - b).join(',') : '';
    const classKey = state?.stats?.classId ?? state?.classId ?? null;
    const key = [state?.characterId, state?.level, classKey, crafted?.productId, crafted?.unitPrice, demand?.itemId, demand?.maxPrice,
        entriesKey(state?.stats?.clanMaterialDemand), personalShotId, Boolean(options.unlimited), limit, options.onlyNpc === true,
        Boolean(options.presenceOnly), reservationInputKey(state), crysMatKey, unsealKey, prepAmtKey, reqBooksKey,
        JSON.stringify(state?.stats?.craftHold || null), entriesKey(prepRes), entriesKey(options.productionKit), entriesKey(options.reserved),
        hasKept ? `k:${entriesKey(options.keptAmounts)}` : `t:${potionTarget}:${entriesKey(shotKeptObj)}`,
        prodTimed ? entriesKey(productionInputAmounts(state, now)) : '', [...arrowMap].map(([id, c]) => `${id}:${c}`).join(','),
        eventCfg.isBotAccount, eventCfg.christmasEventEnabled, eventCfg.sevenSignsBotParticipation,
        acqRevVal, rate, ClanSimulationConfig.bloodMarkMaxPrice].join('|');
    const tables = [DataCache.items, Array.isArray(DataCache.items) ? DataCache.items.length : 0, DataCache.newbieItems,
        C4RecipeItems.loadRecipeItems(), C4RecipeItems.resolve, C4RecipeItems.resolveByRecipeId, C4RecipeItems.resolveByProductId,
        BotMarketPricing.npcPriceRows(), Sources.hasSource, Sources.allowsRecipe, C4Unseal.recipes];
    let walks = inventory && typeof inventory === 'object' ? saleWalks.get(inventory) : null;
    const held = walks?.find(row => row.key === key && row.tables.every((t, at) => t === tables[at]));
    if (held) { if (Diagnostics.active()) Diagnostics.count('sale_walk', 'held', 'hit'); return saleCopy(held.result); }
    if (Diagnostics.active()) Diagnostics.count('sale_walk', 'held', 'built');
    const invPacked = packInventory(state);
    const saleInput = {
        characterId: Number(state?.characterId || 0), inSiege: false, level: toU32(state?.level || 0),
        economyRate: rate, bloodMarkMaxPrice: Number(ClanSimulationConfig.bloodMarkMaxPrice || 1),
        eventCfg, inventory: invPacked, personalShotId, shotCraftProductId: optU32(crafted?.productId),
        shotCraftUnitPrice: Number(crafted?.unitPrice || 0), clanMarketDemandItemId: optU32(demand?.itemId),
        clanMarketDemandMaxPrice: demand?.maxPrice != null ? Number(demand.maxPrice) : undefined,
        clanMaterialDemand: packIdAmountMap(state?.stats?.clanMaterialDemand),
        clanReserved: packIdAmountMap(invoke('GameServer/Clan/ClanSupplyPolicy').reservedAmounts(state)),
        hennaDye: packHennaDye(state),
        craftHold: (Array.isArray(state?.stats?.craftHold) ? state.stats.craftHold : []).map(([, needs]) =>
            (needs || []).map(([id, need]) => ({ selfId: toU32(id), amount: Number(need || 0) }))),
        arrowSales: [...arrowMap].map(([id, c]) => ({ selfId: toU32(id), amount: Number(c || 0) })),
        potionTarget, shotKept: shotKeptObj ? packIdAmountMap(shotKeptObj) : [], production: packProduction(state, now),
        reservedEquipmentInput: prepRes ? undefined : packReservedEqInput(state, invPacked)
    };
    const out = cat({ npc: true, acq: true, extraIds: Object.keys(inventory || {}), state }).saleCandidates(saleInput, {
        unlimited: Boolean(options.unlimited), limit, onlyNpc: options.onlyNpc === true, presenceOnly: Boolean(options.presenceOnly),
        nowMs: now, preparedReservations: prepRes ? packIdAmountMap(prepRes) : undefined,
        productionKit: options.productionKit ? packIdAmountMap(options.productionKit) : undefined,
        extraReserved: options.reserved ? packIdAmountMap(options.reserved) : undefined,
        keptAmounts: hasKept ? packIdAmountMap(options.keptAmounts) : undefined
    });
    const result = options.presenceOnly ? out.hasAny : out.candidates.map(unpackSaleCand);
    if (inventory && typeof inventory === 'object') {
        if (!walks) saleWalks.set(inventory, walks = []);
        walks.push({ key, tables, result });
        if (walks.length > SALE_WALKS) walks.shift();
    }
    return saleCopy(result);
}
const npcLiquidationCandidates = (state, options = {}) => { const cands = saleCandidates(state, { unlimited: true, allowPreTradeCleanup: options.allowPreTradeCleanup === true }); return cat({ acq: true, npc: true, state, candidates: cands }).npcLiquidationCandidates(cands.map(packSaleCand), optNum(options.maxUnitPrice)).map(r => ({ ...unpackSaleCand(r.candidate), npcPrice: r.npcPrice })); };
const unusedArrowCandidates = state => !ArrowStock.unused(state).length ? [] : cat()
    .unusedArrowCandidates(saleCandidates(state, { unlimited: true, keptAmounts: {} }).map(packSaleCand), true)
    .map(r => ({ ...unpackSaleCand(r.candidate), npcPrice: r.npcPrice }));
const skillBookSaleCandidates = state => !Object.values(state?.inventory || {}).some(i => Number(i?.amount) > 0 && isSkillBookItem(i)) ? [] : cat()
    .skillBookSaleCandidates(packInventory(state), saleCandidates(state, { unlimited: true, onlyNpc: true }).map(packSaleCand))
    .map(r => ({ ...unpackSaleCand(r.candidate), npcPrice: r.npcPrice }));
function warehouseCandidates(state) {
    const invPacked = packInventory(state), adventurer = Boolean(invoke('GameServer/Bot/AI/PersonalGearProgression').adventurer(state));
    const Warehouse = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex'), warehouseReady = Warehouse.ready();
    let activePlan, activePlanObj = null;
    if (adventurer) {
        const Policy = (CraftWarehousePolicy ||= require('./CraftWarehousePolicy')), active = Policy.planFor(state);
        if (active) {
            const plan = state?.stats?.equipmentPlan;
            activePlanObj = active.plan !== plan ? active.plan : null;
            activePlan = {
                targetSelfId: toU32(active.plan?.target?.selfId), paused: Boolean(active.paused), stageReady: Boolean(Policy.stage(state, [])),
                keyInputIds: active.paused || !active.recipe ? [] : Policy.keyInputs(state, active.recipe).map(r => toU32(r.selfId)),
                equipmentPlan: packPlan(plan), equipmentTargetEligible: planTargetEligible(state, plan), clanCraftOverride: planClanOverride(state, plan)
            };
        }
    }
    const plan = state?.stats?.equipmentPlan, now = Date.now();
    const whInput = {
        adventurer, warehouseReady, eventCfg: packEventCfg(state), inventory: invPacked,
        storedWarehouse: adventurer && warehouseReady ? packStoredWh(Warehouse.inventory(state)) : [],
        activePlan, primaryPlan: packPlan(plan), primaryTargetEligible: planTargetEligible(state, plan),
        primaryClanCraftOverride: planClanOverride(state, plan), retainedChain: packRetainedChain(state),
        production: packProduction(state, now), nowMs: now,
        clanReserved: packIdAmountMap(invoke('GameServer/Clan/ClanSupplyPolicy').reservedAmounts(state)),
        clanMaterialDemand: packIdAmountMap(state?.stats?.clanMaterialDemand),
        gnomeStocks: Object.entries(state?.stats?.gnomeStock || {}).map(([id, r]) => ({ selfId: toU32(id), cost: Number(r?.cost || 0), ceiling: optNum(r?.ceiling) })),
        reservedEquipmentInput: adventurer ? undefined : packReservedEqInput(state, invPacked)
    };
    return cat({ state, plan: activePlanObj }).warehouseCandidates(whInput)
        .map(r => ({ ...state?.inventory?.[r.selfId], amount: r.amount, equipped: false, equippedCount: 0, equippedSlots: [], slot: 0,
            ...(r.craftDepositKind ? { craftDepositTarget: r.craftDepositTarget, craftDepositKind: r.craftDepositKind } : {}) }));
}
function saleSummary(state, options = {}) {
    const items = saleCandidates(state, options), s = loadNative().botEcoDispSaleSummary(items.map(packSaleCand));
    return { items, itemCount: s.itemCount, marketValue: s.marketValue };
}

module.exports = {
    INVENTORY_SLOT_LIMIT, NPC_ONLY_CLEANUP_MIN_SLOTS, NPC_LIQUIDATION_MAX_UNIT_PRICE, NPC_ONLY_KINDS,
    CLAN_PROGRESSION_ITEM_IDS, WAREHOUSE_GEAR_MIN_BASE_PRICE, basePrice, canLearnRecipe,
    craftLevelFor: CraftShopService.craftLevelFor, gradeIndex, isBelowCGrade, isClanProgressionItem,
    isGradeCrystal, gnomeStock, gnomeAsk, gnomeFloor, isNpcOnlyItem, isQuestItem, isRecipeItem,
    recipeProductRank, isMarketRecipeItem, isShotRecipeItem, isSkillBookItem, isStarterEquipment,
    cleanupCounted, inventoryCleanupNeed, inventorySlotCount, soloSaleSlotLimit, saleSlots,
    clearingRows, saleSeen, openSaleKinds, saleRetryHolds, useBoard, npcOnlySlotCount,
    isWarehouseCandidate, npcLiquidationCandidates, unusedArrowCandidates, skillBookSaleCandidates,
    priceFor, protectedStarterLootAmount, recipeDisposition, recipeInfo, reservedCombinationAmounts,
    reservedCraftAmounts, reservedEquipmentAmounts, withReservations, equipmentMaterialAmounts,
    collectedEquipmentInputs, productionInputAmounts, kitGear, recipeInputAmounts, saleReservations,
    capDeferredInputs, equipmentInputPlan, retainedEquipmentAmounts, storedEquipmentAmounts,
    reservationInputKey, saleCandidates, keptStock, saleFreeAmount, saleSummary, isSpareConsumable,
    unreservedActorItems, warehouseCandidates
};
