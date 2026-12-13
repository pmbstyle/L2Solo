'use strict';

const Index = require('../../World/NpcObjectIndex');

const ids = [8113, 8126];
const traveling = id => ids.includes(id);

function location(npc) {
    const loc = { locX: npc.fetchLocX(), locY: npc.fetchLocY(), locZ: npc.fetchLocZ() };
    const dungeon = npc.sevenSigns && require('../../World/WorldAreaCatalog').resolve(loc);
    return {
        id: npc.fetchSelfId(), objectId: npc.fetchId(), name: npc.fetchName(), loc,
        place: dungeon?.name || (npc.sevenSigns ? null : 'Giran'),
        anchor: dungeon?.mapAnchor || loc
    };
}

// Use actual instances, including the permanent smith when the event is off.
// A rotation replaces both world objects even if no player or bot moves.
function snapshot(world) {
    const npcs = [];
    for (const id of ids) {
        for (const npc of Index.ofTemplate(world, id)) {
            if (!npc.isDead?.()) npcs.push(location(npc));
        }
    }
    return { revision: npcs.map(n => n.objectId).join(','), npcs };
}

function announceMove(world, npc) {
    const { name, place, loc } = location(npc);
    const text = name + ' has moved to ' + (place || [loc.locX, loc.locY, loc.locZ].join(', ')) + '.';
    const packet = invoke('GameServer/Network/Response').speak(npc, { kind: 10, text });
    const { isBotSession } = invoke('GameServer/World/World');
    for (const session of world.user.sessions) {
        if (!session.actor?.fetchIsOnline?.() || session.characterLeaving || isBotSession(session)) continue;
        session.dataSendToMe(packet);
    }
}

module.exports = { traveling, snapshot, announceMove };
