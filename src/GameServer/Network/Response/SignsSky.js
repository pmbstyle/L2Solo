const SendPacket = invoke('Packet/Send');

module.exports = function signsSky(winner) {
    const packet = new SendPacket(0xf8);
    if (winner === 1 || winner === 2) packet.writeH(256 + winner);
    return packet.fetchBuffer();
};
