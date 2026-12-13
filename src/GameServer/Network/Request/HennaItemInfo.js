const HennaService = invoke('GameServer/Henna/HennaService');
const ReceivePacket = invoke('Packet/Receive');
const ServerResponse = invoke('GameServer/Network/Response');

function hennaItemInfo(session, buffer) {
    if (!session?.actor || session.characterLeaving) return;
    if (!Buffer.isBuffer(buffer) || buffer.length < 5) {
        session.dataSendToMe?.(ServerResponse.actionFailed());
        return;
    }
    const packet = new ReceivePacket(buffer);
    packet.readD();
    HennaService.sendHennaItemInfo(session, packet.data[0]);
}

module.exports = hennaItemInfo;
