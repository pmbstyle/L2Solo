const ServerResponse = invoke('GameServer/Network/Response');
const Shared         = invoke('GameServer/Network/Shared');
const ReceivePacket  = invoke('Packet/Receive');
const Siege = require('../../Siege/Runtime');

function charSelected(session, buffer) {
    if (!Buffer.isBuffer(buffer) || buffer.length < 5) return;
    const packet = new ReceivePacket(buffer);

    packet
        .readD(); // Character Slot

    return consume(session, {
        characterSlot: packet.data[0]
    });
}

function consume(session, data) {
    // C4 selects only from the character hall. Repeated selections must not
    // replace an actor whose world-entry initialization has already started.
    if (!session?.accountId || session.actor || session.characterLeaving || session.characterMutating || session.socket?.destroyed) return;
    // The reads below finish later. By then a newer selection may have
    // started or the connection may be gone; this one then creates nothing.
    const selection = session.characterSelection = (session.characterSelection || 0) + 1;
    const stillSelectable = () => session.characterSelection === selection
        && !session.socket?.destroyed && !session.actor && !session.characterLeaving && !session.characterMutating;

    return Shared.fetchCharacters(session.accountId).then((characters) => {
        if (!stillSelectable()) return;
        const slot = data.characterSlot;
        if (!Number.isInteger(slot) || slot < 0 || slot >= characters.length) return;
        const character = characters[slot];
        if (!character) return;

        return Shared.fetchClassInformation(character.classId).then((classInfo) => {
            if (!stillSelectable()) return;

            // Create a new actor instance with info
            session.setActor({
                ...character, ...utils.crushOb(classInfo)
            });
            const exit = Siege.entryDestination(session.actor);
            if (exit) session.actor.setLocXYZH(exit);

            session.dataSendToMe(
                ServerResponse.charSelected(session.actor)
            );
        });
    });
}

module.exports = charSelected;
