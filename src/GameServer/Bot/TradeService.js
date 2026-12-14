const BeginnerShots = require('../Items/C4BeginnerShots');
const { ITEM: { seal: CLAN_AMBITION_SEAL } } = require('../Clan/ClanAmbitionRules');
const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const InventoryLimits = require('../Inventory/InventoryLimits');
const DataCache = invoke('GameServer/DataCache');
const Database  = invoke('Database');
const Item = invoke('GameServer/Item/Item');
const ItemDisposition = invoke('GameServer/Bot/Economy/ItemDisposition');
const MarketOpportunity = invoke('GameServer/Bot/Economy/MarketOpportunity');
const World = invoke('GameServer/World/World');
const PrivateStoreTrade = invoke('GameServer/PrivateStoreTrade');
const MAX_INT32 = 0x7fffffff;
const storePurchaseQueues = new WeakMap();
const actorIdPurchaseQueues = new Map();
const actorPurchaseQueues = new WeakMap();
// Runtime-only source identity: object spread preserves this symbol, JSON
// and persisted item/state fields omit it. Repricing never loses the author's
// configured line, even after another player opened the merchant's window.
const staticPriceSource = Symbol('staticMerchantSource');

function isBotActor(actor) {
    const session = actor?.session;
    return session?.botSession === true || session?.constructor?.name === 'BotSession'
        || String(session?.accountId || '').startsWith('bot_');
}

function storeItemPrice(store, item, actor = null) {
    const source = item[staticPriceSource];
    if (!source) return Number(item.price);
    const pricing = invoke('GameServer/Bot/Economy/StaticMerchantPricing');
    return isBotActor(actor) ? pricing.botPriceFor(source.store, source.line)
        : pricing.priceFor(source.store, source.line, { viewerId: actor?.fetchId?.() || 0, actor,
            enchant: Number((actor && Number(store.storeType) === 3
                ? sellableCopy(actor, item.selfId) : null)?.fetchEnchantLevel?.() || 0) });
}

function storeSaleQuote(store, item, actor, inventoryItem = null) {
    const source = item[staticPriceSource];
    if (!source || isBotActor(actor) || Number(store.storeType) !== 3) {
        return { price: storeItemPrice(store, item, actor), count: Number(item.count) };
    }
    const held = inventoryItem || sellableCopy(actor, item.selfId);
    return invoke('GameServer/Bot/Economy/StaticMerchantPricing').buyQuote(source.store,
        { ...source.line, count: item.count }, { actor, viewerId: actor?.fetchId?.() || 0,
            enchant: Number(held?.fetchEnchantLevel?.() || 0) });
}

function refreshStorePrices(store, actor = null) {
    for (const item of store?.items || []) {
        if (item[staticPriceSource]) item.price = storeItemPrice(store, item, actor);
    }
    return store;
}

// Native C4 store windows cannot quote a price wider than their D field.
// Keep the exact price for HTML and execution; omitted native rows have no quote.
// The gear reserve lines sell bots only: the player's window (and so his
// purchase, which buys only quoted rows) leaves them out.
function nativeStoreItems(store, priceFor = null) {
    const WireD = invoke('Packet/WireD');
    const visible = (store?.items || []).filter(item => item.reserve !== true);
    const quoted = priceFor ? visible.map(item => ({ ...item, price: priceFor(item) })) : visible;
    return quoted.filter(item => WireD.isRepresentable(item.price));
}

// A static buyer takes anything a player sells it and nothing from a bot (our
// rule: the configured city stores serve players; a bot sells to the board, a
// crafter's bid or the NPC). Preview and queued execution share this gate so
// neither buyer selection nor a direct/stale arrival bypasses it.
function acceptsSellerItem(actor, storeItem) {
    if (BeginnerShots.isRestricted(storeItem.selfId)) return false;
    return !storeItem[staticPriceSource] || !isBotActor(actor);
}

function actorQueueBinding(actor) {
    const id = Number(actor?.fetchId?.());
    if (Number.isSafeInteger(id) && id > 0) {
        return { map: actorIdPurchaseQueues, key: id, dedupeKey: `id:${id}` };
    }
    return { map: actorPurchaseQueues, key: actor, dedupeKey: actor };
}

function sameActor(left, right) {
    if (!left || !right) return false;
    if (left === right) return true;
    const leftId = Number(left.fetchId?.());
    const rightId = Number(right.fetchId?.());
    return Number.isSafeInteger(leftId) && leftId > 0 && leftId === rightId;
}

async function withTradeQueues(store, selfId, actors, operation) {
    if (!storePurchaseQueues.has(store)) storePurchaseQueues.set(store, new Map());
    const storeQueues = storePurchaseQueues.get(store);
    const queueKey = typeof selfId === 'string' ? selfId : String(Number(selfId));
    const seenActors = new Set();
    const actorBindings = [];
    for (const actor of actors) {
        if (!actor) continue;
        const binding = actorQueueBinding(actor);
        if (seenActors.has(binding.dedupeKey)) continue;
        seenActors.add(binding.dedupeKey);
        actorBindings.push(binding);
    }
    const predecessors = [
        storeQueues.get(queueKey) || Promise.resolve(),
        ...actorBindings.map(({ map, key }) => map.get(key) || Promise.resolve())
    ];
    const ready = Promise.all(predecessors.map((pending) => pending.catch(() => null)));
    let release;
    const gate = new Promise((resolve) => { release = resolve; });
    const queued = ready.then(() => gate);
    storeQueues.set(queueKey, queued);
    actorBindings.forEach(({ map, key }) => map.set(key, queued));

    await ready;
    try {
        return await operation();
    } finally {
        release();
        actorBindings.forEach(({ map, key }) => {
            if (map.get(key) === queued) map.delete(key);
        });
        if (storeQueues.get(queueKey) === queued) storeQueues.delete(queueKey);
        if (storeQueues.size === 0 && storePurchaseQueues.get(store) === storeQueues) {
            storePurchaseQueues.delete(store);
        }
    }
}

async function runPostCommitCallback(label, callback, result, storeItem) {
    if (typeof callback !== 'function') return;
    try {
        await callback(result, storeItem);
    } catch (error) {
        result.callbackWarning = error?.message || String(error);
        utils.infoWarn('BotTrade', '%s callback failed after committed trade: %s', label, result.callbackWarning);
    }
}

function itemTemplate(selfId) {
    return ItemTemplateIndex.find(DataCache.items, selfId);
}

function isStackableTemplate(template) {
    return (template?.etc?.stackable ?? template?.stackable) === true;
}

function itemName(selfId) {
    return itemTemplate(selfId)?.template?.name ?? `Item ${selfId}`;
}

function itemBasePrice(selfId) {
    return itemTemplate(selfId)?.template?.price ?? 0;
}

// A store line priced at rate x the datapack price: the configured store's one
// price rule (StaticMerchantPricing.configuredPrice).
function ratedPrice(selfId, rate) {
    return invoke('GameServer/Bot/Economy/StaticMerchantPricing').configuredPrice({ selfId, priceRate: rate });
}

function storeLoc(actor) {
    return {
        locX: actor.fetchLocX(),
        locY: actor.fetchLocY(),
        locZ: actor.fetchLocZ()
    };
}

function distance2d(a, b) {
    const dx = a.locX - b.locX;
    const dy = a.locY - b.locY;
    return Math.sqrt(dx * dx + dy * dy);
}

function fetchAdena(actor) {
    return actor.backpack.fetchItemFromSelfId(57);
}

function isSellableInventoryItem(item) {
    return item && !BeginnerShots.isRestricted(item.fetchSelfId?.()) && !item.fetchPetLocked?.()
        && !require('../Siege/CastleServices').isRegalia(item.fetchSelfId())
        && !item.fetchEquipped() && item.fetchSelfId() !== 57 && item.fetchSelfId() !== CLAN_AMBITION_SEAL;
}

// The copies a sale to a buy store may take: not reserved by the bot's
// plans, not equipped, not pet-locked, not Adena.
function sellableActorItems(actor, state) {
    const bot = isBotActor(actor);
    return ItemDisposition.unreservedActorItems(state, actor.backpack.fetchItems())
        .filter(item => isSellableInventoryItem(item) && (!bot || !ItemDisposition.isSkillBookItem({ selfId: item.fetchSelfId() })));
}

function normalizeStoreItems(storeCfg, { staticStore = false } = {}) {
    let fakeObjectIdSeq = 600000000 + utils.randomNumber(100000000);
    const pricing = staticStore ? invoke('GameServer/Bot/Economy/StaticMerchantPricing') : null;
    return storeCfg.items.map((item) => ({
        objectId: ++fakeObjectIdSeq,
        selfId: item.selfId,
        price: pricing ? pricing.priceFor(storeCfg, item) : item.price ?? ratedPrice(item.selfId, item.priceRate ?? 1),
        count: item.count ?? 1,
        ...(pricing && item.reserve === true ? { reserve: true } : {}),
        ...(pricing ? { [staticPriceSource]: { store: storeCfg, line: item } } : {})
    })).filter((item) => !staticStore || item.price > 0);
}

function notifyInventoryMutation(actor, selfId) {
    const backpack = actor?.backpack;
    if (!backpack) return;
    backpack.inventoryRevision = Number(backpack.inventoryRevision || 0) + 1;
    if (typeof backpack.fetchItems === 'function') Item.bindInventory(backpack);
    backpack.onInventoryChange?.(selfId);
}

function assertCanGiveAdena(actor, amount) {
    if (!Number.isSafeInteger(amount) || amount < 0) {
        throw new Error('Invalid Adena amount.');
    }
    if (amount === 0) return;
    if (amount > MAX_INT32) {
        throw new Error('Adena limit exceeded.');
    }
    const adenaItem = fetchAdena(actor);
    if (!adenaItem) return;
    const current = Number(adenaItem.fetchAmount());
    const total = current + amount;
    if (!Number.isSafeInteger(current) || current < 0 || !Number.isSafeInteger(total) || total > MAX_INT32) {
        throw new Error('Adena limit exceeded.');
    }
}

async function findExistingStack(actor, selfId) {
    const backpack = actor?.backpack;
    if (!backpack) return null;
    if (typeof backpack.stackableExists === 'function') {
        try {
            const found = await backpack.stackableExists(selfId);
            if (found) return found;
        } catch {
            return null;
        }
    }
    return backpack.fetchItems?.().find(
        (ob) => Number(ob.fetchSelfId()) === Number(selfId) && ob.fetchStackable?.() === true
    ) || null;
}

async function assertCanGiveItem(actor, selfId, amount) {
    if (!Number.isSafeInteger(amount) || amount <= 0) {
        throw new Error('Invalid item amount.');
    }
    const itemDetails = itemTemplate(selfId);
    if (!itemDetails) {
        throw new Error(`Unknown item ${selfId}.`);
    }
    const stackable = isStackableTemplate(itemDetails);
    if (stackable) {
        if (amount > MAX_INT32) {
            throw new Error('Item stack limit exceeded.');
        }
        const existing = await findExistingStack(actor, itemDetails.selfId);
        if (existing) {
            const current = Number(existing.fetchAmount());
            const total = current + amount;
            if (!Number.isSafeInteger(current) || current < 0 || !Number.isSafeInteger(total) || total > MAX_INT32) {
                throw new Error('Item stack limit exceeded.');
            }
        }
    } else if (amount > InventoryLimits.MAX_CAPACITY) {
        throw new Error('Inventory capacity exceeded.');
    }
    return { itemDetails, stackable };
}

async function deductAdena(actor, amount) {
    if (!Number.isSafeInteger(amount) || amount < 0) {
        throw new Error('Invalid Adena amount.');
    }
    if (amount === 0) return;
    const adenaItem = fetchAdena(actor);
    const current = Number(adenaItem?.fetchAmount?.() ?? 0);
    if (!adenaItem || !Number.isSafeInteger(current) || current < amount) {
        // An Error: its readers name a refusal for money by its message (ShoppingState).
        throw Error("Not enough Adena.");
    }

    const total = current - amount;
    if (total > 0) {
        await Database.updateItemAmount(actor.fetchId(), adenaItem.fetchId(), total);
        adenaItem.setAmount(total);
    } else {
        await Database.deleteItem(actor.fetchId(), adenaItem.fetchId());
        actor.backpack.items = actor.backpack.items.filter((ob) => Number(ob.fetchId()) !== Number(adenaItem.fetchId()));
        notifyInventoryMutation(actor, 57);
    }
}

async function giveAdena(actor, amount) {
    assertCanGiveAdena(actor, amount);
    if (amount === 0) return;
    const adenaItem = fetchAdena(actor);
    if (adenaItem) {
        const total = Number(adenaItem.fetchAmount()) + amount;
        await Database.updateItemAmount(actor.fetchId(), adenaItem.fetchId(), total);
        adenaItem.setAmount(total);
        return;
    }

    const packet = await Database.setItem(actor.fetchId(), {
        selfId: 57,
        name: 'Adena',
        amount,
        equipped: false,
        slot: 0
    });
    actor.backpack.insertItem(Number(packet.insertId), 57, { amount });
}

// The handle of a row giveItem inserted that the backpack does not hold: enough
// for takeItem to delete that row.
function insertedRow(id, amount) {
    return { fetchId: () => id, fetchAmount: () => amount, setAmount: (value) => { amount = value; } };
}

// Resolves with the grant list [{ item, amount }, ...] so callers can roll back
// either a stack increment or every individual non-stackable row created.
async function giveItem(actor, selfId, amount, metadata = {}) {
    const { itemDetails, stackable } = await assertCanGiveItem(actor, selfId, amount);
    if (stackable) {
        const existing = await findExistingStack(actor, itemDetails.selfId);
        if (existing) {
            const current = Number(existing.fetchAmount());
            const total = current + amount;
            if (!Number.isSafeInteger(current) || current < 0 || !Number.isSafeInteger(total) || total > MAX_INT32) {
                throw new Error('Item stack limit exceeded.');
            }
            await Database.updateItemAmount(actor.fetchId(), existing.fetchId(), total);
            actor.backpack.updateAmount(existing.fetchId(), total);
            return [{ item: existing, amount }];
        }
    }

    const enchant = Math.max(0, Number(metadata.enchant) || 0);
    const packets = await Database.setItemInstances(actor.fetchId(), {
        selfId: itemDetails.selfId,
        name: itemDetails.template.name,
        amount,
        ...(enchant > 0 ? { enchant } : {}),
        equipped: false,
        slot: itemDetails.etc?.slot ?? 0
    });
    const inserted = Array.isArray(packets) ? packets : (packets ? [packets] : []);
    const grants = [];
    try {
        if (!inserted.length || (stackable ? inserted.length !== 1 : inserted.length !== amount)) {
            throw new Error('Failed to create item instances.');
        }
        for (const packet of inserted) {
            const objectId = Number(packet?.insertId);
            if (!Number.isSafeInteger(objectId) || objectId <= 0) {
                throw new Error('Invalid item instance id.');
            }
            const rowAmount = stackable ? Number(packet.amount ?? amount) : 1;
            if (!Number.isSafeInteger(rowAmount) || rowAmount <= 0 || rowAmount > MAX_INT32) {
                throw new Error('Invalid item instance amount.');
            }
            const insertData = enchant > 0 ? { amount: rowAmount, enchant } : { amount: rowAmount };
            actor.backpack.insertItem(objectId, itemDetails.selfId, insertData);
            // The new row, even when the backpack did not take it: a rollback
            // must be able to delete exactly this row.
            const backpackItems = Array.isArray(actor.backpack?.items)
                ? actor.backpack.items
                : (actor.backpack?.fetchItems?.() || []);
            const entry = backpackItems.find((candidate) => Number(candidate.fetchId()) === objectId)
                || insertedRow(objectId, rowAmount);
            grants.push({ item: entry, amount: rowAmount });
        }
    } catch (error) {
        let removedAny = false;
        let rollbackError = null;
        for (const packet of inserted) {
            const objectId = Number(packet?.insertId);
            if (!Number.isSafeInteger(objectId) || objectId <= 0) continue;
            try {
                await Database.deleteItem(actor.fetchId(), objectId);
                if (Array.isArray(actor.backpack?.items)) {
                    const nextItems = actor.backpack.items.filter((candidate) => Number(candidate.fetchId()) !== objectId);
                    if (nextItems.length !== actor.backpack.items.length) {
                        actor.backpack.items = nextItems;
                        removedAny = true;
                    }
                }
            } catch (cleanupError) {
                if (!rollbackError) rollbackError = cleanupError;
            }
        }
        if (removedAny) notifyInventoryMutation(actor, itemDetails.selfId);
        if (rollbackError && error && typeof error === 'object' && !error.rollbackError) {
            error.rollbackError = rollbackError;
        }
        throw error;
    }
    return grants;
}

// The copy a buy store takes: the offered one (objectId), else the first
// sellable copy. Never a worn or pet-locked one.
function sellableCopy(actor, selfId, objectId = null) {
    return actor.backpack.fetchItems().find((item) => (
        Number(item.fetchSelfId()) === Number(selfId)
        && (!objectId || Number(item.fetchId()) === Number(objectId))
        && isSellableInventoryItem(item)
    )) || null;
}

async function takeItem(actor, selfId, amount, item = actor.backpack.fetchItemFromSelfId(selfId)) {
    if (!Number.isSafeInteger(amount) || amount <= 0) {
        throw new Error('Invalid item amount.');
    }
    const current = Number(item?.fetchAmount?.() ?? 0);
    if (!item || !Number.isSafeInteger(current) || current < amount) {
        throw new Error('Not enough items.');
    }

    const total = current - amount;
    if (total > 0) {
        await Database.updateItemAmount(actor.fetchId(), item.fetchId(), total);
        item.setAmount(total);
    } else {
        await Database.deleteItem(actor.fetchId(), item.fetchId());
        actor.backpack.items = actor.backpack.items.filter((ob) => Number(ob.fetchId()) !== Number(item.fetchId()));
        notifyInventoryMutation(actor, Number(item.fetchSelfId?.() ?? selfId));
    }
}

async function undoGrants(actor, selfId, grants) {
    let firstError = null;
    for (let index = grants.length - 1; index >= 0; index--) {
        const grant = grants[index];
        try {
            await takeItem(actor, selfId, grant.amount, grant.item);
        } catch (error) {
            if (!firstError) firstError = error;
        }
    }
    if (firstError) throw firstError;
}

// The board's buy record in this town a hot bot sells into, as { offer,
// score, sale }, or null: the buy ads it chose to answer by the cold bots'
// one sale decision (MarketListingPolicy.evaluate, MarketPricing.disposition:
// an ad against the NPC, the board and keeping the item), over the items it
// may sell (its reservations kept); of those in this town, the record that
// pays most. sale: selfId -> the units decided for that record. A buy shop's
// stall is walked to; a buy ad is answered by record at its place, hot as cold.
// options.now: the decision point (tests).
function findAfkBuyerForActor(actor, town, state = null, options = {}) {
    const ListingPolicy = invoke('GameServer/Bot/Economy/MarketListingPolicy');
    const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
    const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
    const items = sellableActorItems(actor, state);
    if (!items.length) return null;
    const seller = ListingPolicy.actorState({ actor, coldLifeState: state });
    seller.inventory = { ...LifeState.inventorySummaryFromItems(items),
        ...(seller.inventory['57'] ? { 57: seller.inventory['57'] } : {}) };
    // Shopping sends the first physical object's lot before any other copy.
    const firstSaleUnits = new Map();
    for (const item of items) {
        const selfId = Number(item.fetchSelfId());
        if (!firstSaleUnits.has(selfId)) firstSaleUnits.set(selfId, Number(item.fetchAmount()));
    }
    const records = new Map();
    const board = MarketOpportunity.liveBuyBoard(town?.name, actor.fetchId());
    for (const answer of ListingPolicy.evaluate(seller, { unlimited: true, now: options.now, board, firstSaleUnits }).answers) {
        if (answer.line.town !== town?.name) continue;
        const record = records.get(answer.line.recordId) || { line: answer.line, score: 0, sale: {} };
        // Expected receipts: a conditional bid pays only its willing units.
        record.score += answer.receipts;
        record.sale[answer.line.selfId] = (record.sale[answer.line.selfId] || 0) + answer.count;
        records.set(answer.line.recordId, record);
    }
    let best = null;
    for (const record of records.values()) {
        if (best && record.score <= best.score) continue;
        const offer = record.line.liveOffer || AfkTrade.offerOf(record.line, town.name);
        if (offer && (!options.accept || options.accept(offer))) best = { offer, score: record.score, sale: record.sale };
    }
    return best;
}

function previewSaleToStore(actor, store, options = {}) {
    if (!store || store.storeType !== 3) {
        return { totalAdena: 0, itemCount: 0, lines: [] };
    }

    let totalAdena = 0;
    let itemCount = 0;
    const lines = [];

    let liveBudget = store.kind === 'player' ? Number(options.buyerActor?.backpack?.fetchTotalAdena?.() || 0) : Infinity;
    const sellerState = options.state || actor?.session?.coldLifeState || null;
    sellableActorItems(actor, options.state)
        .forEach((inventoryItem) => {
            const storeItem = store.items.find((item) => item.selfId === inventoryItem.fetchSelfId() && item.count > 0);
            if (!storeItem) return;
            if (store.kind === 'player' && Number(inventoryItem.fetchEnchantLevel?.() || 0) !== Number(storeItem.enchant || 0)) return;
            if (!acceptsSellerItem(actor, storeItem)) return;

            const price = storeItemPrice(store, storeItem, actor);
            const floor = isBotActor(actor) ? ItemDisposition.gnomeFloor(sellerState, inventoryItem.fetchSelfId()) : 0;
            if (floor > 0 && !(price >= floor)) return;
            const already = lines.filter(line => line.selfId === inventoryItem.fetchSelfId()).reduce((sum, line) => sum + line.qty, 0);
            const qty = Math.min(inventoryItem.fetchAmount(), storeItem.count - already,
                options.sale ? Number(options.sale[storeItem.selfId] || 0) - already : Infinity,
                Math.floor(liveBudget / price));
            if (qty <= 0) return;

            const payout = qty * price;
            liveBudget -= payout;
            totalAdena += payout;
            itemCount += qty;
            lines.push({
                objectId: inventoryItem.fetchId(),
                selfId: inventoryItem.fetchSelfId(),
                name: inventoryItem.fetchName(),
                qty,
                price,
                payout
            });
        });

    return { totalAdena, itemCount, lines };
}

async function buyItemsFromPlayerStore(buyerSession, sellerSession, store, rows, options = {}) {
    const actor = buyerSession?.actor;
    if (buyerSession?.playerAutopilot && (!buyerSession.autopilotPermissions?.marketTrade || buyerSession.characterLeaving)) {
        throw Error('autopilot_trade_cancelled');
    }
    if (!store || store.storeType !== 1 || store.kind !== 'player' || store.afkTrade === true) {
        throw new Error('This store is not selling items.');
    }
    return withTradeQueues(store, 'batch', [actor, sellerSession?.actor], async () => (
        PrivateStoreTrade.buyItems(buyerSession, sellerSession, store, rows, options)
    ));
}

async function buyFromStore(actor, store, selfId, qty, options = {}) {
    if (actor.session?.playerAutopilot && (!actor.session.autopilotPermissions?.marketTrade || actor.session.characterLeaving))
        throw Error('autopilot_trade_cancelled');
    if (BeginnerShots.isRestricted(selfId)) throw new Error("Beginner shots cannot be traded.");
    if (!store || store.storeType !== 1) {
        throw new Error("This store is not selling items.");
    }

    const liveSeller = store.kind === 'player'
        ? (World.user?.sessions || []).find(session => Number(session.actor?.fetchId?.()) === Number(store.ownerId))
        : null;
    return withTradeQueues(store, selfId, [actor, liveSeller?.actor], async () => {
        if (store.kind === 'player') return PrivateStoreTrade.buy(actor, liveSeller, store, selfId, qty, options);
        store.activePurchases = Math.max(0, Number(store.activePurchases || 0)) + 1;
        try {
            if (store.repricing === true) {
                throw new Error("Store listing changed.");
            }
            if (options.expectedRevision !== undefined && Number(store.revision || 1) !== Number(options.expectedRevision)) {
                throw new Error("Store listing changed.");
            }
            // A reserve piece has a crafter row (sold to named classes only) and, in a
            // trader town, a trader row: a bot takes the first row of the item sold to it.
            const storeItem = store.items.find((item) => Number(item.selfId) === Number(selfId)
                && !(isBotActor(actor) && (item[staticPriceSource]?.line?.buyerClasses || item[staticPriceSource]?.line?.buyerRole)
                    && !require('./Economy/ProductionPolicy').allowsFixed(item[staticPriceSource].line, actor)));
            if (!storeItem) {
                throw new Error("Item is not available.");
            }
            if (storeItem[staticPriceSource] && isBotActor(actor)
                && !require('./Economy/ProductionPolicy').allowsFixed(storeItem[staticPriceSource].line, actor)) {
                throw new Error('Static merchant item is unavailable to bots.');
            }
            const unitPrice = storeItemPrice(store, storeItem, actor);
            if (!Number.isSafeInteger(unitPrice) || unitPrice <= 0) {
                throw new Error('Invalid store price.');
            }
            if (options.expectedUnitPrice !== undefined && unitPrice !== Number(options.expectedUnitPrice)) {
                throw new Error("Store price changed.");
            }

            const requestedQty = Number(qty);
            if (!Number.isSafeInteger(requestedQty) || requestedQty <= 0) {
                throw new Error("Invalid quantity.");
            }
            const buyQty = Math.min(requestedQty, Number(storeItem.count));
            if (!Number.isSafeInteger(buyQty) || buyQty <= 0) {
                throw new Error("Item is out of stock.");
            }

            const totalCost = unitPrice * buyQty;
            if (!Number.isSafeInteger(totalCost) || totalCost <= 0) {
                throw new Error('Invalid trade total.');
            }
            const buyerAdenaItem = fetchAdena(actor);
            const buyerAdena = Number(buyerAdenaItem?.fetchAmount?.() ?? 0);
            if (!buyerAdenaItem || !Number.isSafeInteger(buyerAdena) || buyerAdena < totalCost) {
                throw Error("Not enough Adena.");
            }
            await assertCanGiveItem(actor, selfId, buyQty);

            if (store.repricing === true
                || (options.expectedRevision !== undefined && Number(store.revision || 1) !== Number(options.expectedRevision))) {
                throw new Error("Store listing changed.");
            }
            const originalIndex = store.items.indexOf(storeItem);
            const originalCount = Number(storeItem.count);
            if (originalIndex < 0 || !Number.isSafeInteger(originalCount) || originalCount < buyQty) {
                throw new Error("Item is out of stock.");
            }
            // Reserve the finite lot synchronously, before any database await. A
            // second buyer therefore observes the reduced count even if this
            // purchase is still waiting on SQLite/network I/O.
            storeItem.count = originalCount - buyQty;
            if (storeItem.count <= 0) store.items = store.items.filter((item) => item !== storeItem);

            let adenaDeducted = false;
            try {
                await deductAdena(actor, totalCost);
                adenaDeducted = true;
                await giveItem(actor, selfId, buyQty);
            } catch (error) {
                // Restore the reserved lot before releasing the queue. This keeps
                // a failed purchase retryable and prevents a DB error from
                // silently destroying finite stock.
                storeItem.count = originalCount;
                if (!store.items.includes(storeItem)) {
                    store.items.splice(Math.max(0, Math.min(originalIndex, store.items.length)), 0, storeItem);
                }

                if (adenaDeducted) {
                    try {
                        await giveAdena(actor, totalCost);
                    } catch (rollbackError) {
                        if (error && typeof error === 'object') {
                            error.rollbackError = rollbackError;
                        }
                    }
                }
                throw error;
            }

            const result = { qty: buyQty, totalAdena: totalCost, name: itemName(selfId) };
            await runPostCommitCallback('afterPurchase', options.afterPurchase, result, storeItem);
            return result;
        } finally {
            store.activePurchases = Math.max(0, Number(store.activePurchases || 0) - 1);
        }
    });
}

async function sellToStore(actor, store, selfId, qty, options = {}) {
    if (actor.session?.playerAutopilot && (!actor.session.autopilotPermissions?.marketTrade || actor.session.characterLeaving))
        throw Error('autopilot_trade_cancelled');
    if (!store || store.storeType !== 3) {
        throw new Error("This store is not buying items.");
    }
    const buyerActor = store.kind === 'player'
        ? (World.user?.sessions || []).find(session => Number(session.actor?.fetchId?.()) === Number(store.ownerId))?.actor
        : store.budgetBacked === true ? options.buyerActor || null : null;
    return withTradeQueues(store, selfId, [actor, buyerActor], async () => {
        if (store.kind === 'player') return PrivateStoreTrade.sell(actor, buyerActor?.session, store, selfId, qty, options);
        store.activePurchases = Math.max(0, Number(store.activePurchases || 0)) + 1;
        try {
            if (store.repricing === true) {
                throw new Error("Store listing changed.");
            }

            const storeItem = store.items.find((item) => Number(item.selfId) === Number(selfId));
            if (!storeItem) {
                throw new Error("Item is not wanted.");
            }
            let actorItem = sellableCopy(actor, selfId, options.objectId);
            const quote = storeSaleQuote(store, storeItem, actor, actorItem);
            let unitPrice = quote.price;
            if (!Number.isSafeInteger(unitPrice) || unitPrice <= 0) {
                throw new Error('Invalid store price.');
            }
            if (options.expectedUnitPrice !== undefined && unitPrice !== Number(options.expectedUnitPrice)) {
                throw new Error('Store price changed.');
            }

            const requestedQty = Number(qty);
            if (!Number.isSafeInteger(requestedQty) || requestedQty <= 0) {
                throw new Error("Invalid quantity.");
            }
            if (!acceptsSellerItem(actor, storeItem)) {
                throw new Error('Static buyer item is unavailable to bots.');
            }
            const actorCount = actorItem ? actorItem.fetchAmount() : 0;
            let sellQty = Math.min(requestedQty, Number(actorCount), quote.count);
            if (!Number.isSafeInteger(sellQty) || sellQty <= 0) {
                throw new Error("No items to sell.");
            }

            const staticBuyer = !!storeItem[staticPriceSource] && !isBotActor(actor);
            let adQty = 0, adAdena = 0;
            const staticResult = (npcQty = 0, npcAdena = 0) => ({ qty: adQty + npcQty,
                totalAdena: adAdena + npcAdena, name: itemName(selfId), budgetBacked: false,
                adQty, adAdena, npcQty, npcAdena });
            if (staticBuyer) {
                const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
                const ads = quote.offers;
                let left = sellQty;
                for (const ad of ads) {
                    if (!left) break;
                    const amount = Math.min(left, Number(ad.storeItem.count));
                    if (!(amount > 0)) continue;
                    try {
                        const paid = await AfkTrade.sellToShop(actor.fetchId(), ad.store, selfId, amount, {
                            lineId: ad.storeItem.afkTradeLineId, objectId: actorItem.fetchId(),
                            expectedPrice: unitPrice });
                        if (paid.pending) {
                            // Earlier backed sales already moved physical goods. Keep
                            // their result and the merchant's remaining quantity exact.
                            storeItem.count -= adQty;
                            if (storeItem.count <= 0) store.items = store.items.filter(item => item !== storeItem);
                            const result = { ...staticResult(), pending: true, meetingId: paid.meetingId,
                                preparationId: paid.preparationId, token: paid.token };
                            if (adQty) await runPostCommitCallback('afterTrade', options.afterTrade, result, storeItem);
                            return result;
                        }
                        adQty += paid.amount;
                        adAdena += paid.totalPrice;
                        left -= paid.amount;
                    } catch (error) {
                        const message = String(error?.message || error);
                        if (!message.startsWith('afk_trade_') && ![
                            'trade_meeting_player_at_point', 'trade_meeting_point_changed',
                            'trade_meeting_quote_changed', 'trade_meeting_stock_changed',
                            'trade_meeting_party_busy', 'trade_meeting_preparation_changed'
                        ].includes(message)) throw error;
                    }
                }
                // Never liquidate the remainder below the confirmed price.
                // A smaller completed sale refreshes the window for the rest.
                storeItem.count -= adQty;
                if (storeItem.count <= 0) store.items = store.items.filter(item => item !== storeItem);
                actorItem = sellableCopy(actor, selfId, options.objectId);
                sellQty = Math.min(left, Number(actorItem?.fetchAmount() || 0), Math.max(0, Number(storeItem.count)));
                if (quote.linePrice !== unitPrice) sellQty = 0;
                if (!sellQty) {
                    if (!adQty) throw new Error('Store price changed.');
                    const result = staticResult();
                    await runPostCommitCallback('afterTrade', options.afterTrade, result, storeItem);
                    return result;
                }
                unitPrice = quote.linePrice;
                if (!Number.isSafeInteger(unitPrice) || unitPrice <= 0) {
                    throw new Error('Invalid store price.');
                }
            }

            const totalEarn = unitPrice * sellQty;
            if (!Number.isSafeInteger(totalEarn) || totalEarn <= 0) {
                throw new Error('Invalid trade total.');
            }
            const budgetBacked = store.budgetBacked === true;
            if (budgetBacked && buyerActor && sameActor(actor, buyerActor)) {
                throw new Error('Cannot trade with yourself.');
            }
            const buyerAdena = buyerActor ? Number(fetchAdena(buyerActor)?.fetchAmount() || 0) : 0;
            if (budgetBacked && (!buyerActor || !Number.isSafeInteger(buyerAdena) || buyerAdena < totalEarn)) {
                throw new Error("Buyer does not have enough Adena.");
            }
            assertCanGiveAdena(actor, totalEarn);
            if (budgetBacked) {
                await assertCanGiveItem(buyerActor, selfId, sellQty);
            }

            if (store.repricing === true) {
                throw new Error("Store listing changed.");
            }
            const originalIndex = store.items.indexOf(storeItem);
            const originalCount = Number(storeItem.count);
            if (originalIndex < 0 || !Number.isSafeInteger(originalCount) || originalCount < sellQty) {
                throw new Error("Item is not wanted.");
            }
            const soldEnchant = Math.max(0, Number(actorItem?.fetchEnchantLevel?.() || 0));
            const soldMetadata = soldEnchant > 0 ? { enchant: soldEnchant } : {};
            storeItem.count = originalCount - sellQty;
            if (storeItem.count <= 0) store.items = store.items.filter((item) => item !== storeItem);
            let sellerItemTaken = false;
            let buyerAdenaDeducted = false;
            let buyerItemGiven = false;
            let buyerGrants = [];
            try {
                await takeItem(actor, selfId, sellQty, actorItem);
                sellerItemTaken = true;
                if (budgetBacked) {
                    await deductAdena(buyerActor, totalEarn);
                    buyerAdenaDeducted = true;
                    buyerGrants = await giveItem(buyerActor, selfId, sellQty, soldMetadata);
                    buyerItemGiven = true;
                }
                await giveAdena(actor, totalEarn);
            } catch (error) {
                storeItem.count = originalCount;
                if (!store.items.includes(storeItem)) {
                    store.items.splice(Math.max(0, Math.min(originalIndex, store.items.length)), 0, storeItem);
                }
                let rollbackError = null;
                const recordRollbackError = (err) => {
                    if (!rollbackError) rollbackError = err;
                };
                // Take back the copies just given (their rows, even ones the backpack did not
                // take), never another copy the buyer holds or wears.
                if (buyerItemGiven) {
                    try { await undoGrants(buyerActor, selfId, buyerGrants); } catch (err) { recordRollbackError(err); }
                }
                if (buyerAdenaDeducted) {
                    try { await giveAdena(buyerActor, totalEarn); } catch (err) { recordRollbackError(err); }
                }
                if (sellerItemTaken) {
                    try { await giveItem(actor, selfId, sellQty, soldMetadata); } catch (err) { recordRollbackError(err); }
                }
                if (rollbackError && error && typeof error === 'object') {
                    error.rollbackError = rollbackError;
                }
                throw error;
            }

            const result = staticBuyer ? staticResult(sellQty, totalEarn)
                : { qty: sellQty, totalAdena: totalEarn, name: itemName(selfId), budgetBacked };
            await runPostCommitCallback('afterTrade', options.afterTrade, result, storeItem);
            return result;
        } finally {
            store.activePurchases = Math.max(0, Number(store.activePurchases || 0) - 1);
        }
    });
}

async function sellInventoryToStore(actor, store, options = {}) {
    const preview = previewSaleToStore(actor, store, options);
    const sold = [];

    for (const line of preview.lines) {
        const result = await sellToStore(actor, store, line.selfId, line.qty,
            { ...options, objectId: line.objectId, expectedUnitPrice: line.price });
        sold.push(result);
    }

    return {
        itemsSold: sold.reduce((acc, line) => acc + line.qty, 0),
        totalAdena: sold.reduce((acc, line) => acc + line.totalAdena, 0),
        sold
    };
}

function findBestBuyerForActor(actor, merchantSessions, options = {}) {
    const town = options.town || null;
    const maxTownDistance = options.maxTownDistance ?? 6500;
    const actorLoc = storeLoc(actor);

    let best = null;
    merchantSessions.forEach((session) => {
        const merchant = session.actor;
        if (!merchant) return;
        if (!String(session.accountId || '').startsWith('bot_') || session.plan !== 'merchant') return;

        const store = merchant.fetchPrivateStore && merchant.fetchPrivateStore();
        if (!store || store.storeType !== 3 || !store.items.length) return;

        const merchantLoc = storeLoc(merchant);
        if (town && distance2d(merchantLoc, { locX: town.x, locY: town.y, locZ: town.z }) > maxTownDistance) {
            return;
        }

        const preview = previewSaleToStore(actor, store, options);
        if (preview.totalAdena <= 0) return;

        const distance = distance2d(actorLoc, merchantLoc);
        const score = preview.totalAdena - Math.floor(distance / 10);
        if (!best || score > best.score) {
            best = { session, actor: merchant, store, preview, distance, score };
        }
    });

    return best;
}

module.exports = {
    nativeStoreItems,
    buyFromStore,
    buyItemsFromPlayerStore,
    findAfkBuyerForActor,
    findBestBuyerForActor,
    itemBasePrice,
    isSellableInventoryItem,
    itemName,
    normalizeStoreItems,
    previewSaleToStore,
    ratedPrice,
    refreshStorePrices,
    sellableActorItems,
    sellInventoryToStore,
    sellToStore,
    sellableCopy,
    storeItemPrice,
    storeSaleQuote
};
