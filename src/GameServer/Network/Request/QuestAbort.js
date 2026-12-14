const C4ProtocolNative = require('../../../C4ProtocolNative');
const ServerResponse = invoke('GameServer/Network/Response');

function questAbort(session, buffer) {
    const [questId] = C4ProtocolNative.decodeFields(buffer, 'd').ints;
    const QuestService = invoke('GameServer/Quest/QuestService');

    const actor = session.actor;
    return QuestService.mutate(session, async () => {
        if (session.actor !== actor) return;
        await QuestService.ensureLoaded(session);
        if (session.actor !== actor) return;
        const state = session.questStates?.get(questId);
        if (state?.isStarted()) {
            if (state.quest.onAbort) await state.quest.onAbort(state);
            else await invoke('GameServer/Quest/QuestStep').abandon(state, state.quest.questItems);
        }
        session.dataSendToMe(ServerResponse.questList(QuestService.active(session)));
    }).catch((error) => {
        utils.infoWarn('Quest', 'failed to abort quest: %s', error.message);
        session.dataSendToMe(ServerResponse.actionFailed());
    });
}

module.exports = questAbort;
