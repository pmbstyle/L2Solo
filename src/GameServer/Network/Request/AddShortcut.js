const ServerResponse = invoke('GameServer/Network/Response');
const ReceivePacket  = invoke('Packet/Receive');
const Database       = invoke('Database');

// C4 shortcut bar: 10 pages x 12 slots (0..119); kinds 1=Item, 2=Skill, 3=Action, 4=Macro, 5=Recipe.
const MAX_SHORTCUT_SLOTS = 120;
const SHORTCUT_KINDS = new Set([1, 2, 3, 4, 5]);

function addShortcut(session, buffer) {
    if (!Buffer.isBuffer(buffer) || buffer.length < 17) return;
    const packet = new ReceivePacket(buffer);

    packet
        .readD()  // Kind
        .readD()  // Slot
        .readD()  // Id
        .readD(); // ?

    return consume(session, {
           kind: packet.data[0],
           slot: packet.data[1],
             id: packet.data[2],
        unknown: packet.data[3],
    });
}

function consume(session, data) {
    // The slot is the character's that set it; the reply is not sent after
    // Restart to another character on the same connection.
    const actor = session?.actor;
    if (!actor) return;
    if (!SHORTCUT_KINDS.has(data.kind)) return;
    if (!Number.isInteger(data.slot) || data.slot < 0 || data.slot >= MAX_SHORTCUT_SLOTS) return;
    if (!Number.isInteger(data.id) || data.id < 0) return;
    const characterId = actor.fetchId();

    if (data.kind === 2) {
        const skill = actor.skillset.fetchSkill(data.id);
        if (!skill || skill.fetchPassive()) {
            return;
        }
    }

    // setShortcut is an UPSERT on (characterId, slot), the table's primary key: it replaces the slot itself.
    return Database.setShortcut(characterId, data).then(() => {
        if (session.actor !== actor) return;
        session.dataSendToMe(
            ServerResponse.addShortcut({
                ...data,
                level: data.kind === 2 ? actor.skillset.fetchSkill(data.id)?.fetchLevel() ?? 1 : undefined
            })
        );
        if (data.kind === 2) session.dataSendToMe(ServerResponse.skillCoolTime(actor));
    });
}

module.exports = addShortcut;
