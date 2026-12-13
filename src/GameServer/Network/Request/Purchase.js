const World         = invoke('GameServer/World/World');
const ReceivePacket = invoke('Packet/Receive');
const ServerResponse = invoke('GameServer/Network/Response');
const TradeService   = invoke('GameServer/Bot/TradeService');
const BotSocialMemory = invoke('GameServer/Bot/AI/BotSocialMemory');
const BotManager     = invoke('GameServer/Bot/BotManager');
const MarketTelemetry = invoke('GameServer/Bot/Economy/MarketTelemetry');
const WireD = invoke('Packet/WireD');
const merchantPurchaseItems = invoke('GameServer/Network/MerchantPurchaseItems');
const InventoryLimits = require('../../Inventory/InventoryLimits');
const MerchantGuard = require('../../World/Generics/NpcMerchantGuard');
const NpcObjectIndex = require('../../World/NpcObjectIndex');

const MAX_INT32 = 0x7fffffff;

function canUseNpcShop(session, actor, shop) {
    if (MerchantGuard.hasBlockedShopState(session, actor)) return false;
    if (session.activeNpcShop !== shop) return false;
    if (shop.talk && session.activeNpcTalk !== shop.talk) return false;
    const talk = shop.talk || session.activeNpcTalk;
    const enforceWorldNpc = Boolean(
        talk?.objectId
        || NpcObjectIndex.isIndexed(World)
        || (World.npc?.spawns?.length || 0) > 0
    );
    if (enforceWorldNpc && !MerchantGuard.isNearbyNpcTalk(session, actor, talk, { requireMerchant: true })) {
        return false;
    }
    return true;
}

function purchase(session, buffer) {
    if (!Buffer.isBuffer(buffer) || buffer.length < 9) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return Promise.resolve();
    }
    const packet = new ReceivePacket(buffer);

    packet
        .readD()  // List Id
        .readD(); // Count

    const count = packet.data[1];
    if (!Number.isSafeInteger(count) || count < 1 || count > InventoryLimits.MAX_CAPACITY || buffer.length !== 9 + count * 8) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return Promise.resolve();
    }

    let list = [];

    for (let i = 0; i < count; i++) {
        packet
            .readD()
            .readD();

        list.push({ selfId: packet.data[2 + (i * 2)], amount: packet.data[3 + (i * 2)] });
    }

    // Server.js drops the connection when this Promise rejects; left
    // unreturned, the rejection would end the process.
    return consume(session, {
        listId: packet.data[0],
          list: list
    });
}

async function consume(session, data) {
    if (!session?.actor) {
        throw new Error('Purchase requires an active character.');
    }
    const trade = session.activeMerchantTrade;
    const store = trade && trade.store;
    const adminShop = session.activeAdminShop;

    // A board shop or native player sell store trades only through
    // PrivateStoreBuy (0x79), never through the NPC Purchase (0x1f) packet.
    if (store?.afkTrade === true || store?.nativePlayerStore === true || store?.kind === 'player') {
        session.dataSendToMe(ServerResponse.actionFailed());
        return;
    }

    // Every purchase line must ask for a whole number of items in 1..MAX_INT32.
    if (!Array.isArray(data.list) || data.list.length === 0
        || !data.list.every((item) => Number.isSafeInteger(item.amount) && item.amount >= 1 && item.amount <= MAX_INT32)) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return;
    }

    if (store && store.storeType === 1) {
        if (data.listId !== (trade.listId ?? 0)) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }
        const bought = [];
        let socialRecorded = false;
        // One social event for the lines that completed, whether the list ended
        // whole or a later line failed; never one event per line.
        const recordBought = () => {
            if (socialRecorded || bought.length === 0) return;
            socialRecorded = true;
            const detail = bought.map((item) => `${item.qty} ${item.name}`).join(', ');
            BotSocialMemory.recordTradeCompleted(session, trade.merchant, `bought ${detail}`);
        };
        try {
            if (store.repricing === true || Number(trade.revision || 1) !== Number(store.revision || 1)) {
                throw new Error("Store listing changed.");
            }
            const sellerSession = BotManager.sessions.find((candidate) => candidate.actor === trade.merchant);
            for (const item of data.list) {
                const quote = trade.prices?.[Number(item.selfId)];
                if (!WireD.isRepresentable(quote)) throw new Error('Store item has no native quote.');
                const result = await TradeService.buyFromStore(session.actor, store, item.selfId, item.amount, {
                    expectedRevision: trade.revision,
                    expectedUnitPrice: quote
                });
                bought.push(result);
                MarketTelemetry.recordTrade({
                    channel: 'wts',
                    sourceType: 'private_store_player_purchase',
                    selfId: item.selfId,
                    itemName: result.name,
                    quantity: result.qty,
                    unitPrice: result.qty ? result.totalAdena / result.qty : 0,
                    town: store.town || sellerSession?.coldMarketState?.currentRegion,
                    sellerCharacterId: trade.merchant?.fetchId?.(),
                    sellerName: trade.merchant?.fetchName?.(),
                    buyerCharacterId: session.actor.fetchId(),
                    buyerName: session.actor.fetchName()
                });
            }

            recordBought();

            session.dataSendToMe(ServerResponse.userInfo(session.actor));
            session.dataSendToMe(ServerResponse.itemsList(session.actor.backpack.fetchItems()));
            const soldOut = !store.items.some((item) => Number(item.count || 0) > 0);
            if (soldOut) {
                session.activeMerchantTrade = null;
                session.dataSendToMe(ServerResponse.actionFailed());
                return;
            }
            session.dataSendToMe(ServerResponse.purchaseList(
                merchantPurchaseItems(store, { refresh: true, actor: session.actor }),
                session.actor.backpack.fetchTotalAdena()
            ));
            trade.prices = Object.fromEntries(TradeService.nativeStoreItems(store).map(line => [Number(line.selfId), Number(line.price)]));
        } catch (err) {
            utils.infoWarn('Purchase', 'merchant purchase error: %s', err.message || err);
            if (store.repricing === true || Number(trade.revision || 1) !== Number(store.revision || 1) || /changed/i.test(String(err.message || err))) {
                session.activeMerchantTrade = null;
                session.viewedPrivateStoreSeller = null;
            }
            session.dataSendToMe(ServerResponse.actionFailed());
            recordBought();
        }
        return;
    }

    if (adminShop) {
        if (data.listId !== (adminShop.listId ?? 0)) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }
        const allowed = adminShop.itemIds instanceof Set
            && data.list.every((item) => adminShop.itemIds.has(item.selfId));
        if (!allowed) {
            session.activeAdminShop = null;
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }

        await World.purchaseItems(session, data.list, { free: true });
        return;
    }

    if (session.activeNpcShop) {
        const actor = session.actor;
        const shop = session.activeNpcShop;
        if (data.listId !== (shop.listId ?? 0)) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }
        if (shop.castleTax) {
            try {
                await require('../../Siege/CastleServices').purchaseTaxedShop(session, shop, data.list);
            } catch (error) {
                session.dataSendToMe(ServerResponse.speak(session.actor, { kind: 0, text: error.message }));
                session.dataSendToMe(ServerResponse.actionFailed());
            }
            return;
        }
        if (!canUseNpcShop(session, actor, shop)) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }
        if (require('../../Siege/CastleServices').shopTaxes(session, [])) {
            session.dataSendToMe(ServerResponse.speak(actor, { kind: 0, text: 'The shop quote has changed. Reopen the buy list.' }));
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }
        const allowed = shop.itemIds instanceof Set
            && shop.prices instanceof Map
            && data.list.every((item) => shop.itemIds.has(item.selfId) && shop.prices.has(item.selfId));
        if (!allowed) {
            session.activeNpcShop = null;
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }

        await World.purchaseItems(session, data.list, {
            prices: shop.prices,
            validate: () => canUseNpcShop(session, actor, shop)
        });
        return;
    }

    session.dataSendToMe(ServerResponse.actionFailed());
}

module.exports = purchase;
