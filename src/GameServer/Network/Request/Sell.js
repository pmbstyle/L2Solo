const ReceivePacket = invoke('Packet/Receive');
const ServerResponse = invoke('GameServer/Network/Response');
const TradeService   = invoke('GameServer/Bot/TradeService');
const BotSocialMemory = invoke('GameServer/Bot/AI/BotSocialMemory');
const MarketTelemetry = invoke('GameServer/Bot/Economy/MarketTelemetry');
const NpcSellRules = invoke('GameServer/Items/NpcSellRules');
const commitNpcSale = require('../../Inventory/CommitNpcSale');
const Mutations = require('../../Inventory/InventoryMutationQueue');
const InventoryLimits = require('../../Inventory/InventoryLimits');
const MerchantGuard = require('../../World/Generics/NpcMerchantGuard');
const NpcObjectIndex = require('../../World/NpcObjectIndex');

// Invalid or stale client requests are normal refusals; persistence failures
// still need an error in the server log.
class NpcSaleRejected extends Error {}

function canUseNpcSellShop(session, actor, shop) {
    if (MerchantGuard.hasBlockedShopState(session, actor)) return false;
    if (session.activeNpcSellShop !== shop) return false;
    if (shop.talk && session.activeNpcTalk !== shop.talk) return false;
    const talk = shop.talk || session.activeNpcTalk;
    const world = invoke('GameServer/World/World');
    const enforceWorldNpc = Boolean(
        talk?.objectId
        || NpcObjectIndex.isIndexed(world)
        || (world.npc?.spawns?.length || 0) > 0
    );
    if (enforceWorldNpc && !MerchantGuard.isNearbyNpcTalk(session, actor, talk, { requireMerchant: true })) {
        return false;
    }
    return true;
}

function merchantSellRows(actor, store) {
    TradeService.refreshStorePrices(store, actor);
    const nativeItems = TradeService.nativeStoreItems(store);
    return actor.backpack.fetchItems()
        .filter(TradeService.isSellableInventoryItem)
        .map((item) => {
            const wanted = nativeItems.find((storeItem) => storeItem.selfId === item.fetchSelfId() && storeItem.count > 0);
            if (!wanted) return null;

            const quote = TradeService.storeSaleQuote(store, wanted, actor, item);
            return {
                item,
                amount: Math.min(item.fetchAmount(), quote.count),
                price: quote.price
            };
        })
        .filter((row) => row && row.amount > 0);
}

function sell(session, buffer) {
    const count = buffer.length >= 9 ? buffer.readInt32LE(5) : -1;
    if (count < 1 || count > InventoryLimits.MAX_CAPACITY || buffer.length !== 9 + count * 12) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return;
    }
    const packet = new ReceivePacket(buffer);

    packet
        .readD()  // List Id
        .readD(); // Count

    const list = [];

    for (let i = 0; i < count; i++) {
        packet
            .readD()
            .readD()
            .readD();

        list.push({
            objectId: packet.data[2 + (i * 3)],
            selfId: packet.data[3 + (i * 3)],
            amount: packet.data[4 + (i * 3)]
        });
    }

    return consumeMerchant(session, list);
}

async function consumeMerchant(session, list, { native = false } = {}) {
    const actor = session?.actor;
    const trade = session?.activeMerchantTrade;
    const store = trade && trade.store;
    const isLiveActor = () => Boolean(actor && session?.actor === actor && !session?.characterLeaving && !session?.socket?.destroyed);

    // A shop on the board trades only through the board (PrivateStoreSell):
    // its window's store is a projection of the record.
    if (store?.afkTrade === true) {
        if (isLiveActor()) session.dataSendToMe(ServerResponse.actionFailed());
        return;
    }
    if (!store || store.storeType !== 3) {
        return sellToNpcShop(session, list);
    }
    if (MerchantGuard.hasBlockedShopState(session, actor)) {
        if (isLiveActor()) session.dataSendToMe(ServerResponse.actionFailed());
        return;
    }

    const sold = [];
    let socialRecorded = false;
    // One social event for the lines that completed, whether the list ended
    // whole or a later line failed; never one event per line.
    const recordSold = () => {
        if (socialRecorded || sold.length === 0) return;
        socialRecorded = true;
        const detail = sold.map((item) => `${item.qty} ${item.name}`).join(', ');
        BotSocialMemory.recordTradeCompleted(session, trade.merchant, `sold ${detail}`);
    };
    try {
        TradeService.refreshStorePrices(store, actor);
        const nativeItems = TradeService.nativeStoreItems(store);
        const objectIds = new Set();
        const requested = list.map((line) => {
            const item = line.objectId ? TradeService.sellableCopy(actor, line.selfId, line.objectId) : null;
            const wanted = nativeItems.find((storeItem) => storeItem.selfId === line.selfId && storeItem.count > 0);
            const amount = Number(line.amount);
            const quote = item && wanted ? TradeService.storeSaleQuote(store, wanted, actor, item) : null;
            const saved = trade.saleQuotes?.get(item?.fetchId());
            const expectedUnitPrice = line.price ?? saved?.price ?? trade.prices?.[line.selfId] ?? quote?.price;
            const matchesPrice = Number(expectedUnitPrice) === Number(quote?.price);
            if (!item || !wanted ||
                !Number.isSafeInteger(amount) || amount < 1 || amount > item.fetchAmount() || amount > quote.count || !matchesPrice ||
                (saved && (saved.selfId !== line.selfId || amount > saved.amount || Number(expectedUnitPrice) !== saved.price)) ||
                objectIds.has(item.fetchId())) return null;
            objectIds.add(item.fetchId());
            return { item, amount, expectedUnitPrice };
        });
        if (requested.length !== list.length || requested.some((line) => line === null)) {
            if (isLiveActor()) session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }

        for (const line of requested) {
            if (MerchantGuard.hasBlockedShopState(session, actor) || session.activeMerchantTrade !== trade) {
                throw new Error('merchant_sell_state_changed');
            }
            const result = await TradeService.sellToStore(actor, store, line.item.fetchSelfId(), line.amount, {
                objectId: line.item.fetchId(),
                buyerActor: trade.merchant,
                expectedUnitPrice: line.expectedUnitPrice
            });
            sold.push(result);
            const recordedQty = result.npcQty ?? result.qty;
            if (recordedQty > 0) MarketTelemetry.recordTrade({
                channel: 'wtb',
                sourceType: 'private_buy_store_player_sale',
                selfId: line.item.fetchSelfId(),
                itemName: result.name,
                quantity: recordedQty,
                unitPrice: (result.npcAdena ?? result.totalAdena) / recordedQty,
                town: store.town || trade.merchant?.session?.coldMarketState?.currentRegion,
                sellerCharacterId: actor.fetchId(),
                sellerName: actor.fetchName(),
                buyerCharacterId: trade.merchant?.fetchId?.(),
                buyerName: trade.merchant?.fetchName?.()
            });
        }

        recordSold();

        if (!isLiveActor()) return;
        session.dataSendToMe(ServerResponse.userInfo(actor));
        session.dataSendToMe(ServerResponse.itemsList(actor.backpack.fetchItems()));
        const soldOut = !store.items.some((item) => Number(item.count || 0) > 0);
        if (soldOut) {
            invoke('GameServer/Bot/Economy/ColdMarketBuyStoreService').closeSoldOutStore(trade.merchant, store);
            session.activeMerchantTrade = null;
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }
        const rows = merchantSellRows(actor, store);
        trade.prices = Object.fromEntries(TradeService.nativeStoreItems(store).map(line => [Number(line.selfId), Number(line.price)]));
        trade.saleQuotes = new Map(rows.map(row => [row.item.fetchId(),
            { selfId: row.item.fetchSelfId(), price: row.price, amount: row.amount }]));
        if (native) {
            session.dataSendToMe(ServerResponse.privateStoreListBuy(
                trade.merchant,
                rows,
                actor.backpack.fetchTotalAdena()
            ));
        } else {
            session.dataSendToMe(ServerResponse.sellList(rows, actor.backpack.fetchTotalAdena()));
        }
    } catch (err) {
        utils.infoWarn('Sell', 'merchant sell error: %s', err.message || err);
        if (isLiveActor()) session.dataSendToMe(ServerResponse.actionFailed());
        recordSold();
    }
}

function sellToNpcShop(session, list) {
    const actor = session.actor;
    const backpack = actor?.backpack;
    const shop = session.activeNpcSellShop;
    if (!shop || !backpack || !canUseNpcSellShop(session, actor, shop)) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return;
    }

    return Mutations.run(backpack, async () => {
        try {
            if (!canUseNpcSellShop(session, actor, shop)) throw new NpcSaleRejected('NPC sale window changed');
            const seen = new Set();
            if (!Array.isArray(list) || !list.length || list.length > InventoryLimits.MAX_CAPACITY) throw new NpcSaleRejected('invalid NPC sale');
            const requested = list.map(line => {
                const item = backpack.fetchItems().find(ob => ob.fetchId() === line.objectId);
                const offered = shop.items.get(line.objectId);
                const amount = Number(line.amount);
                if (!NpcSellRules.canSell(item) || !offered || seen.has(line.objectId)
                    || item.fetchSelfId() !== line.selfId || item.fetchSelfId() !== offered.selfId
                    || !Number.isSafeInteger(amount) || amount < 1 || amount > item.fetchAmount()
                    || !Number.isSafeInteger(offered.price) || offered.price < 0) throw new NpcSaleRejected('NPC sale item changed');
                seen.add(line.objectId);
                return { objectId: line.objectId, selfId: line.selfId, amount, price: offered.price,
                    expectedAmount: item.fetchAmount(), item };
            });
            const validate = () => {
                if (!canUseNpcSellShop(session, actor, shop)) throw new NpcSaleRejected('NPC sale window changed');
                for (const line of requested) {
                    if (!backpack.fetchItems().includes(line.item) || !NpcSellRules.canSell(line.item)
                        || line.item.fetchAmount() !== line.expectedAmount
                        || shop.items.get(line.objectId)?.price !== line.price) throw new NpcSaleRejected('NPC sale item changed');
                }
            };
            await commitNpcSale(actor, requested, validate);
        } catch (err) {
            if (!(err instanceof NpcSaleRejected)) utils.infoWarn('Sell', 'NPC shop sell error: %s', err.message || err);
            if (session.actor === actor) session.dataSendToMe(ServerResponse.actionFailed());
        }

        if (!canUseNpcSellShop(session, actor, shop)) return;
        const rows = NpcSellRules.rows(actor);
        shop.items = new Map(rows.map(row => [row.item.fetchId(), {
            selfId: row.item.fetchSelfId(), price: row.price
        }]));
        session.dataSendToMe(ServerResponse.userInfo(actor));
        session.dataSendToMe(ServerResponse.itemsList(backpack.fetchItems()));
        session.dataSendToMe(ServerResponse.sellList(rows, backpack.fetchTotalAdena()));
    });
}

module.exports = sell;
module.exports.consumeMerchant = consumeMerchant;
module.exports.merchantSellRows = merchantSellRows;
