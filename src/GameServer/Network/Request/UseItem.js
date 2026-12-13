const InventoryMutationQueue = require('../../Inventory/InventoryMutationQueue');
const ServerResponse = invoke('GameServer/Network/Response');
const ReceivePacket  = invoke('Packet/Receive');

function isBlocked(session) {
    const actor = session?.actor;
    if (!actor || !actor.backpack || session.characterLeaving) return true;
    if (InventoryMutationQueue.hasPending(actor)) return true;
    if (session.activeTrade || session.trade || session.botTrade) return true;
    if (Number(actor.fetchPrivateStoreType?.() || 0) !== 0) return true;
    return false;
}

function useItem(session, buffer) {
    if (session?.characterLeaving) return;
    if (!Buffer.isBuffer(buffer) || buffer.length < 5 || isBlocked(session)) {
        session?.dataSendToMe?.(ServerResponse.actionFailed());
        return;
    }

    const packet = new ReceivePacket(buffer);

    packet
        .readD(); // Id

    consume(session, {
        id: packet.data[0]
    });
}

function consume(session, data) {
    const actor = session.actor;
    actor.backpack.useItem(session, data.id);
    if (session.actor !== actor || session.characterLeaving) return;
    session.dataSendToMe?.(ServerResponse.userInfo(actor));
    session.dataSendToOthers?.(ServerResponse.charInfo(actor), actor);
    session.dataSendToMe?.(ServerResponse.itemsList(actor.backpack.fetchItems()));
}

module.exports = useItem;
