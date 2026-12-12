const ServerResponse = invoke('GameServer/Network/Response');
const DungeonTeleports = invoke('GameServer/World/C4SevenSignsDungeonTeleports');
const refuseKarmaTeleport = invoke('GameServer/World/Generics/TeleporterKarmaRefusal');

module.exports = function sevenSignsDungeonTeleport(session) {
    const actor = session?.actor;
    const destination = DungeonTeleports.destination(session?.activeNpcTalk?.selfId);
    if (!actor || !destination) {
        session?.dataSendToMe?.(ServerResponse.actionFailed());
        return;
    }
    const signs = require('../../../Events/SevenSigns');
    if (signs.current()) {
        const id = session.activeNpcTalk.selfId;
        const npc = require('../../NpcObjectIndex').find(signs.current().world, session.activeNpcTalk.objectId);
        const outside = DungeonTeleports.DUNGEONS.find(d => d.outside.npcId === id);
        if (!npc || npc.fetchSelfId() !== id || !(signs.distance(actor, signs.position(npc)) <= 250)
            || outside && !signs.mayEnter(actor, id < 8114 ? 1 : 2)) {
            signs.send(session, 'You cannot use this gate. Check your Seven Signs registration and seal ownership.');
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }
    }
    if (refuseKarmaTeleport(session, actor)) return;

    invoke(path.actor).teleportTo(session, actor, destination);
};
