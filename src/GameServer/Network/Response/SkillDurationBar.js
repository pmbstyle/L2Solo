const SendPacket = invoke('Packet/Send');

function skillDurationBar(hitTime, color = 0, maxTime = hitTime) {
    const packet  = new SendPacket(0x6d);

    packet
        .writeD(color) // Blue, red, cyan, green
        .writeD(hitTime)
        .writeD(maxTime);

    return packet.fetchBuffer();
}

module.exports = skillDurationBar;
