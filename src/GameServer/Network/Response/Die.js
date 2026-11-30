const SendPacket = invoke('Packet/Send');

function die(id, sweepable = false, clanHall = false, castle = false, headquarters = false) {
    const packet = new SendPacket(0x06);

    packet
        .writeD(id)    // Id
        .writeD(0x01)  // Teleport
        .writeD(clanHall ? 1 : 0)  // Clan Hall
        .writeD(castle ? 1 : 0)  // Castle
        .writeD(headquarters ? 1 : 0)  // HQ
        .writeD(sweepable ? 0x01 : 0x00)  // Sweepable
        .writeD(0x00); // Fixed

    return packet.fetchBuffer();
}

module.exports = die;
