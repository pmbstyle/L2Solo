const InventoryMutationQueue = require('../../Inventory/InventoryMutationQueue');
const Item = invoke('GameServer/Item/Item');
const C4ProtocolNative = require('../../../C4ProtocolNative');
const Response = invoke('GameServer/Network/Response');

module.exports = async function multiSellChoose(session, buffer) {
    const actor = session?.actor;
    try {
        if (!actor || session.characterLeaving) throw Error('luxury_shop_unavailable');
        if (!Buffer.isBuffer(buffer) || buffer.length < 13) throw Error('invalid_multisell_packet');
        const args = C4ProtocolNative.decodeFields(buffer, 'ddd').ints;
        await InventoryMutationQueue.run(InventoryMutationQueue.target(actor), async () => {
            if (session.actor !== actor || session.characterLeaving) throw Error('multisell_interrupted');
            await invoke('GameServer/Items/LuxuryShopService').exchange(session, ...args);
            if (actor.backpack) {
                Item.bindInventory(actor.backpack);
                actor.backpack.inventoryRevision = Number(actor.backpack.inventoryRevision || 0) + 1;
            }
        });
    } catch (error) {
        const message = { multisell_missing_materials: 351, multisell_inventory_full: 129, multisell_weight_limit: 422 }[error.message];
        if (message && session && session.actor === actor && !session.characterLeaving) session.dataSendToMe(Response.systemMessage(message));
        else if (!['invalid_multisell_packet', 'invalid_multisell_selection', 'luxury_shop_unavailable', 'multisell_interrupted'].includes(error.message))
            utils.infoWarn('MultiSell', 'exchange failed: %s', error.message);
    }
    if (session && session.actor === actor && !session.characterLeaving) {
        session.dataSendToMe(Response.actionFailed());
    }
};
