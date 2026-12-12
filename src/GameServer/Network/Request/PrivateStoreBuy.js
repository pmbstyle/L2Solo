const ReceivePacket = invoke('Packet/Receive');
const ServerResponse = invoke('GameServer/Network/Response');
const PrivateStoreLimits = invoke('GameServer/PrivateStoreLimits');
const PrivateStoreTrade = invoke('GameServer/PrivateStoreTrade');
const TradeService = invoke('GameServer/Bot/TradeService');
const World = invoke('GameServer/World/World');

function parseSafeInt(value) {
    if (typeof value === 'number') return Number.isSafeInteger(value) ? value : null;
    if (typeof value === 'string' && value.trim() !== '') {
        const numeric = Number(value);
        return Number.isSafeInteger(numeric) ? numeric : null;
    }
    return null;
}

function isValidLineMatch(row, line, packageSale) {
    if (!line) return false;
    const lineCount = parseSafeInt(line.count);
    const linePrice = parseSafeInt(line.price);
    if (lineCount === null || lineCount < 1
        || linePrice === null || linePrice < 0
        || row.amount > lineCount
        || (packageSale && row.amount !== lineCount)
        || row.price !== linePrice) {
        return false;
    }
    return Number.isSafeInteger(row.amount * row.price);
}

function indexStoreLines(store, { afkTrade = true } = {}) {
    if (!store || parseSafeInt(store.storeType) !== 1) return null;
    if (afkTrade ? store.afkTrade !== true : (store.afkTrade === true || store.kind !== 'player')) return null;
    const items = Array.isArray(store.items) ? store.items : [];
    if (items.length === 0) return null;
    const byObjectId = new Map();
    for (const entry of items) {
        const objectId = parseSafeInt(entry?.objectId);
        if (objectId === null || objectId < 1 || byObjectId.has(objectId)) return null;
        byObjectId.set(objectId, entry);
    }
    return byObjectId;
}

// C4 RequestPrivateStoreBuy (0x79): buy one or more rows from a player sale
// store (either an AFK-trade board shop or a live seated player store).
// The object id belongs to the seller's advertised inventory lot.
function privateStoreBuy(session, buffer) {
    const actor = session?.actor || null;
    const sendActionFailed = () => {
        if (!session?.socket?.destroyed && !session?.characterLeaving && !session?.characterHall
            && (!actor || session.actor === actor)) {
            session?.dataSendToMe?.(ServerResponse.actionFailed());
        }
    };
    const isCurrentActor = () => Boolean(
        actor
        && session.actor === actor
        && !session.characterLeaving
        && !session.characterHall
        && !session.socket?.destroyed
        && !actor.isDead?.()
    );
    if (!Buffer.isBuffer(buffer) || buffer.length < 9) {
        sendActionFailed();
        return Promise.resolve();
    }
    const packet = new ReceivePacket(buffer);
    packet.readD().readD();
    const merchantId = Number(packet.data[0]);
    const count = Number(packet.data[1]);
    const buyerId = parseSafeInt(actor?.fetchId?.());
    const trade = session.activeMerchantTrade;
    const store = trade?.store;
    const isAfkTrade = store?.afkTrade === true;
    const isLivePlayerStore = !isAfkTrade && store?.kind === 'player';
    if (!Number.isSafeInteger(count) || count < 1 || count > PrivateStoreLimits.MAX_SELL_LIMIT
        || buffer.length < 9 + count * 12
        || buyerId === null || buyerId < 1 || !isCurrentActor()
        || !trade || parseSafeInt(trade.merchant?.fetchId?.()) !== merchantId
        || parseSafeInt(store?.storeType) !== 1 || (!isAfkTrade && !isLivePlayerStore)) {
        sendActionFailed();
        return Promise.resolve();
    }

    const rows = [];
    for (let index = 0; index < count; index += 1) {
        packet.readD().readD().readD();
        rows.push({
            objectId: Number(packet.data[2 + index * 3]),
            amount: Number(packet.data[3 + index * 3]),
            price: Number(packet.data[4 + index * 3])
        });
    }

    let initialStore = store;
    let findLiveStore = null;
    let hadLiveProjection = false;
    let sellerSession = null;

    if (isAfkTrade) {
        const AfkTradeService = invoke('GameServer/AfkTrade/AfkTradeService');
        findLiveStore = () => {
            const projection = AfkTradeService.findProjection(merchantId)
                || AfkTradeService.findProjection(trade.merchant.fetchId());
            return projection?.actor?.fetchPrivateStore?.() || null;
        };
        const liveInitialStore = findLiveStore();
        hadLiveProjection = liveInitialStore !== null;
        initialStore = liveInitialStore || store;
    } else {
        if (merchantId === buyerId || parseSafeInt(store.ownerId) !== merchantId) {
            sendActionFailed();
            return Promise.resolve();
        }
        const sessions = World.user?.sessions || [];
        sellerSession = sessions.find((candidate) => (
            candidate?.actor === trade.merchant
            && parseSafeInt(candidate.actor?.fetchId?.()) === merchantId
        )) || null;
        const seller = sellerSession?.actor;
        if (!seller || !sessions.includes(session)
            || sellerSession.characterLeaving || sellerSession.characterHall || sellerSession.socket?.destroyed
            || seller.fetchIsOnline?.() === false || actor.fetchIsOnline?.() === false
            || Number(actor.fetchPrivateStoreType?.() || 0) !== 0
            || seller.isDead?.() || !PrivateStoreTrade.inRange(actor, seller)
            || parseSafeInt(seller.fetchPrivateStoreType?.()) !== 1
            || seller.fetchPrivateStore?.() !== store
            || (trade.revision !== undefined && store.revision !== undefined
                && Number(trade.revision) !== Number(store.revision))) {
            sendActionFailed();
            return Promise.resolve();
        }
        initialStore = seller.fetchPrivateStore();
    }

    const initialLines = indexStoreLines(initialStore, { afkTrade: isAfkTrade });
    const packageSale = store.packageSale === true || initialStore?.packageSale === true || trade.packageSale === true;
    const tradeModeChanged = trade.packageSale !== undefined && Boolean(trade.packageSale) !== Boolean(initialStore?.packageSale);
    if (!initialLines || tradeModeChanged || (packageSale && initialStore?.packageSale !== true)) {
        sendActionFailed();
        return Promise.resolve();
    }

    const seenObjectIds = new Set();
    let totalCost = 0;
    const matchedRows = [];
    const validRows = rows.every((row) => {
        if (!Number.isSafeInteger(row.objectId) || row.objectId < 1
            || !Number.isSafeInteger(row.amount) || row.amount < 1
            || !Number.isSafeInteger(row.price) || row.price < 0
            || seenObjectIds.has(row.objectId)) {
            return false;
        }
        seenObjectIds.add(row.objectId);
        const line = initialLines.get(row.objectId);
        const lineEnchant = parseSafeInt(line?.enchant ?? 0);
        if (!isValidLineMatch(row, line, packageSale) || lineEnchant === null || lineEnchant < 0) return false;
        const rowCost = row.amount * row.price;
        if (!Number.isSafeInteger(totalCost + rowCost)) return false;
        totalCost += rowCost;
        matchedRows.push({
            objectId: row.objectId,
            selfId: parseSafeInt(line.selfId),
            amount: row.amount,
            price: row.price,
            expectedEnchant: lineEnchant
        });
        return true;
    });
    if (!validRows || (packageSale && seenObjectIds.size !== initialLines.size)) {
        sendActionFailed();
        return Promise.resolve();
    }

    if (typeof actor.backpack?.fetchTotalAdena === 'function') {
        const buyerAdena = parseSafeInt(actor.backpack.fetchTotalAdena());
        if (buyerAdena === null || buyerAdena < 0 || totalCost > buyerAdena) {
            sendActionFailed();
            return Promise.resolve();
        }
    }

    const validateCurrentActor = () => {
        if (!isCurrentActor()) throw new Error('session_actor_changed');
    };

    if (!isAfkTrade) {
        if (matchedRows.some((row) => row.selfId === null || row.selfId < 1)) {
            sendActionFailed();
            return Promise.resolve();
        }
        return TradeService.buyItemsFromPlayerStore(session, sellerSession, initialStore, matchedRows, {
            packageSale,
            expectedRevision: trade.revision,
            validateBuyer: validateCurrentActor
        }).catch((error) => {
            utils.infoWarn('PrivateStore', 'live private-store purchase failed: %s', error.message);
            sendActionFailed();
        });
    }

    const AfkTradeService = invoke('GameServer/AfkTrade/AfkTradeService');
    const resolveActiveStore = () => {
        const liveStore = findLiveStore();
        return hadLiveProjection ? liveStore : (liveStore || store);
    };

    if (packageSale) {
        return Promise.resolve().then(async () => {
            validateCurrentActor();
            const activeStore = resolveActiveStore();
            const activeLines = indexStoreLines(activeStore, { afkTrade: true });
            if (!activeLines || Boolean(activeStore.packageSale) !== true || activeLines.size !== rows.length) {
                throw new Error('afk_trade_stock_changed');
            }
            const packageLines = rows.map((row) => {
                const line = activeLines.get(row.objectId);
                if (!isValidLineMatch(row, line, true)) throw new Error('afk_trade_stock_changed');
                return {
                    lineId: line.afkTradeLineId,
                    selfId: line.selfId,
                    amount: row.amount,
                    expectedPrice: row.price
                };
            });
            await AfkTradeService.buyPackageFromShop(
                buyerId,
                activeStore,
                packageLines,
                { validate: validateCurrentActor }
            );
        }).catch((error) => {
            utils.infoWarn('AfkTrade', 'private-store purchase failed: %s', error.message);
            sendActionFailed();
        });
    }

    return rows.reduce((pending, row) => pending.then(async () => {
        validateCurrentActor();
        const activeStore = resolveActiveStore();
        const activeLines = indexStoreLines(activeStore, { afkTrade: true });
        if (!activeLines || Boolean(activeStore.packageSale) !== packageSale) {
            throw new Error('afk_trade_stock_changed');
        }
        const line = activeLines.get(row.objectId);
        if (!isValidLineMatch(row, line, packageSale)) {
            throw new Error('afk_trade_stock_changed');
        }
        await AfkTradeService.buyFromShop(
            buyerId,
            activeStore,
            line.selfId,
            row.amount,
            { lineId: line.afkTradeLineId, expectedPrice: row.price, validate: validateCurrentActor }
        );
    }), Promise.resolve()).catch((error) => {
        utils.infoWarn('AfkTrade', 'private-store purchase failed: %s', error.message);
        sendActionFailed();
    });
}

module.exports = privateStoreBuy;
