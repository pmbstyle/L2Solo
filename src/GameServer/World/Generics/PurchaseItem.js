const ServerResponse = invoke('GameServer/Network/Response');
const DataCache      = invoke('GameServer/DataCache');
const Database       = invoke('Database');
const EnchantLimits  = invoke('GameServer/EnchantLimits');
const Mutations = require('../../Inventory/InventoryMutationQueue');

function purchaseItem(session, selfId, amount, metadata = {}, onAward) {
    const actor = session?.actor;
    if (!actor?.backpack || !Number.isSafeInteger(amount) || amount <= 0 || amount > 0x7fffffff) return false;
    return Mutations.run(actor.backpack, () => awardItem(session, actor, selfId, amount, metadata, onAward)).catch((err) => {
        utils.infoWarn('GameServer', 'Item award failed actor=%s item=%s error=%s',
            actor.fetchId(), selfId, err?.message || String(err));
    });
}

function awardItem(session, actor, selfId, amount, metadata, onAward) {
    const backpack = actor.backpack;
    const refreshInventory = () => {
        if (session.actor !== actor) return;
        session.dataSendToMe(ServerResponse.userInfo(actor));
        session.dataSendToMe(ServerResponse.itemsList(backpack.fetchItems()));
    };

    return backpack.stackableExists(selfId).then((item) => { // Stackable item exists
        const itemId = item.fetchId();
        const total  = item.fetchAmount() + amount;

        return Database.updateItemAmount(actor.fetchId(), itemId, total).then(() => {
            backpack.updateAmount(itemId, total);
            refreshInventory();
            return onAward?.(selfId, [{ id: itemId, amount }]);
        });
    }, () => new Promise((resolve, reject) => { // New item
        DataCache.fetchItemFromSelfId(selfId, (item) => {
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
    }));
}

module.exports = purchaseItem;
