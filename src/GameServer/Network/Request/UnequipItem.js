const InventoryMutationQueue = require('../../Inventory/InventoryMutationQueue');
const ServerResponse = invoke('GameServer/Network/Response');
const ReceivePacket  = invoke('Packet/Receive');

function isBlocked(session) {
    const actor = session?.actor;
    if (!actor || !actor.backpack || session.characterLeaving) return true;
    if (actor.isDead?.() || actor.state?.fetchDead?.()) return true;
    if (InventoryMutationQueue.hasPending(actor)) return true;
    if (session.activeTrade || session.trade || session.botTrade) return true;
    if (Number(actor.fetchPrivateStoreType?.() || 0) !== 0) return true;
    if (session.activeEnchantItem) return true;
    return false;
}

function unequipItem(session, buffer) {
    if (session?.characterLeaving) return;
    if (!Buffer.isBuffer(buffer) || buffer.length < 5 || isBlocked(session)) {
        session?.dataSendToMe?.(ServerResponse.actionFailed());
        return;
    }

    const packet = new ReceivePacket(buffer);

    packet
        .readD(); // Gear Slot

    consume(session, {
        slot: packet.data[0]
    });
}

function consume(session, data) {
    const actor = session.actor;
    const mask = Number(data.slot) >>> 0;
    if (!actor || !actor.backpack || mask === 0 || (mask & (mask - 1)) !== 0) {
        session?.dataSendToMe?.(ServerResponse.actionFailed());
        return;
    }

    const slotIndex = Math.clz32(mask) ^ 31;
    const unequipped = actor.backpack.unequipGear(session, slotIndex);
    if (session.actor !== actor || session.characterLeaving) return;
    if (unequipped === false) {
        session.dataSendToMe?.(ServerResponse.actionFailed());
        return;
    }

    session.dataSendToMe?.(ServerResponse.userInfo(actor));
    session.dataSendToOthers?.(ServerResponse.charInfo(actor), actor);
    session.dataSendToMe?.(ServerResponse.itemsList(actor.backpack.fetchItems()));
}

module.exports = unequipItem;
