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

function dropItem(session, buffer) {
    if (session?.characterLeaving) return;
    if (!Buffer.isBuffer(buffer) || buffer.length < 21 || isBlocked(session)) {
        session?.dataSendToMe?.(ServerResponse.actionFailed());
        return;
    }

    const packet = new ReceivePacket(buffer);

    packet
        .readD()  // Id
        .readD()  // Count
        .readD()  // X
        .readD()  // Y
        .readD(); // Z

    consume(session, {
           id: packet.data[0],
        count: packet.data[1],
         locX: packet.data[2],
         locY: packet.data[3],
         locZ: packet.data[4],
    });
}

function consume(session, data) {
    if (!Number.isSafeInteger(data.count) || data.count < 1 || !session?.actor?.backpack?.dropItem(session, data.id, data.count, data.locX, data.locY, data.locZ)) {
        session?.dataSendToMe?.(ServerResponse.actionFailed());
    }
}

module.exports = dropItem;
