const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanRulesExtAmbitionConstants',
    'clanRulesExtAmbitionHas',
    'clanRulesExtAmbitionCanTalkEvent'
]);
const C = loadNative().clanRulesExtAmbitionConstants();
const NPC = Object.freeze(C.npc);
const MOB = Object.freeze(C.mob);
const ITEM = Object.freeze(C.item);
const NAMES = Object.fromEntries(C.names.map((x) => [x.id, x.name]));
const KEEPER_BANISHMENT = Object.freeze(C.keeperBanishment);
const CORPSES = Object.fromEntries(C.corpses.map(({ key, npc, give, ambush }) => [
    key, ambush === undefined ? { npc, give } : { npc, give, ambush }
]));
const TALK = Object.fromEntries(C.talk.map(({ key, npc, from, next, take, give, label }) => [
    key, {
        npc, from, label,
        ...(next !== undefined ? { next } : {}),
        ...(take !== undefined ? { take } : {}),
        ...(give !== undefined ? { give } : {})
    }
]));
const packItems = (items) => {
    const out = [];
    for (const [idStr, val] of Object.entries(items || {})) {
        const id = Number(idStr);
        const amount = Number(val || 0);
        if (Number.isSafeInteger(id) && id >= 0 && id <= 0xFFFFFFFF && amount !== 0) out.push({ id, amount });
    }
    return out;
};
const count = (items, id) => items[id] || 0;
const has = (items, required = []) => loadNative().clanRulesExtAmbitionHas(
    packItems(items),
    (required || []).map(([id, amount]) => ({ id: Number(id), amount: Number(amount) }))
);
const canTalkEvent = (stage, items, event) => loadNative().clanRulesExtAmbitionCanTalkEvent(
    typeof stage === 'number' && Number.isFinite(stage) ? stage : undefined,
    packItems(items),
    String(event ?? '')
);

module.exports = {
    ID: C.id, NPC, MOB, ITEM, NAMES, EGGS: C.eggs, GOLEM: C.golem, KEYS: C.keys, CORPSES, TALK,
    KILL_NPCS: C.killNpcs, DYNAMIC_NPCS: C.dynamicNpcs, KEEPER_BANISHMENT,
    SP_REWARD: C.spReward, BOT_MIN_LEVEL: C.botMinLevel, count, has, canTalkEvent
};
