const NativeAddon = require('../../NativeAddon');

const requireItemsAddon = NativeAddon.createRequiredLoader([
    'itemsItemSkillsCatalog',
    'itemsItemSkillsResolve'
]);

const mapDef = (d) => {
    const row = { skillId: d.skillId, level: d.level, consume: d.consume };
    if (d.handler != null) row.handler = d.handler;
    if (d.foodFor && d.foodFor.length) row.foodFor = d.foodFor;
    if (d.teleport != null) row.teleport = d.teleport;
    if (d.npcId != null) row.npcId = d.npcId;
    if (d.summonType != null) row.summonType = d.summonType;
    if (d.grade != null) row.grade = d.grade;
    return row;
};

let cachedItemSkills = null;
function itemSkills() {
    if (cachedItemSkills) return cachedItemSkills;
    const out = {};
    for (const d of requireItemsAddon().itemsItemSkillsCatalog()) {
        out[d.selfId] = mapDef(d);
    }
    cachedItemSkills = out;
    return cachedItemSkills;
}

function resolve(selfId) {
    const d = requireItemsAddon().itemsItemSkillsResolve(Number(selfId) || 0);
    return d ? mapDef(d) : null;
}

module.exports = {
    get ITEM_SKILLS() { return itemSkills(); },
    resolve
};
