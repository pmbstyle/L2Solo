const ServerResponse = invoke('GameServer/Network/Response');

async function logout(session) {
    if (session.characterLeaving) return;
    session.characterLeaving = true;
    const actor = session.actor;
    invoke('GameServer/World/Generics/NativeUiSession').reset(session, { clearDirection: true });

    invoke('GameServer/World/ArenaDuelService').release(session, 'logout');
    try {
        const inventoryQueue = actor?.fetchId ? invoke('GameServer/Inventory/InventoryMutationQueue') : null;
        if (inventoryQueue?.hasPending?.(actor.fetchId())) {
            await inventoryQueue.flushCharacter(actor.fetchId());
        }
        await session.persistCharacterStatus?.();
    } catch (error) {
        if (session.actor === actor) session.characterLeaving = false;
        throw error;
    }
    if (session.actor !== actor || session.socket?.destroyed) return;
    if (actor) {
        session.characterId = session.characterId || actor.fetchId?.();
        session.characterName = session.characterName || actor.fetchName?.();
        invoke('GameServer/Bot/BotTradeService').cleanup(session, 'logout');
        invoke('GameServer/Bot/AI/PartyCompanionService').detachAll(session, {
            event: 'party_disconnected',
            source: 'leader_disconnect',
            message: 'My companion disconnected. Returning to hunt.',
            rebuildWindow: false,
            refreshPanel: false
        });
        invoke('GameServer/World/World').retireUserActor(session, actor);
        actor.setIsOnline?.(false);
        session.dataSendToOthers?.(ServerResponse.deleteOb(actor.fetchId()), actor);
        actor.destructor?.();
        session.actor = null;
    }

    session.dataSendToMe(
        ServerResponse.logoutSuccess()
    );
}

module.exports = logout;
