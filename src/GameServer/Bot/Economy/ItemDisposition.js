const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const BeginnerShots = require('../../Items/C4BeginnerShots');
const ClanCrafting = require('../../Clan/ClanCraftingPolicy');
const DataCache = invoke('GameServer/DataCache');
const BotMarketPricing = invoke('GameServer/Bot/Economy/BotMarketPricing');
const C4RecipeItems = invoke('GameServer/Items/C4RecipeItems');
const C4EnchantScrolls = invoke('GameServer/Items/C4EnchantScrolls');
const NpcSellRules = invoke('GameServer/Items/NpcSellRules');
const { CRYSTAL_IDS } = invoke('GameServer/Items/C4EnchantRules');
const CraftShopService = invoke('GameServer/Bot/Economy/CraftShopService');
const ClanSimulationConfig = invoke('GameServer/Clan/ClanSimulationConfig');
const InventoryLimits = require('../../Inventory/InventoryLimits');
const ArrowStock = require('../../Inventory/ArrowStock');
const Diagnostics = require('./EconomyDiagnostics');
const { isBotAccount } = require('../../AfkTrade/BoardRules');
const { keepsForEvent } = require('../../Events/ChristmasBots');

function holdsEventStock(state, selfId) {
    const currency = [6360, 6361, 6362, 5575, 6388].includes(Number(selfId));
    if (!currency && !keepsForEvent(selfId) || !isBotAccount(state?.accountName)) return false;
    if (!currency) return true;
    const cfg = require('../../Events/SevenSigns/Rules').settings();
    return cfg.enabled && cfg.botParticipation;
}

const SELLABLE_KINDS = ['Weapon.', 'Armor.', 'Other.Material', 'Other.Shot'];
const NPC_ONLY_KINDS = ['Other.Recipe', 'Other.Spellbook'];
const NPC_LIQUIDATION_MAX_UNIT_PRICE = 1000;
const WAREHOUSE_GEAR_MIN_BASE_PRICE = 1000;
const INVENTORY_SLOT_LIMIT = 80;
// A forced trip to town starts at 20 slots of either kind (the author: 3 junk, 6
// gear): a gear replacement or a purchase leaves the old piece in the bag, and
// on a young world the author's thresholds sent every bot to town every 40-60
// minutes (live test 2026-10-03: ~9,800 forced trips in 15.7 world hours).
const NPC_ONLY_CLEANUP_MIN_SLOTS = 20;
const NPC_SURPLUS_GEAR_MIN_SLOTS = 20;
// A half-full bag sends the bot to sell, as a player would: on the cold path the forced
// trip is the only thing that takes a hunting bot to town, and the thresholds above
// alone stopped every sale for hours (live, 2026-10-03: 2,513 -> 21 static sales in 2 h).
const { SOLO_BAG_SLOTS } = require('../Population/SurvivalFloor');
const CLAN_PROGRESSION_ITEM_IDS = new Set([1419]);
const { rankOf } = invoke('GameServer/Bot/AI/GearGradeRule');
const SHOT_PRODUCT_RANK = require('./ProductionPolicy').SHOT_GRADE;


function templateFor(selfId) {
    return ItemTemplateIndex.findLast(DataCache.items, selfId, templateFor) || null;
}

// Canonical quest classification cannot be overridden by a saved gear kind.
function isQuestItem(item, template = templateFor(item?.selfId)) {
    return template?.template?.kind === 'Other.Quest'
        || item?.kind === 'Other.Quest' || item?.template?.kind === 'Other.Quest';
}

function priceFor(state, item, template) {
    const basePrice = Number(template?.template?.price || 0);
    if (basePrice <= 0) return 0;
    const crafted = state?.stats?.shotCraft;
    if (String(template?.template?.kind || '') === 'Other.Shot'
        && Number(crafted?.productId) === Number(item.selfId)
        && Number(crafted?.unitPrice || 0) > 0) return Number(crafted.unitPrice);
    // A nominal value of the bag's item (sorting, lot sizes, summaries); a
    // board line's ask is the bot's belief (MarketListingPolicy.evaluate).
    const seed = (Number(state.characterId || 0) * 31) + (Number(item.selfId || 0) * 17);
    const percent = 70 + (Math.abs(seed) % 21);
    return BotMarketPricing.priceAt({ ...item, basePrice, enchant: saleEnchant(item) }, percent / 100);
}

function saleEnchant(item) {
    return Math.max(Number(item?.enchant || 0), ...(item?.instances || [])
        .filter((instance) => !instance.equipped)
        .map((instance) => Number(instance.enchant || 0)));
}

function basePrice(item, template = templateFor(item?.selfId)) {
    return Math.max(0, Number(template?.template?.price || 0));
}

function kindFor(item, template = templateFor(item?.selfId)) {
    return item?.kind || template?.template?.kind || '';
}

function isEnchantScroll(item) {
    return !!C4EnchantScrolls.resolve(item?.selfId);
}

function gradeIndex(rank) {
    return rankOf(rank);
}

function recipeInfo(item) {
    const recipe = C4RecipeItems.resolve(item?.selfId);
    if (!recipe) return null;
    const product = templateFor(recipe.productId);
    return { recipe, product, productRank: product?.etc?.rank || 'none' };
}

function recipeProductRank(item) {
    const info = recipeInfo(item);
    if (!info) return 'none';
    return String(info.product?.etc?.rank || SHOT_PRODUCT_RANK[Number(info.recipe.productId)] || 'none')
        .toLowerCase();
}

function isRecipeItem(item, template = templateFor(item?.selfId)) {
    return !!recipeInfo(item)
        && (kindFor(item, template).startsWith('Other.Recipe')
            || String(item?.name || template?.template?.name || '').toLowerCase().startsWith('recipe'));
}

function isEquipmentItem(item, template) {
    return [kindFor(item, template), template?.template?.kind || ''].some(value =>
        value.startsWith('Weapon.') || value.startsWith('Armor.'));
}

let StarterItemCatalog = null; // loaded on first use, as the inline require did, then kept

function isStarterEquipment(item, template = templateFor(item?.selfId)) {
    StarterItemCatalog ||= require('../../Knowledge/StarterItemCatalog');
    const starterItemIds = StarterItemCatalog.snapshotIds(DataCache.newbieItems, isStarterEquipment);
    return starterItemIds.has(Number(item?.selfId)) && isEquipmentItem(item, template);
}

function isSkillBookItem(item, template = templateFor(item?.selfId)) {
    const kind = template?.template?.kind || item?.kind || '';
    const name = String(template?.template?.name || item?.name || '').toLowerCase();
    if (isQuestItem(item, template) || kind.startsWith('Weapon.') || kind.startsWith('Armor.')) return false;
    // Some C4 skill books use a generic item kind, including Orc amulets.
    return kind.startsWith('Other.Spellbook')
        || name.includes('spellbook')
        || /^amulet\b/.test(name)
        || invoke('GameServer/Skills/SkillBookCatalog').isBook(item?.selfId);
}

function isClanProgressionItem(item) {
    return CLAN_PROGRESSION_ITEM_IDS.has(Number(item?.selfId || 0));
}

function isBelowCGrade(item) {
    const info = recipeInfo(item);
    return !!info && gradeIndex(info.productRank) < gradeIndex('c');
}

function isShotRecipeItem(item) {
    const info = recipeInfo(item);
    return !!info && isRecipeItem(item)
        && String(info.product?.template?.kind || '') === 'Other.Shot';
}

function isMarketRecipeItem(item) {
    const info = recipeInfo(item);
    return !!info && info.recipe.type === 'dwarven' && isRecipeItem(item);
}

const CRYSTALS = new Set(Object.values(CRYSTAL_IDS));

function isGradeCrystal(item) {
    return CRYSTALS.has(Number(item?.selfId));
}

// A supplier's board stock of an item (CrafterStock: bought from its reserve row for
// resale), { cost, ceiling } or null: every unequipped copy it holds is listed, never
// deposited or sold to an NPC, at an ask between its unit cost and its ceiling.
function gnomeStock(state, selfId) {
    const row = state?.stats?.gnomeStock?.[Number(selfId)];
    return row && Number(row.cost) > 0 ? row : null;
}
function grossCrystalValue(template) {
    if (!template) return 0;
    const kind = String(template.template?.kind || '');
    if (!(kind.startsWith('Weapon.') || kind.startsWith('Armor.'))) return 0;
    const crystals = Math.max(0, Number(template.etc?.cristals || 0));
    if (!(crystals > 0)) return 0;
    const crystalId = CRYSTAL_IDS[String(template.etc?.rank || '').trim().toUpperCase()];
    const crystal = crystalId ? templateFor(crystalId) : null;
    if (!crystal) return 0;
    return crystals * NpcSellRules.npcBuyPrice(basePrice(null, crystal));
}

// An ask for a supplier's stock: a graded shot's at its ceiling, the anchor (our rule: a
// consumable keeps one price, as an NPC's does; CrafterStock), other stock clamped to
// [floor, ceiling] (floored strictly above both NPC buy-back and gross crystal liquidation
// so pre-patch persisted stock rows never list at a liquidation profit); any other item's as asked.
function gnomeAsk(state, selfId, price) {
    const row = gnomeStock(state, selfId);
    if (!row) return price;
    const id = Number(selfId);
    const template = templateFor(id);
    const base = template ? basePrice(null, template) : 0;
    const sellable = base > 0 && NpcSellRules.canSell({
        fetchSelfId: () => id,
        fetchKind: () => template?.template?.kind,
        fetchClass2: () => template?.template?.class2,
        fetchPetLocked: () => false,
        fetchEquipped: () => false
    });
    const buybackFloor = sellable ? NpcSellRules.npcBuyPrice(base) + 1 : 0;
    const grossCrystVal = grossCrystalValue(template);
    const crystalFloor = grossCrystVal > 0 ? grossCrystVal + 1 : 0;
    const liquidationFloor = Math.max(buybackFloor, crystalFloor);
    const floor = Math.max(Number(row.cost) || 0, liquidationFloor);
    const ceiling = Math.max(floor, Number(row.ceiling) || Infinity);
    if (Number.isFinite(ceiling) && invoke('GameServer/Bot/Economy/ProductionPolicy').GRADED_SHOTS.has(id)) return ceiling;
    const asked = Number(price);
    return Math.min(Math.max(Number.isNaN(asked) ? floor : asked, floor), ceiling);
}

// Minimum unit price a supplier accepts for consigned stock: the shot anchor for
// graded shots and max(cost, buy-back + 1, gross crystal liquidation + 1) for gear,
// or 0 for items not held on consignment.
function gnomeFloor(state, selfId) {
    return gnomeStock(state, selfId) ? gnomeAsk(state, selfId, 0) : 0;
}

// Consumables a bot sells to the NPC beyond its working stock: wrong-grade
// and surplus arrows, scrolls other than enchant
// scrolls (the Scrolls of Escape a bot reads for town trips are reserved up to
// their restock target in saleCandidates; no bot reads a scroll of
// resurrection, a party revival casts without an item), potions (the healing
// stock is reserved up to its restock target in saleCandidates), keys, seal
// stones and the like.
// Not spare: Adena, crystals (the shot crafters' input), clan items, any
// recipe material (a crafter's input, e.g. Rope of Magic), and an item the NPC
// pays nothing for (soul crystals, Ancient Adena): those are not bot junk.
const CONSUMABLE_KINDS = new Set(['Other', 'Other.None', 'Other.Arrow', 'Other.Potion', 'Other.Scroll', 'Other.Tattoo']);
let recipeMaterialSource = null;
let recipeMaterialIds = new Set();

function recipeMaterials() {
    const source = C4RecipeItems.loadRecipeItems();
    if (recipeMaterialSource !== source) {
        recipeMaterialSource = source;
        recipeMaterialIds = new Set(Object.values(source || {})
            .flatMap((recipe) => (recipe.materials || []).map((material) => Number(material.selfId))));
    }
    return recipeMaterialIds;
}

function isSpareConsumable(item, template = templateFor(item?.selfId)) {
    const selfId = Number(actorItemValue(item, 'selfId', 'fetchSelfId') || 0);
    if (!selfId || selfId === 57 || CRYSTALS.has(selfId) || isEnchantScroll({ selfId })
        || CLAN_PROGRESSION_ITEM_IDS.has(selfId) || recipeMaterials().has(selfId)) return false;
    if (!CONSUMABLE_KINDS.has(kindFor(item, template))) return false;
    return basePrice(item, template) > 0;
}

function isNpcOnlyItem(item, template = templateFor(item?.selfId)) {
    if (isQuestItem(item, template)) return false;
    if (ArrowStock.isArrow(item)) return true;
    if (isStarterEquipment(item, template)) return true;
    if (isSkillBookItem(item, template)) return true;
    if (isEquipmentItem(item, template)) return false;
    if (isMarketRecipeItem(item)) return false;
    const kind = kindFor(item, template);
    return kind === 'Other.Tattoo'
        || NPC_ONLY_KINDS.some((prefix) => kind.startsWith(prefix))
        || isSpareConsumable(item, template)
        || isRecipeItem(item, template);
}

// A bot learns a recipe it can craft (crafter class, craft level).
function canLearnRecipe(state, item) {
    const info = recipeInfo(item);
    if (!info || info.recipe.type !== 'dwarven'
        || !invoke('GameServer/Items/ItemAcquisitionCatalog').allowsRecipe(info.recipe)) return false;
    return CraftShopService.canCraft(state, info.recipe);
}

function recipeDisposition(state, item, knownRecipeIds = []) {
    const info = recipeInfo(item);
    if (!info || !isRecipeItem(item)) return null;
    if (!invoke('GameServer/Items/ItemAcquisitionCatalog').hasSource(item.selfId)
        || !invoke('GameServer/Items/ItemAcquisitionCatalog').allowsRecipe(info.recipe))
        return { action: 'keep', reason: 'no_acquisition_source' };
    const known = new Set((knownRecipeIds || []).map((value) => Number(value)));
    if (!canLearnRecipe(state, item)) return isMarketRecipeItem(item)
        ? { action: 'market', reason: 'recipe_not_learnable' }
        : { action: 'npc', reason: 'recipe_not_learnable' };
    if (known.has(Number(info.recipe.recipeId))) return isMarketRecipeItem(item)
        ? { action: 'market', reason: 'recipe_already_known' }
        : { action: 'npc', reason: 'recipe_already_known' };
    return { action: 'learn', reason: 'recipe_book', recipe: info.recipe };
}

// skip: item ids not counted (the goods the last sale visit could not place).
function inventorySlotCount(state = {}, skip = null) {
    return Object.values(state.inventory || {}).reduce((total, item) => {
        if (skip?.has(Number(item?.selfId))) return total;
        const amount = Math.max(0, Number(item?.amount || 0));
        if (amount <= 0) return total;
        if (Array.isArray(item?.instances)) return total + item.instances.length;
        if (item?.stackable === false) return total + amount;
        return total + 1;
    }, 0);
}

function liquidationSlotCount(state, predicate, candidates = saleCandidates(state, { unlimited: true })) {
    // Share reservations, equipped-copy protection and trade eligibility with
    // the sale path: cleanup must describe work the town visit can execute.
    return candidates.reduce((total, item) => {
        if (!predicate(item)) return total;
        const source = state.inventory?.[item.selfId];
        return total + (source?.stackable === false || Array.isArray(source?.instances)
            ? item.count : 1);
    }, 0);
}

// The bag slots and load a sale of these candidates empties (the kit's bag
// hours, EconomyContext.foundation): a stack's slot only when it is sold
// whole, a piece of gear one slot each, every sold unit its mass; never a
// kind the last sale visit could not place (stats.marketSellSeen: the next
// sale leaves it in the bag).
function saleSlots(state, candidates) {
    const tried = new Set(state.stats?.marketSellSeen?.items || []), sold = new Map();
    for (const item of candidates) if (!tried.has(Number(item.selfId)))
        sold.set(Number(item.selfId), (sold.get(Number(item.selfId)) || 0) + Number(item.count || 0));
    let slots = 0, load = 0;
    for (const [selfId, count] of sold) {
        slots += freedSlots(state, selfId, count);
        load += count * Math.max(0, Number(templateFor(selfId)?.template?.mass) || 0);
    }
    return { slots, load };
}
// The slots count items of selfId leave empty: a stack only when all of it goes, a
// piece of gear one slot each (a sale's, saleSlots).
function freedSlots(state, selfId, count) {
    const row = state.inventory?.[selfId], stackable = row?.stackable ?? templateFor(selfId)?.etc?.stackable;
    return Array.isArray(row?.instances) || stackable === false ? count : count >= Number(row?.amount || 0) ? 1 : 0;
}
// The rows a full bag may destroy (BagClearing): the sale set, so every class a sale keeps
// (worn, quest, reserved, kit stock, the personal and beginner shots, Adena) is kept here
// too, each with the slots it frees and its nominal worth. A kind the last sale visit
// could not place stays in: it is the first one a player destroys. The slots are those the
// destroy itself empties (RoundLoot.removeFrom: the row's named or unworn copies), so a
// copy the sale counts but the destroy cannot take frees none.
function clearingRows(state) {
    const { removeFrom } = invoke('GameServer/Bot/Population/RoundLoot');
    return saleCandidates(state, { unlimited: true }).map(item => {
        const row = { selfId: item.selfId, enchant: item.enchant, count: item.count, ...(item.objectIds ? { objectIds: item.objectIds } : {}) };
        const held = { [item.selfId]: state.inventory?.[item.selfId] };
        const slots = inventorySlotCount({ inventory: held }) - inventorySlotCount({ inventory: removeFrom(held, [row]) });
        return { ...row, slots, value: item.price * item.count };
    }).filter(row => row.slots > 0);
}

function npcOnlySlotCount(state = {}, candidates) {
    return liquidationSlotCount(state, item => isNpcOnlyItem(item, undefined, state), candidates);
}

// The board the sale retry reads: main's own by default, the worker's mirror
// once it passes it in (ColdSimulationWorker). The cold worker has no World.
let boardSource = () => require('node:worker_threads').isMainThread
    ? invoke('GameServer/AfkTrade/AfkTradeService').boardIndex() : null;
function useBoard(source) { boardSource = source; }

// The board's foreign buyers of these items, per item [best bid, units bid]
// (both threads read the same lines): a new or better bid raises one, a filled
// or withdrawn one only lowers it. A bid at or below the NPC buyback is no buyer.
function buyersOf(board, ids, characterId) {
    return ids.map(id => {
        let best = 0, units = 0;
        const buyback = NpcSellRules.npcBuyPrice(Number(templateFor(id)?.template?.price || 0));
        for (const line of board.list(id, 3) || []) {
            if (Number(line.ownerId) === Number(characterId) || !(Number(line.price) > buyback)) continue;
            best = Math.max(best, Number(line.price) || 0); units += Number(line.count) || 0;
        }
        return [best, units];
    });
}

// What a sale visit could not place (stats.marketSellSeen, written at its end
// and at a hot sell trip's start): the kinds of sale candidates it left in the
// bag (none, when it placed everything) and the board's buyers of them. A kind is
// open for sale (openSaleKinds) when the visit did not try it or a new or better
// buyer of it came: a new fact, not a clock, sends the bot to sell again (maintainer,
// 2026-11-05). The sale retry holds while no kind in the bag is open; the build's sale
// leaf offers open kinds only, and a held sale step is spent when none of its kinds left
// is open (EconomyContext.saleSpent): one answer per kind for all three, so a new kind
// (a crystal, an input bought for a craft) opens only itself, never the kinds the visit
// already failed to place. Our choice after C4 play: a player who could not sell X does
// not walk back to try X because he picked up Y; he sells Y, and X only when someone new
// shouts WTB X. Before the worker's board is ready only the kinds are compared.
// The kinds are read with the whole kit kept (its potions, its Scroll of
// Escape, its shots: a bot's own, or a service crafter's kit, past which they
// are goods), not the potion target: restocking the kit in town is no new goods to sell.
function retryKinds(state) {
    const keptAmounts = { ...invoke('GameServer/Bot/AI/HealingPotionStock').keptAmounts(state, { targetAmount: Infinity }),
        ...invoke('GameServer/Inventory/ShotStock').keptAmounts(state), 736: Number(state.inventory?.[736]?.amount || 0) };
    return [...new Set(saleCandidates(state, { unlimited: true, keptAmounts })
        .map(item => Number(item.selfId)))].sort((a, b) => a - b);
}
function saleSeen(state) {
    const items = retryKinds(state);
    const board = boardSource();
    return { items, buyers: board ? buyersOf(board, items, state.characterId) : null };
}

// The kinds of ids open for sale (a Set): all of them before any sale visit; after one, the
// kinds it did not try and the tried ones whose foreign buyers on the board are new or better
// than the visit saw (both threads: useBoard).
function openSaleKinds(state, ids) {
    const seen = state?.stats?.marketSellSeen, kinds = [...new Set((ids || []).map(Number))];
    if (!Array.isArray(seen?.items)) return new Set(kinds);
    const open = new Set(kinds.filter(id => !seen.items.includes(id)));
    const tried = kinds.filter(id => !open.has(id));
    const board = tried.length && Array.isArray(seen.buyers) ? boardSource() : null;
    if (board) buyersOf(board, tried, state.characterId).forEach(([best, units], at) => {
        const was = seen.buyers[seen.items.indexOf(tried[at])];
        if (best > Number(was?.[0] || 0) || units > Number(was?.[1] || 0)) open.add(tried[at]);
    });
    return open;
}
function saleRetryHolds(state) {
    return Array.isArray(state?.stats?.marketSellSeen?.items) && openSaleKinds(state, retryKinds(state)).size === 0;
}

function soloSaleSlotLimit(state = {}, retry) {
    return !(state.party?.partyId || state.partyId) && !(retry ?? saleRetryHolds(state)) ? SOLO_BAG_SLOTS : null;
}

// The cleanup thresholds, one rule for the bag fact's counts (cleanupCounted, over what
// the bag holds) and the build's need (inventoryCleanupNeed, over its sale candidates):
// NPC_ONLY_CLEANUP_MIN_SLOTS NPC-only slots (skill books among them: a player sells a book on
// the trip he takes anyway, he does not walk to town for one); NPC_SURPLUS_GEAR_MIN_SLOTS
// low-grade gear slots (lowGradeGear) in a bag of as many. A solo bot's half bag is each
// caller's own (its inputs differ: the sale retry is the need's).
const lowGradeGear = (kind, rank, price) => (String(kind || '').startsWith('Weapon.') || String(kind || '').startsWith('Armor.'))
    && gradeIndex(rank) < gradeIndex('c') && price <= 50000;
function cleanupThresholds({ slots, npcOnly, surplus }) {
    return { npcOnly: npcOnly >= NPC_ONLY_CLEANUP_MIN_SLOTS,
        surplus: slots >= NPC_SURPLUS_GEAR_MIN_SLOTS && surplus >= NPC_SURPLUS_GEAR_MIN_SLOTS };
}
// The cleanup counts of the bag fact (PartyMarketBreak.bagFact): the thresholds
// (cleanupThresholds) over what the bag holds, read from the item templates alone, and a
// solo bot's half bag. No sale walk (reservations), no sale retry (the board), no clock:
// the build that bag_full wakes reads the whole rule (inventoryCleanupNeed). Worn pieces
// and quest items count nothing.
function cleanupCounted(state = {}) {
    let slots = 0, npcOnly = 0, surplus = 0;
    for (const item of Object.values(state.inventory || {})) {
        const amount = Math.max(0, Number(item?.amount || 0));
        if (amount <= 0) continue;
        const held = Array.isArray(item.instances) ? item.instances.length : item.stackable === false ? amount : 1;
        slots += held;
        const template = templateFor(item.selfId);
        const loose = held - Math.min(held, Number(item.equippedCount || (item.equipped ? 1 : 0)));
        if (!loose || isQuestItem(item, template)) continue;
        if (isNpcOnlyItem(item, template, state)) npcOnly += loose;
        if (lowGradeGear(kindFor(item, template), template?.etc?.rank, basePrice(item, template))) surplus += loose;
    }
    const over = cleanupThresholds({ slots, npcOnly, surplus });
    return !(state.party?.partyId || state.partyId) && slots >= SOLO_BAG_SLOTS || over.npcOnly || over.surplus;
}

function inventoryCleanupNeed(state = {}) {
    const slots = inventorySlotCount(state);
    // One sale set serves every count below; it depends only on the state.
    const candidates = saleCandidates(state, { unlimited: true });
    const npcOnlySlots = npcOnlySlotCount(state, candidates);
    // Spare creation gear is sold during a town visit, but one unequipped
    // starter weapon must not send a newly spawned hunter straight to town.
    const limit = InventoryLimits.forState(state);
    const overCapacity = slots > limit;
    const surplusGearSlots = slots >= NPC_SURPLUS_GEAR_MIN_SLOTS
        ? candidates.reduce((total, item) => total + (item.npcComparable !== false
            && lowGradeGear(item.kind, item.rank, item.basePrice) ? Number(item.count || 0) : 0), 0) : 0;
    const over = cleanupThresholds({ slots, npcOnly: npcOnlySlots, surplus: surplusGearSlots });
    const accumulatedNpcOnly = over.npcOnly, accumulatedSurplus = over.surplus;
    // Solo bots only: a party member sells from the field (AFK listing) and leaves its
    // party for the market only with a full bag (PartyMarketBreak); and only with
    // something to sell, else the trip would repeat every retry period.
    const solo = !(state.party?.partyId || state.partyId);
    const retry = solo && saleRetryHolds(state);
    const soloLimit = soloSaleSlotLimit(state, retry);
    // Past a sale visit only the goods it did not try fill the half: the ones
    // it could not place do not send the bot back with each new kind of loot.
    const tried = Array.isArray(state.stats?.marketSellSeen?.items) ? new Set(state.stats.marketSellSeen.items) : null;
    const halfFull = soloLimit !== null && candidates.length > 0
        && (tried ? inventorySlotCount(state, tried) : slots) >= soloLimit;
    // The sale retry (nothing new since the last visit) prevents pointless
    // town loops. Residual NPC-only books/recipes become deterministic cleanup
    // work once a character has enough to clean up. A genuinely full
    // inventory remains actionable regardless of level.
    if (retry
        && !overCapacity
        && !accumulatedNpcOnly) return null;
    if (!overCapacity && !accumulatedNpcOnly && !accumulatedSurplus && !halfFull) return null;
    return {
        reason: overCapacity ? 'inventory_capacity'
            : accumulatedNpcOnly ? 'npc_only_inventory'
            : halfFull ? 'inventory_half_full' : 'market_surplus_inventory',
        slots,
        npcOnlySlots,
        ...(overCapacity || accumulatedNpcOnly || halfFull ? {} : { surplusGearSlots }),
        limit
    };
}

// A restock pauses execution, not ownership of inputs already collected for
// the unfinished kit. Legacy paused plans retain their exchange/recipe/combine
// metadata even though GearPlanSelection records strategy='none'. Resolve a
// reservation-only view; never reactivate their travel or crafting action.
function equipmentInputPlan(state, plan = state?.stats?.equipmentPlan) {
    if (plan?.status !== 'deferred' || plan.reason !== 'wish_focus') return plan;
    const strategy = plan.exchange?.kind === 'luxury_exchange' ? 'luxury_exchange'
        : plan.recipeId ? 'craft' : plan.combine ? 'market' : null;
    if (!strategy || !Number(plan.target?.selfId)) return plan;
    const Planner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
    const target = templateFor(plan.combine?.resultId || plan.target.selfId);
    if (!target || !Planner.considerable(target, state) || Planner.equipmentTargetFulfilled(state, plan)) return plan;
    return { ...plan, strategy, status: 'active' };
}

function reservedCraftAmounts(state, plan = equipmentInputPlan(state)) {
    if (!['active', 'component_ready', 'ready_to_craft'].includes(plan?.status) || plan.strategy !== 'craft') return {};
    if (plan.clanGoal?.clanId && plan.recipeId) return Object.fromEntries(ClanCrafting.requirements(
        ClanCrafting.resolveRecipe(plan.recipeId), state.inventory, null, 1, plan.craftProviders, plan.componentRecipes));
    const reserved = {};
    const reserve = (materials, multiplier = 1, visited = new Set()) => {
        for (const material of materials || []) {
            const selfId = Number(material.selfId || 0);
            if (!selfId || visited.has(selfId)) continue;
            const required = Number(material.amount || 0) * multiplier;
            reserved[selfId] = Number(reserved[selfId] || 0) + required;
            const owned = Number(state.inventory?.[selfId]?.amount ?? material.owned ?? 0);
            const missing = Math.max(0, required - owned);
            const component = missing > 0 ? C4RecipeItems.resolveByRecipeId(plan.componentRecipes?.[selfId])
                || C4RecipeItems.resolveByProductId(selfId) : null;
            if (component) reserve(ClanCrafting.recipeForProvider(component, plan.craftProviders?.[component.recipeId]).materials,
                Math.ceil(missing / Math.max(1, Number(component.productCount || 1))), new Set(visited).add(selfId));
        }
    };
    reserve(plan.materials);
    return reserved;
}

function reservedCombinationAmounts(state, plan = equipmentInputPlan(state)) {
    if (!plan?.combine || !['active', 'component_ready', 'ready_to_craft', 'blocked'].includes(plan.status)) return {};
    return (plan.combine.requirements || []).reduce((reserved, requirement) => {
        const selfId = Number(requirement.selfId || 0);
        if (!selfId) return reserved;
        // Hot actors can acquire a component before their cold inventory
        // summary is refreshed. Reserve the objective amount itself so that
        // this short-lived stale snapshot cannot expose the new sword to sale.
        reserved[selfId] = Math.max(Number(reserved[selfId] || 0), Number(requirement.amount || 0));
        return reserved;
    }, {});
}

// A paused personal kit owns what was collected when it yielded the activity.
// Its missing inputs cannot claim later purchases made for another funded kit.
function capDeferredInputs(plan, amounts) {
    if (plan?.status !== 'deferred' || plan.reason !== 'wish_focus' || !plan.heldInputs) return amounts;
    return Object.fromEntries(Object.entries(amounts).map(([id, amount]) =>
        [id, Math.min(amount, Math.max(0, Number(plan.heldInputs[id]) || 0))]).filter(([, amount]) => amount > 0));
}

function equipmentMaterialAmounts(state, original = state?.stats?.equipmentPlan, options = {}) {
    const plan = equipmentInputPlan(state, original);
    const craft = options.craft === false ? {} : reservedCraftAmounts(state, plan);
    const combine = reservedCombinationAmounts(state, plan);
    const amounts = { ...craft };
    for (const [id, amount] of Object.entries(combine)) amounts[id] = Math.max(Number(amounts[id] || 0), amount);
    const rows = [
        ...(plan?.strategy === 'luxury_exchange' && plan.status === 'active' ? plan.materials || [] : []),
        ...(plan?.status === 'active' ? plan.crystalPreparation?.materials || [] : [])
    ];
    for (const row of rows) amounts[row.selfId] = Math.max(Number(amounts[row.selfId] || 0), Number(row.amount));
    return capDeferredInputs(original, amounts);
}

function collectedEquipmentInputs(state, plan = state?.stats?.equipmentPlan) {
    return Object.fromEntries(Object.entries(equipmentMaterialAmounts(state, plan)).map(([id, amount]) =>
        [id, Math.min(amount, Math.max(0, Number(state.inventory?.[id]?.amount) || 0))])
        .filter(([, amount]) => amount > 0));
}

// The one piece of gear a shot kit's crystals come from (shotCraft.preparing.crystalGear),
// while the kit holds: bought, crafted or owned to be crystallized, it is the kit's,
// neither sold (productionInputAmounts) nor worn (GearAcquisitionPlanner.equipInventoryUpgrades).
// 0 with none.
function kitGear(state, timestamp = Date.now()) {
    const shot = state?.stats?.shotCraft?.preparing;
    return shot && Number(shot.at) + 30 * 60 * 1000 > timestamp ? Number(shot.crystalGear || 0) : 0;
}
// A selected finite production kit survives the ingredient trips. Selling
// and storage retain it; the production executor still reads its own inputs.
// A shot kit also holds its crystal gear (kitGear).
function productionInputAmounts(state, timestamp = Date.now()) {
    const shot = state?.stats?.shotCraft?.preparing;
    const wealth = state?.stats?.wealthCraft?.outcome === 'buying' ? state.stats.wealthCraft : null;
    const setup = shot && Number(shot.at) + 30 * 60 * 1000 > timestamp ? shot : wealth;
    const inputs = setup && Number(setup.at) + 30 * 60 * 1000 > timestamp
        ? recipeInputAmounts(setup.recipeId, setup.batches) : {};
    if (state?.stats?.shotCraft?.series) {
        const batches = require('./ShotProductionHorizon').retainedBatches(state,boardSource(),timestamp);
        for (const [id,amount] of Object.entries(recipeInputAmounts(state.stats.shotCraft.series.recipeId,batches)))
            inputs[id] = Math.max(Number(inputs[id] || 0),amount);
    }
    // A paid scroll can arrive before the town visit learns it. Its accepted
    // learning target owns one copy through that handoff, including native
    // sale checks that read only the persisted stats inside their transaction.
    const wanted = state?.stats?.shotRecipeDemand;
    const recipe = wanted && C4RecipeItems.resolveByRecipeId(Number(wanted.recipeId));
    if (recipe && SHOT_PRODUCT_RANK[Number(recipe.productId)]
        && Number(recipe.recipeItemId) === Number(wanted.itemId))
        inputs[recipe.recipeItemId] = Math.max(Number(inputs[recipe.recipeItemId] || 0), 1);
    const gear = kitGear(state, timestamp);
    if (gear > 0) inputs[gear] = Number(inputs[gear] || 0) + 1;
    return inputs;
}
// A production kit: the recipe's materials for its batches.
function recipeInputAmounts(recipeId, batches) {
    const recipe = C4RecipeItems.resolveByRecipeId(Number(recipeId));
    if (!recipe || !Number.isSafeInteger(Number(batches)) || batches < 1 || batches > 64) return {};
    return Object.fromEntries(recipe.materials.map(row => [row.selfId, Number(row.amount) * Number(batches)]));
}

// Reserves of different purposes add: the gear plan's inputs and one
// production kit (main's listing check sums them the same way). The kit of a
// craft a plan is about to run (plannedKit) replaces the setup in progress
// when main runs it, so the two kits are one purpose: each item keeps the larger.
function saleReservations(state, reserved = reservedEquipmentAmounts(state), timestamp = Date.now(), plannedKit = null) {
    const result = { ...reserved }, kit = productionInputAmounts(state, timestamp);
    for (const [id, amount] of Object.entries(plannedKit || {})) kit[id] = Math.max(Number(kit[id] || 0), Number(amount) || 0);
    for (const [id, amount] of Object.entries(kit))
        result[id] = Number(result[id] || 0) + amount;
    return result;
}

// Each paused project owns its captured share, including older projects in
// the chain. Do not let a newer project sell or consume that share.
function retainedEquipmentAmounts(state) {
    const owner = state?.stats?.equipmentPlan;
    if (owner?.reason === 'cancelled') return {};
    const result = {}, seen = new Set();
    for (let retained = owner?.inputPreparation; retained && !seen.has(retained); retained = retained.inputPreparation) {
        seen.add(retained);
        const plan = equipmentInputPlan(state, retained);
        if (plan?.strategy === 'none' || plan?.status !== 'active') continue;
        for (const [id, amount] of Object.entries(equipmentMaterialAmounts(state, retained)))
            result[id] = Number(result[id] || 0) + Number(amount || 0);
    }
    return result;
}

// A paused project parks its captured share in the bank first. An executing
// project uses the bag first. Allocate the bank once across both owners.
function storedEquipmentAmounts(state, stored = null) {
    const Warehouse = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex');
    stored ||= Warehouse.ready() ? Warehouse.inventory(state) : {};
    const primary = equipmentMaterialAmounts(state), retained = retainedEquipmentAmounts(state);
    const paused = state?.stats?.equipmentPlan?.status === 'deferred';
    const result = { primary: {}, retained: {} };
    for (const id of new Set([...Object.keys(primary), ...Object.keys(retained)])) {
        const bank = Math.max(0, Number(stored[id]?.amount || 0) - Number(stored[id]?.reservedAmount || 0));
        const needed = Number(primary[id] || 0), bag = Number(state.inventory?.[id]?.amount || 0);
        result.primary[id] = Math.min(bank, paused ? needed : Math.max(0, needed - bag));
        result.retained[id] = Math.min(Math.max(0, bank - result.primary[id]), Number(retained[id] || 0));
    }
    return result;
}

function reservedUpgradeAmounts(state) {
    const Planner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
    const role = Planner.roleFor(state);
    const classId = Number(state?.stats?.classId || state?.classId || 0);
    const allowedRank = gradeIndex(Planner.gradeForLevel(state?.level));
    const equippedBySlot = new Map();
    const stagedBySlot = new Map();
    for (const entry of Object.values(state?.inventory || {})) {
        const template = templateFor(entry?.selfId);
        const slot = Number(template?.etc?.slot || 0);
        if (!isEquipmentItem(entry, template) || ![6, 9, 10, 11, 12, 15].includes(slot)) continue;
        const rank = gradeIndex(template?.etc?.rank);
        const score = Planner.itemScore(template, role, classId);
        const candidate = { selfId: Number(entry.selfId), rank, score };
        if (entry.equipped || Number(entry.equippedCount || 0) > 0) {
            equippedBySlot.set(slot, candidate);
            continue;
        }
        if (Number(entry.amount || 0) < 1 || rank > allowedRank
            || !Planner.suitable(template, state, role, template.etc?.rank)) continue;
        const current = stagedBySlot.get(slot);
        if (!current || rank > current.rank || rank === current.rank && score > current.score) {
            stagedBySlot.set(slot, candidate);
        }
    }
    const reserved = {};
    for (const [slot, candidate] of stagedBySlot) {
        const worn = slot === 15
            ? [equippedBySlot.get(15), equippedBySlot.get(10), equippedBySlot.get(11)]
                .filter(Boolean).sort((left, right) => right.rank - left.rank || right.score - left.score)[0]
            : equippedBySlot.get(slot) || ([10, 11].includes(slot) ? equippedBySlot.get(15) : null);
        if (!worn || candidate.rank > worn.rank
            || candidate.rank === worn.rank && candidate.score > worn.score) {
            reserved[candidate.selfId] = 1;
        }
    }
    return reserved;
}

// One build asks this several times of one state, which does not move during
// it: the outermost build opens the scope and no answer outlives it. A held
// answer is shared, its readers do not write to it.
const NO_OPTIONS = Object.freeze({});
let reservationScope = null;
function withReservations(fn) {
    if (reservationScope) return fn();
    reservationScope = new WeakMap();
    try {
        return fn();
    } finally {
        reservationScope = null;
    }
}

function reservedEquipmentAmounts(state, options = NO_OPTIONS) {
    if (!state) return {};
    if (!reservationScope || options !== NO_OPTIONS) return computeReservedEquipment(state, options);
    let held = reservationScope.get(state);
    if (!held) reservationScope.set(state, held = computeReservedEquipment(state, options));
    return held;
}
function computeReservedEquipment(state, options) {
    const exchange = equipmentInputPlan(state);
    const inputs = equipmentMaterialAmounts(state, state.stats?.equipmentPlan, options);
    const Warehouse = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex');
    const stored = state[Warehouse.STOCK_INCLUDED] ? null : storedEquipmentAmounts(state);
    if (stored && state.stats?.equipmentPlan?.status === 'deferred')
        for (const [id, amount] of Object.entries(stored.primary)) inputs[id] = Math.max(0, Number(inputs[id] || 0) - amount);
    const upgrades = reservedUpgradeAmounts(state);
    const unseal = exchange?.unseal;
    if (unseal && Number(exchange.target?.selfId) === Number(unseal.productId)
        && invoke('GameServer/Items/C4Unseal').resolve(unseal.sourceId, unseal.productId)
        && ['active', 'component_ready', 'ready_to_craft', 'deferred'].includes(exchange.status))
        upgrades[unseal.sourceId] = Math.max(Number(upgrades[unseal.sourceId] || 0), 1);
    for (const [id, amount] of Object.entries(reservedHennaAmounts(state)))
        upgrades[id] = Math.max(Number(upgrades[id] || 0), amount);
    const retained = Object.fromEntries(Object.entries(retainedEquipmentAmounts(state))
        .map(([id, amount]) => [id, Math.max(0, amount - Number(stored?.retained[id] || 0))]));
    for (const [id, amount] of Object.entries(invoke('GameServer/Bot/AI/PersonalGearProgression').preparedAmounts(state)))
        upgrades[id] = Math.max(Number(upgrades[id] || 0), amount);
    for (const book of invoke('GameServer/Skills/SkillBookCatalog').requiredBooks(state)) {
        upgrades[book.selfId] = Math.max(Number(upgrades[book.selfId] || 0), 1);
    }
    const targetId = Number(state?.stats?.equipmentPlan?.target?.selfId || 0);
    if (targetId && Number(state?.inventory?.[targetId]?.amount || 0) > 0
        && !state.inventory[targetId].equipped) upgrades[targetId] = 1;
    const clan = options.clan === false ? {} : invoke('GameServer/Clan/ClanSupplyPolicy').reservedAmounts(state);
    return [...new Set([...Object.keys(inputs), ...Object.keys(upgrades), ...Object.keys(retained), ...Object.keys(clan)])].reduce((reserved, selfId) => {
        reserved[selfId] = Math.max(Number(inputs[selfId] || 0),
            Number(upgrades[selfId] || 0)) + Number(retained[selfId] || 0) + Number(clan[selfId] || 0);
        return reserved;
    }, {});
}

// Only the selected, still drawable symbol owns dye inputs. Keeping every
// usable dye would fill the bag again even though the bot can wear three symbols.
function reservedHennaAmounts(state = {}) {
    const key = state.stats?.wishFocus?.[0];
    const match = typeof key === 'string' && /^henna:(\d+)$/.exec(key);
    if (!match) return {};
    const Henna = invoke('GameServer/Henna/HennaRules');
    const classId = state.stats?.classId || state.classId;
    const slots = state.stats?.hennas || [];
    const symbol = Henna.symbol(Number(match[1]));
    if (!symbol || slots.includes(symbol.id) || slots.filter(Boolean).length >= Henna.slotsForClass(classId)
        || !Henna.availableForClass(classId).some(row => row.id === symbol.id)) return {};
    return { [symbol.dyeSelfId]: Number(symbol.dyeAmount) };
}

// Only fields read by the reservation owners above. Plan descriptions,
// observed prices, travel, progress and timestamps cannot change this input.
function reservationInputKey(state = {}) {
    const plan = equipmentInputPlan(state);
    const craft = ['active', 'component_ready', 'ready_to_craft'].includes(plan?.status)
        && plan.strategy === 'craft';
    const quantities = rows => (rows || []).map(row => [Number(row.selfId || 0), Number(row.amount || 0)]);
    const clanCraft = craft && plan.clanGoal?.clanId && plan.recipeId;
    const craftInputs = !craft ? null : clanCraft
        ? [Number(plan.recipeId), Object.entries(plan.craftProviders || {})
            .map(([id, provider]) => [Number(id), !!provider && !provider.known]).sort((a, b) => a[0] - b[0]),
        Object.entries(plan.componentRecipes || {}).map(([id, recipe]) => [Number(id), Number(recipe)]).sort((a, b) => a[0] - b[0])]
        : (plan.materials || []).map(row => [Number(row.selfId || 0), Number(row.amount || 0),
            state.inventory?.[row.selfId]?.amount == null ? Number(row.owned || 0) : null]);
    const combine = plan?.combine && ['active', 'component_ready', 'ready_to_craft', 'blocked'].includes(plan.status)
        ? quantities(plan.combine.requirements) : null;
    return JSON.stringify([Number(plan?.target?.selfId || 0), craftInputs, combine,
        plan?.strategy === 'luxury_exchange' && plan.status === 'active' ? quantities(plan.materials) : null,
        invoke('GameServer/Clan/ClanSupplyPolicy').version(state), retainedEquipmentAmounts(state), reservedHennaAmounts(state),
        state.stats?.equipmentPlan?.heldInputs ?? null, productionInputAmounts(state),
        invoke('GameServer/Bot/Economy/PersonalWarehouseIndex').contentIdentity(state),
        !!state[invoke('GameServer/Bot/Economy/PersonalWarehouseIndex').STOCK_INCLUDED]]);
}

function actorItemValue(item, property, method) {
    return item?.[method] ? item[method]() : item?.[property];
}

function unreservedActorItems(state, items = []) {
    const reserved = saleReservations(state);
    (items || []).filter((item) => !!actorItemValue(item, 'equipped', 'fetchEquipped')).forEach((item) => {
        const selfId = Number(actorItemValue(item, 'selfId', 'fetchSelfId') || 0);
        reserved[selfId] = Math.max(0, Number(reserved[selfId] || 0) - Number(actorItemValue(item, 'amount', 'fetchAmount') || 0));
    });
    return (items || []).filter((item) => {
        if (actorItemValue(item, 'equipped', 'fetchEquipped')) return true;
        const selfId = Number(actorItemValue(item, 'selfId', 'fetchSelfId') || 0);
        if (holdsEventStock(state, selfId)) return false;
        const protectedAmount = Math.min(
            Number(actorItemValue(item, 'amount', 'fetchAmount') || 0),
            Number(reserved[selfId] || 0)
        );
        reserved[selfId] = Math.max(0, Number(reserved[selfId] || 0) - protectedAmount);
        // Actor inventories keep non-stackable gear in separate rows. For a
        // partially reserved stack, retaining the whole row is conservative
        // and avoids splitting a live item merely for an incidental town task.
        return protectedAmount <= 0;
    });
}

function protectedStarterLootAmount(item, kind) {
    const kindName = String(kind || '');
    // Low-level resources and surplus NG/D gear remain sellable once the
    // market evaluates the sale. Market policy later admits the
    // gear only for exact funded demand on the supported rate presets.
    if (kindName.startsWith('Other.Material')
        || ((kindName.startsWith('Weapon.') || kindName.startsWith('Armor.'))
            && gradeIndex(item?.rank || templateFor(item?.selfId)?.etc?.rank || 'none') < gradeIndex('c'))) return 0;
    return Math.max(0, Math.min(Number(item?.amount || 0), Number(item?.starterMobLootAmount || 0)));
}

// known: the item's template and NPC-only class, when the caller has read them.
function saleFreeAmount(state, item, reserved = {}, known = null) {
    if (!item) return 0;
    if (holdsEventStock(state, item.selfId)) return 0;
    const template = known ? known.template : templateFor(item.selfId), kind = kindFor(item, template);
    const npcOnly = known ? known.npcOnly : isNpcOnlyItem(item, template, state);
    const protectedAmount = npcOnly ? 0 : protectedStarterLootAmount(item, kind);
    const rawEquippedCount = Number(item.equippedCount ?? (item.equipped ? 1 : 0));
    const equippedCount = Math.max(0, Number.isFinite(rawEquippedCount) ? rawEquippedCount : 0);
    // Sale-specific starter cleanup is preserved; customer, clan and explicit
    // physical reservations use the same stock guard as production.
    return Math.min(Math.max(0, Number(item.amount || 0) - equippedCount
        - Number(reserved[item.selfId] || 0) - protectedAmount),
    invoke('GameServer/Bot/Economy/WealthCraftDecision').freeUnits(state, item, reserved, equippedCount, protectedAmount));
}

const { holdAmounts } = require('./CraftInputReservations');
// The stock a sale keeps: potions, crafter ammunition and travel scrolls at
// their restock targets, the build's kit rates over the bag (EconomyContext.keptTargets;
// a bag no build rated yet is kept whole). Ordinary bots retain their current ammunition
// independently of forecasts. One reading for the listing (saleCandidates'
// default) and the board's sale count (MarketPricing), main and worker.
function keptStock(state) {
    const targets = invoke('GameServer/Bot/Economy/EconomyContext').keptTargets(state);
    return {
        ...invoke('GameServer/Bot/AI/HealingPotionStock').keptAmounts(state, { targetAmount: targets.potions.target }),
        ...invoke('GameServer/Inventory/ShotStock').keptAmounts(state, null, targets.shots),
        ...invoke('GameServer/Bot/Travel/ScrollStock').keptAmounts(state) };
}
// The walk over a bag's items (walkSale) is kept per inventory object and its
// exact inputs, so the callers that ask of one bag with the same reserves share
// one list: the board's sale count and the cleanup need on a step's round
// state; the wish's liquidation and the bag forecast on the step's state,
// asked by the card's check, the held build's verdict and the build. Inputs
// (the key): the bag (an inventory object and its rows are replaced, never
// edited), the merged reserves (equipment and production reserves,
// clan, henna, the caller's reserved, the craft hold and kept stock), the arrows' sale amounts,
// the personal shot, the state fields the walk reads (characterId, shotCraft
// product and unit price, clanMarketDemand, clanMaterialDemand), the options it
// reads (limit, onlyNpc, presenceOnly) and its tables (item templates, newbie
// items, recipes, the acquisition catalogue's revision, NPC price rows, the
// adena rate, the blood mark price). At most SALE_WALKS lists per bag, gone
// with it; a reader gets its own copy of the rows.
const SALE_WALKS = 4;
const saleWalks = new WeakMap();
function saleCandidates(state, options = {}) {
    if (require('../Population/RaidSupplyPolicy').siege(state, options.now)) return [];
    const limit = options.unlimited
        ? Number.MAX_SAFE_INTEGER
        : Math.max(1, Math.min(20, Number(options.limit) || 8));
    const reserved = saleReservations(state, options.preparedReservations || reservedEquipmentAmounts(state), options.now,
        options.productionKit);
    const clan = invoke('GameServer/Clan/ClanSupplyPolicy').reservedAmounts(state);
    for (const [id, amount] of Object.entries(reservedHennaAmounts(state)))
        reserved[id] = Math.max(Number(reserved[id] || 0), amount + Number(clan[id] || 0));
    for (const [id, amount] of Object.entries(options.reserved || {}))
        reserved[id] = Math.max(Number(reserved[id] || 0), Number(amount) + Number(clan[id] || 0));
    // The bot's standing craft hold over the bag walked here (CraftInputReservations.holdAmounts):
    // every sale, listing, price and retry keeps the inputs of the crafts it still wishes for.
    for (const [id, amount] of Object.entries(holdAmounts(state)))
        reserved[id] = Math.max(Number(reserved[id] || 0), amount + Number(clan[id] || 0));
    const kept = options.keptAmounts || keptStock(state);
    for (const [selfId, amount] of Object.entries(kept)) {
        reserved[selfId] = Math.max(Number(reserved[selfId] || 0), amount + Number(clan[selfId] || 0));
    }
    // Prepared reserves can describe only the bag while this projection
    // also includes warehouse or escrow stock. Personal shots stay owned.
    const Shots = invoke('GameServer/Inventory/ShotStock'), shot = Shots.planForState(state).selfId;
    const walk = { reserved, arrowSales: ArrowStock.saleAmounts(state),
        personalShot: Shots.isPersonalShot(state, shot) ? Number(shot) : 0,
        limit, onlyNpc: options.onlyNpc === true, presenceOnly: !!options.presenceOnly };
    const inventory = state?.inventory;
    if (!inventory || typeof inventory !== 'object') return walkSale(state, walk);
    const key = saleWalkKey(state, walk), tables = saleTables();
    let walks = saleWalks.get(inventory);
    const held = walks?.find(row => row.key === key && row.tables.every((table, at) => table === tables[at]));
    if (held) {
        if (Diagnostics.active()) Diagnostics.count('sale_walk', 'held', 'hit');
        return saleCopy(held.result);
    }
    if (Diagnostics.active()) Diagnostics.count('sale_walk', 'held', 'built');
    const result = walkSale(state, walk);
    if (!walks) saleWalks.set(inventory, walks = []);
    walks.push({ key, tables, result });
    if (walks.length > SALE_WALKS) walks.shift();
    return saleCopy(result);
}
const entriesKey = map => Object.keys(map || {}).sort().map(id => `${id}:${map[id]}`).join(',');
function saleWalkKey(state, walk) {
    const crafted = state.stats?.shotCraft, demand = state.stats?.clanMarketDemand;
    return [state.characterId, crafted?.productId, crafted?.unitPrice, demand?.itemId, demand?.maxPrice,
        entriesKey(state.stats?.clanMaterialDemand), walk.personalShot, walk.limit, walk.onlyNpc, walk.presenceOnly,
        entriesKey(walk.reserved), [...walk.arrowSales].map(([id, count]) => `${id}:${count}`).join(','),
        invoke('GameServer/Items/ItemAcquisitionCatalog').revision(),
        invoke('GameServer/Bot/Economy/BotEconomyPricing').economyRate(), ClanSimulationConfig.bloodMarkMaxPrice].join('|');
}
// The walk's tables read by identity (the source reader too: a test replaces it).
function saleTables() {
    return [DataCache.items, DataCache.newbieItems, C4RecipeItems.loadRecipeItems(), BotMarketPricing.npcPriceRows(),
        invoke('GameServer/Items/ItemAcquisitionCatalog').hasSource];
}
function saleCopy(result) {
    return Array.isArray(result) ? result.map(row => row.objectIds ? { ...row, objectIds: row.objectIds.slice() } : { ...row }) : result;
}
function walkSale(state, { reserved, arrowSales, personalShot, limit, onlyNpc, presenceOnly }) {
    const candidatesFor = (item) => {
        const selfId = Number(item?.selfId || 0);
        if (personalShot !== 0 && selfId === personalShot) return [];
        const template = templateFor(selfId);
        const npcOnly = isNpcOnlyItem(item, template, state);
        const sellableAmount = Math.min(saleFreeAmount(state, item, reserved, { template, npcOnly }),
            ArrowStock.isArrow(item) ? Number(arrowSales.get(selfId) || 0) : Infinity);
        if (!selfId || selfId === 57 || BeginnerShots.isRestricted(selfId) || sellableAmount <= 0) return [];

        // Unsupported stock stays owned; neither a board sale nor NPC cleanup
        // may turn a service item's nominal price into bot income.
        if (isQuestItem(item, template) || (!invoke('GameServer/Items/ItemAcquisitionCatalog').hasSource(selfId)
            && !(template && isSkillBookItem(item, template)))) return [];
        const kind = kindFor(item, template);
        if (onlyNpc && !npcOnly) return [];
        const clanProgression = isClanProgressionItem(item);
        if (!npcOnly && !clanProgression && !isMarketRecipeItem(item)
            && !isEnchantScroll(item)
            && !CRYSTALS.has(selfId)
            && !SELLABLE_KINDS.some((prefix) => kind.startsWith(prefix))) return [];

        // NPC-only recipes and unmapped books are explicit cleanup targets. They
        // must not inherit the generic starter-loot protection, otherwise a
        // generated bot can carry the same book forever after a market visit.
        const sellableCount = sellableAmount;
        const base = basePrice(item, template);
        // Recipes and spellbooks must still be liquidatable when their datapack
        // price is zero. The NPC path applies its own minimum price of one.
        const clanPrice = clanProgression
            ? Math.max(1, Number(state?.stats?.clanMarketDemand?.itemId) === selfId
                ? Number(state?.stats?.clanMarketDemand?.maxPrice || 0)
                : Number(ClanSimulationConfig.bloodMarkMaxPrice || 1))
            : 0;
        const price = clanProgression
            ? clanPrice
            : npcOnly ? Math.max(priceFor(state, item, template), NpcSellRules.npcBuyPrice(base)) : priceFor(state, item, template);
        if (price <= 0 || sellableCount <= 0) return [];
        if (presenceOnly) return [true];
        const candidate = {
            selfId,
            name: item.name || template?.template?.name || `Item ${selfId}`,
            kind,
            rank: isMarketRecipeItem(item)
                ? recipeProductRank(item) : item.rank || template?.etc?.rank || 'none',
            count: sellableCount,
            enchant: 0, npcComparable: true,
            price,
            basePrice: base
        };
        if (!Array.isArray(item.instances) || !item.instances.length) return [{ ...candidate,
            enchant:Number(item.enchant || 0),npcComparable:Number(item.enchant || 0)===0 }];
        const groups = new Map();
        let left = sellableCount;
        for (const instance of item.instances) {
            if (instance.equipped || left <= 0) continue;
            const count = Math.min(left, Number(instance.amount || 1));
            const enchant = Number(instance.enchant || 0);
            const row = groups.get(enchant) || { ...candidate,count:0,enchant,npcComparable:enchant===0,
                objectId:Number(instance.id),objectIds:[] };
            row.count += count;row.objectIds.push(Number(instance.id));groups.set(enchant,row);left -= count;
        }
        if (left > 0) { const row = groups.get(0) || {...candidate,count:0};row.count += left;groups.set(0,row); }
        return [...groups.values()];
    };
    if (presenceOnly) {
        for (const item of Object.values(state?.inventory || {})) if (candidatesFor(item).length) return true;
        return false;
    }
    return Object.values(state?.inventory || {}).flatMap(candidatesFor).sort((a, b) => {
        const craftedShotId = Number(state?.stats?.shotCraft?.productId || 0);
        const craftedPriority = Number(b.selfId === craftedShotId) - Number(a.selfId === craftedShotId);
        return craftedPriority || b.price - a.price || a.selfId - b.selfId;
    }).slice(0, limit);
}

function npcLiquidationCandidates(state, options = {}) {
    const maxUnitPrice = Math.max(1, Number(options.maxUnitPrice) || NPC_LIQUIDATION_MAX_UNIT_PRICE);
    // Do not pass onlyNpc here: low-grade gear and cheap materials are not
    // intrinsically NPC-only, but the market policy deliberately routes them
    // to the NPC shop during cleanup. Filter the unified sale set after the
    // starter-loot protection has been applied.
    return saleCandidates(state, {
        unlimited: true,
        allowPreTradeCleanup: options.allowPreTradeCleanup === true
    }).filter((item) => {
        if (isClanProgressionItem(item) || isGradeCrystal(item)) return false;
        const gear = String(item.kind || '').startsWith('Weapon.') || String(item.kind || '').startsWith('Armor.');
        const lowGradeGear = gear && gradeIndex(item.rank) < gradeIndex('c');
        return isNpcOnlyItem(item) || lowGradeGear || item.basePrice <= maxUnitPrice;
    }).map((item) => ({
        ...item,
        npcPrice: NpcSellRules.npcBuyPrice(item.basePrice)
    }));
}

function unusedArrowCandidates(state) {
    if (!ArrowStock.unused(state).length) return [];
    return saleCandidates(state, { unlimited: true, keptAmounts: {} })
        .filter(ArrowStock.isArrow)
        .map(item => ({ ...item, npcPrice: NpcSellRules.npcBuyPrice(item.basePrice) }));
}

function skillBookSaleCandidates(state) {
    if (!Object.values(state.inventory || {}).some(item => item.amount > 0 && isSkillBookItem(item))) return [];
    return saleCandidates(state, { unlimited: true, onlyNpc: true })
        .filter(item => isSkillBookItem(item))
        .map(item => ({ ...item, npcPrice: NpcSellRules.npcBuyPrice(item.basePrice) }));
}

// Materials remain useful for future crafting/trading regardless of their NPC
// value. Gear is worth retaining only once it has crossed out of the starter
// trash band, leaving cheap no-grade drops for liquidation.
function isWarehouseCandidate(item, template = templateFor(item?.selfId)) {
    if (isQuestItem(item, template) || ArrowStock.isArrow(item)) return false;
    const selfId = Number(item?.selfId || 0);
    const amount = Number(item?.amount || 0);
    const kind = item?.kind || template?.template?.kind || '';
    if (!selfId || selfId === 57 || amount <= 0 || item?.equipped) return false;
    if (isClanProgressionItem(item)) return true;
    if (isNpcOnlyItem(item, template)) return false;
    if (kind.startsWith('Other.Material')) return true;
    // Many C4 enchant scrolls are intentionally non-stackable. Preserve
    // valuable surplus in the warehouse so it cannot permanently consume
    // backpack capacity while the peer market has no ready buyer. Other
    // scrolls are no bot's consumables: the NPC buys them (isSpareConsumable).
    if (isEnchantScroll(item)) return true;
    return (kind.startsWith('Weapon.') || kind.startsWith('Armor.'))
        && basePrice(item, template) > WAREHOUSE_GEAR_MIN_BASE_PRICE;
}

let CraftWarehousePolicy = null;
function warehouseCandidates(state) {
    // Personal surplus finances equipment. Craft inputs and accepted native
    // obligations are already protected by reservations, not spare storage.
    if (invoke('GameServer/Bot/AI/PersonalGearProgression').adventurer(state)) {
        const retained = retainedEquipmentAmounts(state);
        const Policy = (CraftWarehousePolicy ||= require('./CraftWarehousePolicy'));
        const active = Policy.planFor(state);
        if (!active && !Object.keys(retained).length) return [];
        const Warehouse = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex');
        if (!Warehouse.ready()) return [];
        const stored = Warehouse.inventory(state);
        const primary = equipmentMaterialAmounts(state, state.stats?.equipmentPlan);
        const production = productionInputAmounts(state);
        const clan = invoke('GameServer/Clan/ClanSupplyPolicy').reservedAmounts(state);
        const rows = [];
        // Keep a ready stage in the bag. Otherwise park the active kit's
        // collected materials; key parts stay with the bot during the first stage.
        if (active && !Policy.stage(state, [])) {
            const stock = Policy.available(state, Object.values(stored));
            const combined = { ...state, inventory: stock.combined };
            const demand = equipmentMaterialAmounts(combined, state.stats.equipmentPlan);
            const keys = new Set(active.paused || !active.recipe ? [] : Policy.keyInputs(state, active.recipe).map(row => Number(row.selfId)));
            for (const [id, needed] of Object.entries(demand)) {
                const item = state.inventory?.[id];
                if (!item || item.equipped || keys.has(Number(id)) || holdsEventStock(state, id)
                    || !(isWarehouseCandidate(item) || isGradeCrystal(item))) continue;
                const free = Number(stock.bag[id] || 0);
                const amount = Math.min(free, Math.max(0, Number(needed) - Number(stock.warehouse[id] || 0)));
                if (amount > 0) rows.push({ ...item, amount, equipped: false, equippedCount: 0,
                    equippedSlots: [], slot: 0, craftDepositTarget: Number(active.plan.target.selfId), craftDepositKind: 'active' });
            }
        }
        for (const [id, held] of Object.entries(retained)) {
            const item = state.inventory?.[id];
            if (!item || item.equipped || holdsEventStock(state, id) || !(isWarehouseCandidate(item) || isGradeCrystal(item))) continue;
            const other = Number(primary[id] || 0) + Number(production[id] || 0) + Number(clan[id] || 0);
            const free = invoke('GameServer/Bot/Economy/WealthCraftDecision').freeAmount(state, item, { [id]: other });
            const amount = Math.min(free, Math.max(0, Number(held) - Number(stored[id]?.amount || 0)));
            if (amount > 0 && !rows.some(row => Number(row.selfId) === Number(id)))
                rows.push({ ...item, amount, equipped: false, equippedCount: 0, equippedSlots: [], slot: 0,
                    craftDepositTarget: Number(state.stats?.equipmentPlan?.inputPreparation?.target?.selfId || 0), craftDepositKind: 'retained' });
        }
        return rows;
    }
    const reserved = saleReservations(state);
    return Object.values(state?.inventory || {}).flatMap((item) => {
        if (holdsEventStock(state, item.selfId)) return [];
        const equipped = Math.max(0, Number(item.equippedCount ?? (item.equipped ? 1 : 0)) || 0);
        // Reservations include equipped copies, as in unreservedActorItems.
        const keep = gnomeStock(state, item.selfId) ? Number(item.amount || 0)
            : Math.max(equipped, Number(reserved[Number(item.selfId)] || 0));
        const amount = Math.max(0, Number(item.amount || 0) - keep);
        const candidate = { ...item, amount, equipped: false, equippedCount: 0, equippedSlots: [], slot: 0 };
        return amount > 0 && isWarehouseCandidate(candidate) ? [candidate] : [];
    });
}

function saleSummary(state, options = {}) {
    const items = saleCandidates(state, options);
    return {
        items,
        itemCount: items.reduce((sum, item) => sum + Number(item.count || 0), 0),
        marketValue: items.reduce((sum, item) => sum + Number(item.count || 0) * Number(item.price || 0), 0)
    };
}

module.exports = {
    INVENTORY_SLOT_LIMIT,
    NPC_ONLY_CLEANUP_MIN_SLOTS,
    NPC_LIQUIDATION_MAX_UNIT_PRICE,
    NPC_ONLY_KINDS,
    CLAN_PROGRESSION_ITEM_IDS,
    WAREHOUSE_GEAR_MIN_BASE_PRICE,
    basePrice,
    canLearnRecipe,
    craftLevelFor: CraftShopService.craftLevelFor,
    gradeIndex,
    isBelowCGrade,
    isClanProgressionItem,
    isGradeCrystal,
    gnomeStock,
    gnomeAsk,
    gnomeFloor,
    isNpcOnlyItem,
    isQuestItem,
    isRecipeItem,
    recipeProductRank,
    isMarketRecipeItem,
    isShotRecipeItem,
    isSkillBookItem,
    isStarterEquipment,
    cleanupCounted, inventoryCleanupNeed,
    inventorySlotCount,
    soloSaleSlotLimit,
    saleSlots,
    clearingRows,
    saleSeen,
    openSaleKinds,
    saleRetryHolds,
    useBoard,
    npcOnlySlotCount,
    isWarehouseCandidate,
    npcLiquidationCandidates,
    unusedArrowCandidates,
    skillBookSaleCandidates,
    priceFor,
    protectedStarterLootAmount,
    recipeDisposition,
    recipeInfo,
    reservedCombinationAmounts,
    reservedCraftAmounts,
    reservedEquipmentAmounts,
    withReservations,
    equipmentMaterialAmounts,
    collectedEquipmentInputs,
    productionInputAmounts,
    kitGear,
    recipeInputAmounts,
    saleReservations,
    capDeferredInputs,
    equipmentInputPlan,
    retainedEquipmentAmounts,
    storedEquipmentAmounts,
    reservationInputKey,
    saleCandidates,
    keptStock,
    saleFreeAmount,
    saleSummary,
    isSpareConsumable,
    unreservedActorItems,
    warehouseCandidates
};
