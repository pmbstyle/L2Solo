const SendPacket = invoke('Packet/Send');

module.exports = function doorPackets(door) {
    // C4 binds a server object to the door already present in the client map.
    const binding = new SendPacket(0x4c).writeD(door.objectId).writeD(door.id);
    if (door.attackable !== undefined) {
        binding.writeD(1).writeD(1).writeD(door.open ? 0 : 1)
            .writeD(door.maxHp).writeD(door.hp).writeD(0).writeD(0);
    }
    const damage = door.hp === undefined ? 0 : Math.max(0, 6 - Math.ceil(6 * door.hp / door.maxHp));
    return [
        binding.fetchBuffer(),
        new SendPacket(0x4d).writeD(door.objectId).writeD(door.open ? 0 : 1)
            .writeD(damage).writeD(door.attackable ? 1 : 0).writeD(door.id)
            .writeD(door.maxHp).writeD(door.hp ?? door.maxHp).fetchBuffer()
    ];
};
