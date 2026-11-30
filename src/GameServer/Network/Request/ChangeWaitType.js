const ReceivePacket = invoke('Packet/Receive');

module.exports = function changeWaitType(session, buffer) {
    const packet = new ReceivePacket(buffer).readD();
    if (!session.actor || ![0, 1].includes(packet.data[0])) return;
    invoke(path.actor).basicAction(session, session.actor, { actionId: 0, seated: packet.data[0] === 0 });
};
