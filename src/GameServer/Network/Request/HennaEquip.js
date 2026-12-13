const HennaService = invoke('GameServer/Henna/HennaService');
const ServerResponse = invoke('GameServer/Network/Response');
const ReceivePacket = invoke('Packet/Receive');

function hennaEquip(session, buffer) {
    if (!session?.actor || session.characterLeaving || !Buffer.isBuffer(buffer) || buffer.length < 5) {
        if (session && !session.characterLeaving) {
            session.dataSendToMe?.(ServerResponse.actionFailed());
        }
        return;
    }
    const packet = new ReceivePacket(buffer);
    packet.readD();
    HennaService.drawSymbol(session, packet.data[0]);
}

module.exports = hennaEquip;
