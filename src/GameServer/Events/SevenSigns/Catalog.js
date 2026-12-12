'use strict';

const data = require('../../../../data/World/c4_seven_signs.json');
const { DAWN, DUSK } = require('./Rules');

function priest(id) {
    if (id >= 8078 && id <= 8084 || [8168, 8692, 8694].includes(id)) return DAWN;
    if (id >= 8085 && id <= 8091 || [8169, 8693, 8695].includes(id)) return DUSK;
    return 0;
}
function guide(id) {
    if (id >= 8127 && id <= 8131) return { side: DAWN, index: id - 8127 };
    if (id >= 8137 && id <= 8141) return { side: DUSK, index: id - 8137 };
    return null;
}
function coords([locX, locY, locZ, head = 0]) {
    return { locX, locY, locZ, head: Math.max(0, head) };
}

const names = { 8092: 'Black Marketeer of Mammon', 8093: 'Preacher of Doom', 8094: 'Orator of Revelations', 8111: 'Gatekeeper Spirit',
    8112: 'Gatekeeper Spirit', 8113: 'Merchant of Mammon', 8126: 'Blacksmith of Mammon' };

function template(id) {
    const row = structuredClone(require('../../World/GiranMammon').npcs[0]);
    row.equipment = { weapon: 0, shield: 0, reuseTime: 0 };
    row.selfId = id;
    const name = names[id] || (priest(id) ? priest(id) === DAWN ? 'Priest of Dawn' : 'Dusk Priestess' : 'Festival Guide');
    row.template = { ...row.template, name, title: '' };
    if (data.monsters[id]) {
        const [monster, level, radius, size, maxHp, maxMp, pAtk, pDef, mAtk, mDef, atkSpd, aggro, castSpd, walk, run] = data.monsters[id];
        row.template = { name: monster, title: '', kind: 'Monster', level, hostile: true };
        row.stats = { ...row.stats, pAtk, pDef, mAtk, mDef, atkSpd, castSpd, atkRadius: [4, 9].includes(id % 10) && id < 12722 ? 500 : 40 };
        row.collision = { radius, size };
        row.speed = { walk, run };
        row.vitals = { ...row.vitals, maxHp, maxMp, corpseTime: 5 };
        row.clan = { clanName: '', helpRadius: aggro };
    }
    return row;
}

const items = [[5707, 'Record of the Seven Signs'], [6388, "Lord of the Manor's Certificate of Approval"]]
    .map(([selfId, name]) => ({ selfId, template: { kind: 'Other.None', name, class1: 4, class2: 4, mass: 0, price: 0 },
        etc: { stackable: selfId === 6388, consumable: false } }));

const merchant = data.merchant.map(([id, ...cost]) => {
    const required = [];
    for (let i = 0; i < cost.length; i += 2) required.push({ selfId: cost[i], amount: cost[i+1] });
    return { result: { selfId: id, amount: 1 }, required };
});

module.exports = { ...data, store: data.store.filter(([id]) => [1539, 6387, 1374, 1375, 6036].includes(id)), merchant, items, priest, guide, template, coords };
