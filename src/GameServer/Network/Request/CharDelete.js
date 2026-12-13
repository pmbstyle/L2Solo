const Shared        = invoke('GameServer/Network/Shared');
const ReceivePacket = invoke('Packet/Receive');
const Database      = invoke('Database');

function charDelete(session, buffer) {
    if (!Buffer.isBuffer(buffer) || buffer.length < 5) return;
    const packet = new ReceivePacket(buffer);

    packet
        .readD(); // Character Slot

    return consume(session, {
        characterSlot: packet.data[0]
    });
}

function consume(session, data) {
    // C4 deletes characters only from the character hall, one mutation at a time.
    if (!session?.accountId || session.actor || session.characterLeaving || session.characterMutating || session.socket?.destroyed) return;
    const slot = data?.characterSlot;
    if (!Number.isInteger(slot) || slot < 0) return;
    const selection = session.characterSelection = (session.characterSelection || 0) + 1;
    session.characterMutating = true;
    const stillInLobby = () => session.characterSelection === selection
        && !session.socket?.destroyed && !session.actor && !session.characterLeaving;

    let pending;
    try {
        pending = Shared.fetchCharacters(session.accountId).then((characters) => {
            if (!stillInLobby()) return;
            if (!Array.isArray(characters) || slot >= characters.length) return;
            const character = characters[slot];
            if (!character) return;

            // The leave rule: the character's board records
            // close first, so the board in memory and its index drop them.
            return invoke('GameServer/AfkTrade/AfkTradeService').leave(character.id).catch((error) => {
                utils.infoWarn('CharDelete', 'board leave failed for %s: %s', character.name, error.message);
            }).then(() => {
                if (!stillInLobby()) return;
                return Database.deleteCharacter(session.accountId, character.name).then((deleted) => {
                    // Its meetings' ends land as any meeting end does: the other actor's row, its trace.
                    const Meetings = invoke('GameServer/AfkTrade/TradeMeetingService');
                    for (const result of deleted?.meetings || []) Meetings.acceptRows(result);
                    if (!stillInLobby()) return;
                    // The character's items, skills, shortcuts and macros go with its
                    // row: every table references characters(id) ON DELETE CASCADE and
                    // the game connection enables foreign keys.
                    characters.splice(slot, 1);
                    Shared.enterCharacterHall(session, characters);
                });
            });
        });
    } catch (error) {
        session.characterMutating = false;
        throw error;
    }
    return Promise.resolve(pending).finally(() => {
        session.characterMutating = false;
    });
}

module.exports = charDelete;
