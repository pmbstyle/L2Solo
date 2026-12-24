const ReceivePacket = invoke('Packet/Receive');
const ManufactureShop = invoke('GameServer/Crafting/ManufactureShop');

module.exports = (session, buffer) => {
    if (!Buffer.isBuffer(buffer) || buffer.length !== 13) return Promise.resolve(session?.dataSendToMe?.(invoke('GameServer/Network/Response').actionFailed()));
    const packet = new ReceivePacket(buffer);
    packet.readD().readD().readD();
    // Compare the confirmed per-attempt fee again inside the inventory transaction.
    // Zero is a real quote for a free craft, never a wildcard.
    const [crafterId, recipeId, expectedPrice] = packet.data;
    return ManufactureShop.craft(session, crafterId, recipeId, Math.random, { expectedPrice });
};
