const InventoryMutationQueue = require('../../Inventory/InventoryMutationQueue');
const ReceivePacket  = invoke('Packet/Receive');
const ServerResponse = invoke('GameServer/Network/Response');

function isBlocked(session) {
    const actor = session?.actor;
    if (!actor || !actor.backpack || session.characterLeaving) return true;
    if (InventoryMutationQueue.hasPending(actor)) return true;
    if (session.activeTrade || session.trade || session.botTrade) return true;
    if (session.activeEnchantItem) return true;
    if (Number(actor.fetchPrivateStoreType?.() || 0) !== 0) return true;
    return false;
}

function trashItem(session, buffer) {
    if (session?.characterLeaving) return;
    if (!Buffer.isBuffer(buffer) || buffer.length < 9 || isBlocked(session)) {
        session?.dataSendToMe?.(ServerResponse.actionFailed());
        return;
    }

    const packet = new ReceivePacket(buffer);

    packet
        .readD()  // Id
        .readD(); // Count

    consume(session, {
           id: packet.data[0],
        count: packet.data[1],
    });
}

function consume(session, data) {
    if (!Number.isSafeInteger(data.count) || data.count < 1 || !session?.actor?.backpack?.deleteItem(session, data.id, data.count)) {
        session?.dataSendToMe?.(ServerResponse.actionFailed());
    }
}

module.exports = trashItem;
