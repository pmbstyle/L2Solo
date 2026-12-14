const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'BotGearCatalog', 'botGearIsNamedItem', 'botGearSortWishSlot'
]);
const DataCache = invoke('GameServer/DataCache');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const GearSkillHints = invoke('GameServer/Bot/AI/GearSkillHints');
const BotEquipmentCompatibility = invoke('GameServer/Bot/AI/BotEquipmentCompatibility');

let catalogSource = null, catalogSize = -1, gearCatalog = null, npcItemIds = null;
let wishSource = null, wishRevision = -1, planCatalog = null;
const wishKits = new Map(), plans = new Map();

function allItems() {
    const items = DataCache.items || [];
    if (catalogSource !== items || catalogSize !== items.length) {
        catalogSource = items;
        catalogSize = items.length;
        const rows = [];
        for (let i = 0; i < items.length; i++) {
            const item = items[i], kind = item?.template?.kind || '';
            if (!kind.startsWith('Weapon.') && !kind.startsWith('Armor.')) continue;
            const slot = Number(item.etc?.slot);
            rows.push({
                selfId: Number(item.selfId), name: String(item.template?.name ?? ''), kind,
                price: Number(item.template?.price || 0), slot: Number.isInteger(slot) ? slot : 0,
                rank: String(item.etc?.rank || 'none'), pAtk: Number(item.stats?.pAtk || 0),
                mAtk: Number(item.stats?.mAtk || 0), pDef: Number(item.stats?.pDef || 0),
                mDef: Number(item.stats?.mDef || 0), maxMp: Number(item.stats?.maxMp || 0)
            });
        }
        gearCatalog = new (loadNative().BotGearCatalog)(rows);
    }
    return gearCatalog;
}

const isNamedItem = (item = {}) => loadNative().botGearIsNamedItem(String(item?.template?.name ?? item?.name ?? ''));
const currentRankRows = (items, rank) => (items || []).filter((item) => String(item.etc?.rank || 'none').toLowerCase() === rank);
const currentWearableRows = (items) => (items || []).filter((item) => Number(item.etc?.slot) > 0);

function currentSlotRows(items, wanted, paired = false) {
    return (items || []).filter((item) => {
        const slot = Number(item.etc?.slot || 0);
        if (wanted === 'weapon' || BotEquipmentCompatibility.isWeaponSlot(Number(wanted))) return BotEquipmentCompatibility.isWeaponSlot(slot);
        if (paired && [1, 2].includes(Number(wanted))) return [1, 2].includes(slot);
        if (paired && [4, 5].includes(Number(wanted))) return [4, 5].includes(slot);
        return slot === wanted;
    });
}

function currentNpcRows(items, shops) {
    if (!npcItemIds?.size) {
        const ids = new Set((shops.allEntries?.() || []).map((row) => Number(row.selfId)).filter(Boolean));
        if (!ids.size) return [];
        npcItemIds = ids;
    }
    return (items || []).filter((item) => npcItemIds.has(Number(item.selfId)));
}

function wishKitsFor(items, revision, classId, role, Planner, Sources) {
    if (wishSource !== items || wishRevision !== revision) { wishSource = items; wishRevision = revision; wishKits.clear(); }
    const key = `${classId}:${role}`;
    if (!wishKits.has(key)) {
        const slots = new Map(), empty = { classId, stats: { classId }, inventory: {} };
        for (const item of items || []) {
            if (!Sources.hasSource(item.selfId) || !Planner.suitable(item, empty, role, String(item.etc?.rank || 'none'))) continue;
            const slot = Number(item.etc?.slot);
            if (!slots.has(slot)) slots.set(slot, []);
            slots.get(slot).push(item);
        }
        for (const [slot, list] of slots) {
            const sorted = loadNative().botGearSortWishSlot(list.map((item, index) => ({
                index, score: Number(Planner.itemScore(item, role, classId)),
                price: Number(item.template.price), selfId: Number(item.selfId), rank: String(item.etc?.rank || 'none')
            })));
            const rankedItems = sorted.indices.map((idx) => list[idx]);
            const scores = Float64Array.from(sorted.scores), ranks = Int8Array.from(sorted.ranks);
            slots.set(slot, Object.freeze({ length: rankedItems.length, itemAt: (at) => rankedItems[at], scoreAt: (at) => scores[at], rankAt: (at) => ranks[at] }));
        }
        wishKits.set(key, Object.freeze({ get: (slot) => slots.get(slot), [Symbol.iterator]: () => slots[Symbol.iterator]() }));
    }
    return wishKits.get(key);
}

function deepFreeze(value) {
    if (value === null || typeof value !== 'object' || Object.isFrozen(value)) return value;
    Object.freeze(value);
    for (const key of Object.keys(value)) deepFreeze(value[key]);
    return value;
}

function planFor(character, options = {}) {
    const level = Number(character.fetchLevel?.() || character.level || character.stats?.level || 1);
    const classId = Number(BotRoles.classIdOf(character) ?? 0);
    const catalog = allItems();
    if (planCatalog !== catalog) { planCatalog = catalog; plans.clear(); }
    const role = BotRoles.inferRole(BotRoles.kitClassId(character) ?? classId);
    const key = `${classId}:${role}:${level}`;
    if (!plans.has(key)) {
        plans.set(key, deepFreeze({ ...catalog.buildPlan(classId, level, role), hint: GearSkillHints.forCharacter({ classId, level }, { role }) }));
    }
    const plan = plans.get(key);
    return options.shared === true ? plan : { ...plan, hint: structuredClone(plan.hint), items: plan.items.map((item) => ({ ...item })) };
}

module.exports = { planFor, currentRankRows, currentSlotRows, currentWearableRows, currentNpcRows, wishKitsFor, isNamedItem };
