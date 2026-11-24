const SendPacket = invoke('Packet/Send');
const C4ArmorSets = invoke('GameServer/Items/C4ArmorSets');

function skillsList(skills, actor) {
    const packet = new SendPacket(0x58);
    // Worn-set skills are passive client entries. Combat reads the same
    // effects directly and the character's learned skillbook stays separate.
    const setIds = actor ? C4ArmorSets.skillIds(actor).filter(id => !skills.some(skill => skill.fetchSelfId() === id)) : [];

    packet
        .writeD(skills.length + setIds.length);

    skills.forEach((skill) => {
        packet
            .writeD(skill.fetchPassive())
            .writeD(skill.fetchLevel())
            .writeD(skill.fetchSelfId());
    });
    for (const id of setIds) packet.writeD(1).writeD(1).writeD(id);

    return packet.fetchBuffer();
}

module.exports = skillsList;
