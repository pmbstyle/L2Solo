const EffectStore = invoke('GameServer/Effects/EffectStore');
const NativeAddon = require('../../NativeAddon');

const requireItemsAddon = NativeAddon.createRequiredLoader([
    'itemsArmorSetsCatalog',
    'itemsArmorSetsActiveIndices'
]);

const CATEGORY = 'armor_set';

const statsObj = (pairs = []) => {
    const out = {};
    for (const { key, val } of pairs) out[key] = val;
    return out;
};

let cachedCatalog = null;
function catalog() {
    if (cachedCatalog) return cachedCatalog;
    const raw = requireItemsAddon().itemsArmorSetsCatalog();
    const SET_SKILLS = {};
    for (const sk of raw.setSkills) {
        const entry = { name: sk.name, stats: statsObj(sk.stats) };
        if (sk.conditionalStats.length) {
            entry.conditionalStats = sk.conditionalStats.map((e) => ({
                requires: { weaponKinds: e.weaponKinds },
                stats: statsObj(e.stats)
            }));
        }
        SET_SKILLS[sk.skillId] = entry;
    }
    cachedCatalog = { ARMOR_SETS: raw.armorSets, SET_SKILLS };
    return cachedCatalog;
}

function equippedSelfIds(items = []) {
    return new Set(items
        .filter((item) => !!item?.fetchEquipped?.())
        .map((item) => Number(item.fetchSelfId?.()) || 0)
        .filter(Boolean));
}

function activeSets(items = []) {
    return activeSetsForEquippedIds(equippedSelfIds(items));
}

function activeSetsForEquippedIds(equipped) {
    const sets = catalog().ARMOR_SETS;
    const indices = requireItemsAddon().itemsArmorSetsActiveIndices([...equipped]);
    return indices.map((idx) => sets[idx]).filter(Boolean);
}

function resolveSkill(skillId) {
    return catalog().SET_SKILLS[Number(skillId)] || null;
}

function effectForSkill(set, skillId, suffix) {
    const skill = resolveSkill(skillId);
    if (!skill || Object.keys(skill.stats).length === 0) return null;
    return {
        key: `armor_set:${set.chest}:${skillId}:${suffix}`,
        id: Number(skillId),
        level: 1,
        type: 'item_passive',
        name: suffix === 'shield' ? `${set.name} Shield Bonus` : set.name,
        category: CATEGORY,
        dispellable: false,
        stats: { ...skill.stats },
        conditionalStats: skill.conditionalStats || []
    };
}

function effectsForEquippedIds(equipped) {
    const effects = [];
    activeSetsForEquippedIds(equipped).forEach((set) => {
        const setEffect = effectForSkill(set, set.skillId, 'set');
        if (setEffect) effects.push(setEffect);

        if (set.shield && set.shieldSkillId && equipped.has(set.shield)) {
            const shieldEffect = effectForSkill(set, set.shieldSkillId, 'shield');
            if (shieldEffect) effects.push(shieldEffect);
        }
    });
    return effects;
}

function sync(actor, items = []) {
    if (!actor) return [];
    EffectStore.removeByCategory(actor, CATEGORY);
    return effectsForEquippedIds(equippedSelfIds(items))
        .map(effect => EffectStore.apply(actor, effect)).filter(Boolean);
}

function skillIds(actor) {
    return EffectStore.list(actor).filter(effect => effect.category === CATEGORY)
        .map(effect => effect.id);
}

module.exports = {
    CATEGORY,
    get ARMOR_SETS() { return catalog().ARMOR_SETS; },
    get SET_SKILLS() { return catalog().SET_SKILLS; },
    activeSets,
    activeSetsForEquippedIds,
    effectsForEquippedIds,
    resolveSkill,
    sync,
    skillIds
};
