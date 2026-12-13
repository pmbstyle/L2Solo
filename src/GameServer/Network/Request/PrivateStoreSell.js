const ReceivePacket = invoke('Packet/Receive');
const ServerResponse = invoke('GameServer/Network/Response');
const Sell = invoke('GameServer/Network/Request/Sell');
const BeginnerShots = require('../../Items/C4BeginnerShots');
const { ITEM: { seal: CLAN_AMBITION_SEAL } } = require('../../Clan/ClanAmbitionRules');

function isRestrictedSellItem(item) {
    if (!item) return true;
    const selfId = Number(item.fetchSelfId?.() || 0);
    if (!Number.isSafeInteger(selfId) || selfId < 1 || selfId === 57) return true;
    if (item.fetchEquipped?.() || item.fetchPetLocked?.()) return true;
    if (selfId === CLAN_AMBITION_SEAL) return true;
    if (require('../../Siege/CastleServices').isRegalia(selfId)) return true;
    if (BeginnerShots.isRestricted(selfId)) return true;
    if (item.fetchKind?.() === 'Other.Quest' || Number(item.fetchClass2?.()) === 3) return true;
    return false;
}

// C4 RequestPrivateStoreSell (0x96): a player sells inventory to a seated
// private buyer. Its row format is not the generic NPC Sell request format.
function privateStoreSell(session, buffer) {
    const actor = session?.actor || null;
    const sendActionFailed = () => {
        if (!session?.socket?.destroyed && !session?.characterLeaving && !session?.characterHall
            && (!actor || session.actor === actor)) {
            session?.dataSendToMe?.(ServerResponse.actionFailed());
        }
    };
    const isCurrentActor = () => Boolean(
        actor
        && actor.backpack
        && session.actor === actor
        && !session.characterLeaving
        && !session.characterHall
        && !session.socket?.destroyed
        && !actor.isDead?.()
        && !actor.state?.fetchDead?.()
        && Number(actor.fetchPrivateStoreType?.() || 0) === 0
        && !session.activeTrade
        && !session.trade
        && !session.botTrade
        && !session.activeEnchantItem
    );
    if (!Buffer.isBuffer(buffer) || buffer.length < 9 || !isCurrentActor()) {
        sendActionFailed();
        return Promise.resolve();
    }
    const packet = new ReceivePacket(buffer);
    packet.readD().readD();
    const merchantId = Number(packet.data[0]);
    const count = Number(packet.data[1]);
    const trade = session.activeMerchantTrade;
    const store = trade?.store;

    if (!Number.isSafeInteger(count) || count < 1 || count > 100 ||
        buffer.length < 9 + (count * 20) ||
        !trade || Number(trade.merchant?.fetchId?.()) !== merchantId || store?.storeType !== 3) {
        sendActionFailed();
        return Promise.resolve();
    }

    const list = [];
    const seenObjectIds = new Set();
    for (let i = 0; i < count; i++) {
        packet.readD().readD().readH().readH().readD().readD();
        const objectId = Number(packet.data[2 + (i * 6)]);
        const selfId = Number(packet.data[3 + (i * 6)]);
        const amount = Number(packet.data[6 + (i * 6)]);
        const price = Number(packet.data[7 + (i * 6)]);
        if (!Number.isSafeInteger(objectId) || objectId < 1 || seenObjectIds.has(objectId)
            || !Number.isSafeInteger(selfId) || selfId < 1
            || !Number.isSafeInteger(amount) || amount < 1
            || !Number.isSafeInteger(price) || price < 0) {
            sendActionFailed();
            return Promise.resolve();
        }
        seenObjectIds.add(objectId);
        list.push({ objectId, selfId, amount, price });
    }

    if (store.afkTrade === true) {
        const AfkTradeService = invoke('GameServer/AfkTrade/AfkTradeService');
        const findLiveStore = () => {
            const projection = AfkTradeService.findProjection(merchantId)
                || AfkTradeService.findProjection(trade.merchant.fetchId());
            return projection?.actor?.fetchPrivateStore?.() || null;
        };
        const validateCurrentActor = () => {
            if (!isCurrentActor()) throw new Error('session_actor_changed');
        };
        return list.reduce((pending, row) => pending.then(async () => {
            validateCurrentActor();
            const activeStore = findLiveStore();
            if (!activeStore || activeStore.afkTrade !== true || Number(activeStore.storeType) !== 3) {
                throw new Error('afk_trade_demand_changed');
            }
            const line = (activeStore.items || []).find((entry) => Number(entry.selfId) === row.selfId && Number(entry.count) > 0);
            const inventoryItem = actor.backpack.fetchItemRaw(row.objectId);
            if (!line || isRestrictedSellItem(inventoryItem) || inventoryItem.fetchSelfId() !== row.selfId
                || !Number.isSafeInteger(row.amount) || row.amount < 1 || row.amount > inventoryItem.fetchAmount()
                || row.amount > Number(line.count) || Number(row.price) !== Number(line.price)) {
                throw new Error('afk_trade_demand_changed');
            }
            const validateRow = () => {
                validateCurrentActor();
                const currentItem = actor.backpack.fetchItemRaw(row.objectId);
                if (isRestrictedSellItem(currentItem)
                    || Number(currentItem.fetchSelfId?.()) !== row.selfId
                    || Number(currentItem.fetchAmount?.()) < row.amount) {
                    throw new Error('afk_trade_demand_changed');
                }
            };
            await AfkTradeService.sellToShop(
                actor.fetchId(),
                activeStore,
                row.selfId,
                row.amount,
                { objectId: row.objectId, expectedPrice: row.price, validate: validateRow }
            );
        }), Promise.resolve()).catch((error) => {
            utils.infoWarn('AfkTrade', 'private-store sale failed: %s', error.message);
            sendActionFailed();
        });
    }

    return Sell.consumeMerchant(session, list, { native: true });
}

module.exports = privateStoreSell;
