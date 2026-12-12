const ReceivePacket  = invoke('Packet/Receive');
const ServerResponse = invoke('GameServer/Network/Response');

function trashItem(session, buffer) {
    if (!Buffer.isBuffer(buffer) || buffer.length < 9) {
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
