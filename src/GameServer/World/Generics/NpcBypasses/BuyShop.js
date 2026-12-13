const ServerResponse = invoke('GameServer/Network/Response');
const Item           = invoke('GameServer/Item/Item');
const DataCache      = invoke('GameServer/DataCache');
const NpcShopBuyLists = invoke('GameServer/World/Generics/NpcShopBuyLists');

module.exports = function(session, parts) {
    session.activeMerchantTrade = null;
    session.activeAdminShop = null;
    session.activeNpcShop = null;
    session.activeNpcSellShop = null;

    let list = [];
    let entries = [];

    if (parts[1] === 'npc') {
        entries = NpcShopBuyLists.fetchForNpc(session.activeNpcTalk?.selfId);
    } else {
        entries = NpcShopBuyLists.fetchFallback(parts[1]);
    }

    if (!entries.length) {
        entries = NpcShopBuyLists.fetchFallback('grocer');
    }
    const services = require('../../../Siege/CastleServices');
    const castleTax = services.shopTaxes(session, entries);

    const prices = new Map();
    const itemIds = new Set();

    entries.forEach((entry) => {
        const price = entry.price + (castleTax ? services.taxQuote(castleTax.siege, entry.price) : 0);
        itemIds.add(entry.selfId);
        prices.set(entry.selfId, price);

        DataCache.fetchItemFromSelfId(entry.selfId, (item) => {
            // Retrieve item nextId generator from dynamic context
            const nextId = invoke('GameServer/World/Generics/NpcTalkResponse').items.nextId++;
            const row = utils.crushOb(item);
            row.amount = 0;
            row.price = price;
            list.push(new Item(nextId, row));
        });
    });

    const listId = ((Number(session.nextPurchaseListId) || 0) % 0x7fffffff) + 1;
    session.nextPurchaseListId = listId;

    session.activeNpcShop = {
        listId,
        npcSelfId: session.activeNpcTalk?.selfId,
        talk: session.activeNpcTalk || null,
        itemIds,
        prices,
        castleTax
    };

    session.dataSendToMe(
        ServerResponse.purchaseList(list, session.actor.backpack.fetchTotalAdena(), listId)
    );
    // BuyList is an interaction response too; release the client's action
    // state so it can move after the shop window is closed.
    session.dataSendToMe(ServerResponse.actionFailed());
};
