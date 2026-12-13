'use strict';

const World = invoke('GameServer/World/World');
const Database = invoke('Database');
const ServerResponse = invoke('GameServer/Network/Response');
const Funding = require('./Bot/Economy/PurchaseFunding');
const BotLifeState = invoke('GameServer/Bot/Population/BotLifeState');
const EconomyContext = invoke('GameServer/Bot/Economy/EconomyContext');
const TownTransitPolicy = invoke('GameServer/Bot/AI/TownTransitPolicy');
const PrivateStore = invoke('GameServer/PrivateStore');
const PrivateStoreLimits = require('./PrivateStoreLimits');
const BeginnerShots = require('./Items/C4BeginnerShots');
const { ITEM: { seal: CLAN_AMBITION_SEAL } } = require('./Clan/ClanAmbitionRules');
const refreshPartyMemberships = require('./World/PartyMembershipPublication');

const INTERACTION_DISTANCE = 300;

function parseSafeInt(value) {
    if (typeof value === 'number') return Number.isSafeInteger(value) ? value : null;
    if (typeof value === 'string' && value.trim() !== '') {
        const numeric = Number(value);
        return Number.isSafeInteger(numeric) ? numeric : null;
    }
    return null;
}

function clearViewerWindows(seller) {
    for (const viewer of World.user?.sessions || []) {
        if (viewer?.activeMerchantTrade?.merchant !== seller) continue;
        viewer.activeMerchantTrade = null;
        if (viewer.viewedPrivateStoreSeller === seller) viewer.viewedPrivateStoreSeller = null;
    }
}

function inRange(buyer, seller) {
    return Math.hypot(buyer.fetchLocX?.() - seller.fetchLocX?.(),
        buyer.fetchLocY?.() - seller.fetchLocY?.(), buyer.fetchLocZ?.() - seller.fetchLocZ?.()) <= INTERACTION_DISTANCE;
}

function syncInventory(session, actor, rows, spent = 0, funding = {}) {
    if (session?.actor !== actor) return;
    const byId = new Map(rows.map(row => [Number(row.id), row]));
    for (const item of [...actor.backpack.fetchItems()]) {
        const row = byId.get(Number(item.fetchId()));
        if (!row) actor.backpack.items = actor.backpack.items.filter(other => other !== item);
        else { item.setAmount(row.amount); byId.delete(Number(row.id)); }
    }
    for (const row of byId.values()) actor.backpack.insertItem(row.id, row.selfId, row);
    actor.backpack.inventoryRevision = Number(actor.backpack.inventoryRevision || 0) + 1;
    if (session.coldLifeState) {
        session.coldLifeState = { ...session.coldLifeState,
            adena: rows.filter(row => Number(row.selfId) === 57).reduce((sum, row) => sum + Number(row.amount), 0),
            inventory: BotLifeState.inventorySummaryFromItems(rows), stats: { ...session.coldLifeState.stats,
                money: Funding.packetAfterPurchase(session.coldLifeState.stats?.money, spent, funding) } };
        refreshPartyMemberships([session], invoke);
        EconomyContext.forget(actor.fetchId());
    }
    session.dataSendToMe?.(ServerResponse.itemsList(actor.backpack.fetchItems()));
}

async function sell(seller, buyerSession, store, selfId, quantity, options = {}) {
    const buyer = buyerSession?.actor, sellerSession = seller.session;
    const line = store.items.find(item => Number(item.selfId) === Number(selfId));
    const source = seller.backpack.fetchItemRaw(Number(options.objectId));
    const amount = Number(quantity), price = Number(line?.price);
    if (!buyer || !line || !source || !Number.isSafeInteger(amount) || amount < 1
        || !Number.isSafeInteger(price) || price < 1) throw Error('private_store_unavailable');
    const validate = () => {
        // lazy: cycle TradeService loads PrivateStoreTrade at module top
        const available = invoke('GameServer/Bot/TradeService').sellableActorItems(seller, sellerSession?.coldLifeState)
            .find(item => item.fetchId() === source.fetchId());
        if (buyer === seller || buyerSession.actor !== buyer || sellerSession?.actor !== seller
            || !(World.user?.sessions || []).includes(buyerSession) || !(World.user?.sessions || []).includes(sellerSession)
            || buyer.fetchIsOnline?.() === false || seller.fetchIsOnline?.() === false || buyer.isDead?.() || seller.isDead?.()
            || !inRange(buyer, seller) || buyer.fetchPrivateStore?.() !== store || Number(buyer.fetchPrivateStoreType?.()) !== 3
            || Number(store.storeType) !== 3 || store.kind !== 'player' || !store.items.includes(line)
            || Number(line.price) !== price || options.expectedUnitPrice != null && Number(options.expectedUnitPrice) !== price
            || Number(line.count) < amount || !available || Number(available.fetchAmount()) < amount
            || Number(source.fetchSelfId()) !== Number(selfId) || source.fetchEquipped() || source.fetchPetLocked?.()
            || Number(source.fetchEnchantLevel?.() || 0) !== Number(line.enchant || 0)) throw Error('private_store_changed');
    };
    validate();
    const result = await Database.buyFromLivePrivateStore(buyer.fetchId(), {
        sellerId: seller.fetchId(), selfId, objectId: source.fetchId(), amount, price, validate, buyOrder: true,
        town: TownTransitPolicy.townAt(buyer)
    });
    line.count -= amount;
    if (line.count <= 0) store.items = store.items.filter(item => item !== line);
    for (const [session, actor, rows] of [[sellerSession, seller, result.sellerInventory], [buyerSession, buyer, result.buyerInventory]]) {
        try { syncInventory(session, actor, rows); }
        catch (error) { utils.infoWarn('PrivateStore', 'presentation after committed buy order: %s', error.message); }
    }
    try {
        buyerSession.dataSendToMe?.(ServerResponse.systemMessage.text(
            `Bought ${amount}x ${result.name} from ${seller.fetchName()} for ${result.totalAdena} Adena.`));
        if (!store.items.length && buyerSession.actor === buyer && buyer.fetchPrivateStore?.() === store)
            PrivateStore.quit(buyerSession, 3);
    } catch (error) { utils.infoWarn('PrivateStore', 'notification after committed buy order: %s', error.message); }
    return { qty: amount, totalAdena: result.totalAdena, name: result.name, budgetBacked: true };
}

// Called under TradeService's seller/owner queues. The listing and both actors
// are checked again inside the SQLite transaction, after pending writes drain.
async function buy(buyer, sellerSession, store, selfId, quantity, options = {}) {
    const seller = sellerSession?.actor;
    const buyerSession = buyer?.session;
    const line = store.items.find(item => Number(item.selfId) === Number(selfId)
        && (options.objectId == null || Number(item.objectId) === Number(options.objectId)));
    const objectId = Number(line?.objectId), price = Number(line?.price);
    const amount = Number(quantity);
    if (!seller || !line || require('./Siege/CastleServices').isRegalia(selfId)
        || !Number.isSafeInteger(objectId) || objectId < 1 || !Number.isSafeInteger(amount) || amount < 1
        || !Number.isSafeInteger(price) || price < 1) throw Error('private_store_unavailable');
    const validate = () => {
        if (buyer === seller || buyerSession?.actor !== buyer || sellerSession.actor !== seller
            || !(World.user?.sessions || []).includes(sellerSession)
            || !(World.user?.sessions || []).includes(buyerSession)
            || seller.fetchIsOnline?.() === false || buyer.fetchIsOnline?.() === false
            || buyer.isDead?.() || seller.isDead?.() || !inRange(buyer, seller)
            || seller.fetchPrivateStore?.() !== store || Number(seller.fetchPrivateStoreType?.()) !== 1
            || store.kind !== 'player' || Number(store.storeType) !== 1 || store.packageSale
            || !store.items.includes(line) || Number(line.count) < amount || Number(line.price) !== price
            || options.expectedUnitPrice !== undefined && price !== Number(options.expectedUnitPrice)) {
            throw Error('private_store_changed');
        }
        const item = seller.backpack.fetchItemRaw(objectId);
        if (!item || Number(item.fetchSelfId()) !== Number(selfId) || item.fetchEquipped()
            || item.fetchPetLocked?.() || Number(item.fetchAmount()) < amount) throw Error('private_store_stock_changed');
    };
    validate();
    const botBuyer = !buyerSession.playerAutopilot && (buyerSession.botSession === true || String(buyerSession.accountId || '').startsWith('bot_'));
    const funding = { ...options.funding, itemId: Number(selfId) };
    const result = await Database.buyFromLivePrivateStore(buyer.fetchId(), {
        sellerId: seller.fetchId(), objectId, selfId, amount, price, validate,
        funding, fundingPacket: botBuyer ? () => buyerSession.coldLifeState?.stats?.money : null,
        town: TownTransitPolicy.townAt(seller) || store.town || null
    });
    // Nothing below can turn a committed exchange into a failed/retryable buy.
    line.count -= amount;
    if (line.count <= 0) store.items = store.items.filter(item => item !== line);
    for (const [session, actor, rows] of [[sellerSession, seller, result.sellerInventory],
        [buyerSession, buyer, result.buyerInventory]]) {
        if (session.actor !== actor) continue;
        try {
            syncInventory(session, actor, rows, actor === buyer ? result.totalAdena : 0, funding);
            if (actor === seller) session.dataSendToMe?.(ServerResponse.systemMessage.text(
                `Sold ${amount}x ${result.name} to ${buyer.fetchName()} for ${result.totalAdena} Adena.`));
        } catch (error) {
            utils.infoWarn('PrivateStore', 'inventory presentation after committed sale: %s', error.message);
        }
    }
    if (!store.items.length && sellerSession.actor === seller && seller.fetchPrivateStore?.() === store) {
        try { PrivateStore.quit(sellerSession, 1); }
        catch (error) { utils.infoWarn('PrivateStore', 'closing filled shop: %s', error.message); }
        clearViewerWindows(seller);
    }
    return { qty: amount, totalAdena: result.totalAdena, name: result.name };
}

// Atomic player-to-player settlement for RequestPrivateStoreBuy (0x79).
// Handles multi-row baskets and all-or-nothing packageSale stores in one
// SQLite transaction under TradeService's buyer+seller queues.
async function buyItems(buyerSession, sellerSession, store, rows, options = {}) {
    const buyer = buyerSession?.actor;
    const seller = sellerSession?.actor;
    const packageSale = options.packageSale === true;
    const CastleServices = require('./Siege/CastleServices');
    if (!buyer || !seller || !store || !Array.isArray(rows)
        || rows.length < 1 || rows.length > PrivateStoreLimits.MAX_SELL_LIMIT) {
        throw Error('private_store_unavailable');
    }

    const seenObjectIds = new Set();
    const normalized = [];
    let grandTotal = 0;
    for (const entry of rows) {
        const objectId = parseSafeInt(entry?.objectId);
        const selfId = parseSafeInt(entry?.selfId);
        const amount = parseSafeInt(entry?.amount);
        const price = parseSafeInt(entry?.price ?? entry?.expectedUnitPrice);
        const storeLine = (Array.isArray(store.items) ? store.items : [])
            .find((line) => parseSafeInt(line?.objectId) === objectId);
        const expectedEnchant = parseSafeInt(entry?.expectedEnchant ?? storeLine?.enchant ?? 0);
        const template = Number.isSafeInteger(selfId)
            ? require('./Item/ItemTemplateIndex').find(invoke('GameServer/DataCache').items, selfId)
            : null;
        const isQuestItem = template?.template?.kind === 'Other.Quest' || Number(template?.template?.class2) === 3;
        if (objectId === null || objectId < 1 || seenObjectIds.has(objectId)
            || selfId === null || selfId < 1 || selfId === 57
            || selfId === CLAN_AMBITION_SEAL || CastleServices.isRegalia(selfId)
            || BeginnerShots.isRestricted(selfId)
            || isQuestItem
            || amount === null || amount < 1
            || price === null || price < 0
            || expectedEnchant === null || expectedEnchant < 0) {
            throw Error('private_store_unavailable');
        }
        const lineTotal = amount * price;
        if (!Number.isSafeInteger(lineTotal) || lineTotal < 0 || !Number.isSafeInteger(grandTotal + lineTotal)) {
            throw Error('private_store_unavailable');
        }
        seenObjectIds.add(objectId);
        grandTotal += lineTotal;
        normalized.push({ objectId, selfId, amount, price, expectedEnchant });
    }

    const validate = () => {
        options.validateBuyer?.();
        const sessions = World.user?.sessions || [];
        if (buyer === seller || buyerSession.actor !== buyer || sellerSession.actor !== seller
            || buyerSession.characterLeaving || buyerSession.characterHall || buyerSession.socket?.destroyed
            || sellerSession.characterLeaving || sellerSession.characterHall || sellerSession.socket?.destroyed
            || !sessions.includes(sellerSession) || !sessions.includes(buyerSession)
            || seller.fetchIsOnline?.() === false || buyer.fetchIsOnline?.() === false
            || Number(buyer.fetchPrivateStoreType?.() || 0) !== 0
            || buyer.isDead?.() || seller.isDead?.() || !inRange(buyer, seller)
            || seller.fetchPrivateStore?.() !== store || Number(seller.fetchPrivateStoreType?.()) !== 1
            || store.kind !== 'player' || store.afkTrade === true || Number(store.storeType) !== 1
            || Number(store.ownerId) !== Number(seller.fetchId())
            || Boolean(store.packageSale) !== packageSale
            || (options.expectedRevision !== undefined && store.revision !== undefined
                && Number(store.revision) !== Number(options.expectedRevision))) {
            throw Error('private_store_changed');
        }
        const storeItems = Array.isArray(store.items) ? store.items : [];
        const linesByObjectId = new Map();
        for (const entry of storeItems) {
            const id = parseSafeInt(entry?.objectId);
            if (id === null || id < 1 || linesByObjectId.has(id)) throw Error('private_store_changed');
            linesByObjectId.set(id, entry);
        }
        if (linesByObjectId.size === 0 || (packageSale && linesByObjectId.size !== normalized.length)) {
            throw Error('private_store_changed');
        }
        for (const row of normalized) {
            const line = linesByObjectId.get(row.objectId);
            const lineCount = parseSafeInt(line?.count);
            const linePrice = parseSafeInt(line?.price);
            const lineEnchant = parseSafeInt(line?.enchant ?? 0);
            if (!line || parseSafeInt(line.selfId) !== row.selfId
                || lineCount === null || lineCount < row.amount
                || (packageSale && lineCount !== row.amount)
                || linePrice === null || linePrice !== row.price
                || lineEnchant === null || lineEnchant !== row.expectedEnchant) {
                throw Error('private_store_changed');
            }
            const item = seller.backpack.fetchItemRaw(row.objectId);
            if (!item || Number(item.fetchSelfId()) !== row.selfId || item.fetchEquipped()
                || item.fetchPetLocked?.() || Number(item.fetchAmount()) < row.amount
                || Number(item.fetchEnchantLevel?.() || 0) !== lineEnchant) {
                throw Error('private_store_stock_changed');
            }
        }
    };

    validate();
    const result = await Database.buyItemsFromLivePrivateStore(buyer.fetchId(), {
        sellerId: seller.fetchId(),
        rows: normalized,
        packageSale,
        validate,
        maxLoad: () => buyer.fetchMaxLoad?.(),
        town: TownTransitPolicy.townAt(seller) || store.town || null
    });

    // Nothing below can turn a committed exchange into a failed/retryable buy.
    const consumed = new Map(normalized.map((row) => [row.objectId, row.amount]));
    for (const line of store.items) {
        const taken = consumed.get(Number(line.objectId));
        if (taken) line.count -= taken;
    }
    store.items = store.items.filter((line) => Number(line.count) > 0);

    for (const [session, actor, invRows] of [[sellerSession, seller, result.sellerInventory],
        [buyerSession, buyer, result.buyerInventory]]) {
        if (session.actor !== actor) continue;
        try {
            syncInventory(session, actor, invRows, actor === buyer ? result.totalAdena : 0);
            if (typeof actor.setLoad === 'function' && typeof actor.backpack?.fetchTotalLoad === 'function') {
                actor.setLoad(actor.backpack.fetchTotalLoad());
            }
        } catch (error) {
            utils.infoWarn('PrivateStore', 'inventory presentation after committed sale: %s', error.message);
        }
        try {
            if (typeof actor.fetchCollectivePAtk === 'function') {
                session.dataSendToMe?.(ServerResponse.userInfo(actor));
            }
        } catch (error) {
            utils.infoWarn('PrivateStore', 'userInfo presentation after committed sale: %s', error.message);
        }
        try {
            for (const line of result.lines) {
                session.dataSendToMe?.(ServerResponse.systemMessage.text(actor === seller
                    ? `Sold ${line.amount}x ${line.name} to ${buyer.fetchName()} for ${line.totalAdena} Adena.`
                    : `Bought ${line.amount}x ${line.name} from ${seller.fetchName()} for ${line.totalAdena} Adena.`));
            }
        } catch (error) {
            utils.infoWarn('PrivateStore', 'notification after committed sale: %s', error.message);
        }
    }

    const soldOut = !store.items.length;
    if (soldOut && sellerSession.actor === seller && seller.fetchPrivateStore?.() === store) {
        try { PrivateStore.quit(sellerSession, 1); }
        catch (error) { utils.infoWarn('PrivateStore', 'closing filled shop: %s', error.message); }
        clearViewerWindows(seller);
    }

    return { totalAdena: result.totalAdena, lines: result.lines, soldOut };
}

module.exports = { buy, buyItems, sell, inRange, syncInventory };
