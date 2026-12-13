const npcId = 90002;
const site = { locX: 174392, locY: 52488, locZ: -4368, head: 10048 };
const model = require('../../../data/Npcs/c4_goddard_rune.json').find(npc => npc.selfId === 8833);
const template = structuredClone(model);
template.selfId = npcId;
template.template = {
    ...template.template,
    kind: 'Npc',
    displayId: model.template.displayId ?? model.selfId,
    name: 'Mara',
    title: 'Cave Surveyor'
};

const spawn = {
    selfId: 'giants_cave_surveyor',
    bounds: [{ locX: site.locX, locY: site.locY, minZ: site.locZ - 100, maxZ: site.locZ + 100 }],
    spawns: [{ selfId: npcId, name: template.template.name, coords: [site], total: 1, respawn: 60, bias: 0 }]
};

module.exports = { npcId, template, spawn };
