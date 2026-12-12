const ServerResponse = invoke('GameServer/Network/Response');
const DataCache      = invoke('GameServer/DataCache');
const Database       = invoke('Database');
const EnchantLimits  = invoke('GameServer/EnchantLimits');
const Mutations = require('../../Inventory/InventoryMutationQueue');

const MAX_INT32 = 0x7fffffff;

function purchaseItem(session, selfId, amount, metadata = {}, onAward, targetActor = null) {
    const actor = targetActor || session?.actor;
    if (!actor?.backpack || !Number.isSafeInteger(amount) || amount <= 0 || amount > MAX_INT32) return false;
    const meta = metadata && typeof metadata === 'object' ? metadata : {};
    return Mutations.run(actor.backpack, () => awardItem(session, actor, selfId, amount, meta, onAward)).catch((err) => {
        utils.infoWarn('GameServer', 'Item award failed actor=%s item=%s error=%s',
            actor.fetchId(), selfId, err?.message || String(err));
        return false;
    });
}

function awardItem(session, actor, selfId, amount, metadata, onAward) {
    const backpack = actor.backpack;
    const refreshInventory = () => {
        if (!session || session.actor !== actor || session.characterLeaving || session.socket?.destroyed) return;
        session.dataSendToMe?.(ServerResponse.userInfo(actor));
        session.dataSendToMe?.(ServerResponse.itemsList(backpack.fetchItems()));
    };

    return backpack.stackableExists(selfId).then((item) => { // Stackable item exists
        const itemId = item.fetchId();
        const total  = item.fetchAmount() + amount;
        if (!Number.isSafeInteger(total) || total > MAX_INT32) {
            return Promise.reject(new Error('item stack exceeds Int32 limit'));
        }

        return Database.updateItemAmount(actor.fetchId(), itemId, total).then(() => {
            backpack.updateAmount(itemId, total);
            refreshInventory();
            return onAward?.(selfId, [{ id: itemId, amount }]);
        });
    }, () => new Promise((resolve, reject) => { // New item
        let found = false;
        DataCache.fetchItemFromSelfId(selfId, (item) => {
            found = true;
            const stackable = (item.etc?.stackable ?? item.stackable) === true && !metadata.petData;
            const enchant = stackable ? 0 : EnchantLimits.clampLevel(metadata.enchant);
            Database.setItemInstances(actor.fetchId(), {
                  selfId: item.selfId,
                    name: item.template.name,
                  amount: amount,
                 enchant: enchant,
                equipped: false,
                    slot: item.etc.slot,
                    ...(metadata.petData ? { petData: metadata.petData } : {})
            }).then((packets) => {
                for (const packet of packets) {
                    backpack.insertItem(Number(packet.insertId), selfId, { ...metadata, enchant, amount: packet.amount });
                }
                refreshInventory();
                return onAward?.(selfId, packets.map(packet => ({ id: Number(packet.insertId), amount: packet.amount })));
            }).then(resolve, reject);
        });
        if (!found) reject(new Error(`unknown item ${selfId}`));
    }));
}

module.exports = purchaseItem;
