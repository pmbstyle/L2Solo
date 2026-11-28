const SendPacket = invoke('Packet/Send');

module.exports = function ride(actor, mounted) {
    const npcId = mounted ? actor.fetchMountNpcId?.() || actor.pet?.fetchSelfId() || 0 : 0;
    return new SendPacket(0x86)
        .writeD(actor.fetchId())
        .writeD(mounted ? 1 : 0)
        .writeD(npcId === 12621 ? 2 : mounted ? 1 : 0)
        .writeD(1000000 + npcId)
        .fetchBuffer();
};
