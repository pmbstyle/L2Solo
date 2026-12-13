const ServerResponse = invoke('GameServer/Network/Response');
const DungeonTeleports = invoke('GameServer/World/C4SevenSignsDungeonTeleports');
const NpcIndex = require('../../NpcObjectIndex');
const refuseKarmaTeleport = invoke('GameServer/World/Generics/TeleporterKarmaRefusal');

module.exports = function sevenSignsDungeonTeleport(session) {
    const actor = session?.actor;
    const id = session?.activeNpcTalk?.selfId;
    const destination = DungeonTeleports.destination(id);
    if (!actor || !destination) {
        session?.dataSendToMe?.(ServerResponse.actionFailed());
        return;
    }
    const signs = require('../../../Events/SevenSigns');
    const world = signs.current()?.world || invoke('GameServer/World/World');
    const npc = NpcIndex.nearbyTalkNpc(world, session);
    if (!npc || actor.fetchIsOnline?.() === false || session.characterLeaving
        || session.activeTrade || session.botTrade || session.activeEnchantItem || actor.fetchPrivateStoreType?.()) {
        session.dataSendToMe?.(ServerResponse.actionFailed());
        return;
    }
    if (signs.current()) {
        const outside = DungeonTeleports.DUNGEONS.find(d => d.outside.npcId === id);
        if (outside && !signs.mayEnter(actor, id < 8114 ? 1 : 2)) {
            signs.send(session, 'You cannot use this gate. Check your Seven Signs registration and seal ownership.');
            session.dataSendToMe?.(ServerResponse.actionFailed());
            return;
        }
    }
    if (refuseKarmaTeleport(session, actor)) return;

    invoke(path.actor).teleportTo(session, actor, destination);
};
