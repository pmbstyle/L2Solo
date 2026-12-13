const ReceivePacket = invoke('Packet/Receive');

module.exports = function requestSSQStatus(session, buffer) {
    if (!session.actor || buffer?.length !== 2) return;
    const packet = new ReceivePacket(buffer);
    packet.readC();
    const page = packet.data[0];
    if (page >= 1 && page <= 4) session.dataSendToMe(require('../../Events/SevenSigns').status(session.actor, page));
};
