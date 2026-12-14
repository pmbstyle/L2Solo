const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botGearArmorCompleteSets', 'botGearArmorScore', 'botGearArmorOptimize'
]);
const Sets = invoke('GameServer/Items/C4ArmorSets');
const ARMOR_SLOTS = new Set([6, 9, 10, 11, 12, 15]);
const optClassId = (v) => (v === null || v === undefined || v === '' ? null : ((n) => (Number.isInteger(n) && n >= 0 ? n : null))(Number(v)));

function view(item) {
    return {
        source: item,
        id: Number(item.fetchSelfId?.() ?? item.selfId),
        slot: Number(item.fetchSlot?.() ?? item.etc?.slot ?? item.slot),
        pDef: Number(item.fetchPDef?.() ?? item.stats?.pDef ?? item.pDef ?? 0),
        mp: Number(item.fetchBonusMp?.() ?? item.stats?.maxMp ?? item.etc?.mp ?? item.maxMp ?? 0),
        price: Number(item.fetchPrice?.() ?? item.template?.price ?? item.price ?? 0)
    };
}

const rowFor = (v) => ({ id: v.id, slot: Number.isInteger(v.slot) ? v.slot : 0, pDef: v.pDef, mp: v.mp, price: v.price });
const completeSets = (items) => loadNative().botGearArmorCompleteSets(items.map((item) => view(item).id)).map((idx) => Sets.ARMOR_SETS[idx]);
const score = (items, role, classId) => loadNative().botGearArmorScore(items.map((i) => rowFor(view(i))), typeof role === 'string' ? role : '', optClassId(classId));

function optimize(baseline, available, { role, classId, budget = Infinity } = {}) {
    const baseViews = baseline.map(view);
    const availViews = available.map(view);
    return loadNative().botGearArmorOptimize(
        baseViews.map(rowFor), availViews.map(rowFor), typeof role === 'string' ? role : '', optClassId(classId), Number(budget)
    ).map((pick) => (pick.fromAvailable ? availViews[pick.index].source : baseViews[pick.index].source));
}

module.exports = { ARMOR_SLOTS, view, completeSets, score, optimize };
