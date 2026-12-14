const EffectStore = invoke('GameServer/Effects/EffectStore');
const NativeAddon = require('../../NativeAddon');

const requireItemsAddon = NativeAddon.createRequiredLoader([
    'itemsEquipmentCatalog',
    'itemsEquipmentResolveItem',
    'itemsEquipmentStatsFor',
    'itemsEquipmentConditionalStatsFor',
    'itemsEquipmentSituationalStats',
    'itemsEquipmentConditionKey'
]);

const CATEGORY = 'equipment_item_skill';

const statsObj = (pairs = []) => {
    const out = {};
    for (const { key, val } of pairs) out[key] = val;
    return out;
};

const condEntryObj = (e) => {
    const condition = {};
    if (e.actorHpPercentAtMost !== undefined) condition.actorHpPercentAtMost = e.actorHpPercentAtMost;
    if (e.behindTarget !== undefined) condition.behindTarget = e.behindTarget;
    return { condition, stats: statsObj(e.stats) };
};

let cachedCatalog = null;
function catalog() {
    if (cachedCatalog) return cachedCatalog;
    const raw = requireItemsAddon().itemsEquipmentCatalog();
    const ITEM_SKILLS = {};
    for (const r of raw.itemSkills) {
        ITEM_SKILLS[String(r.selfId)] = { skillId: r.skillId, level: r.level, name: r.name, kind: r.kind };
    }
    const SKILLS = {};
    for (const s of raw.skills) {
        const levels = {};
        for (const l of s.levels) levels[String(l.level)] = statsObj(l.stats);
        SKILLS[String(s.skillId)] = {
            name: s.name,
            source: s.source,
            levels,
            conditional: s.conditional
        };
    }
    const CONDITIONAL_SKILL_STATS = {};
    for (const c of raw.conditionalSkillStats) {
        const byLvl = {};
        for (const l of c.levels) byLvl[String(l.level)] = l.entries.map(condEntryObj);
        CONDITIONAL_SKILL_STATS[String(c.skillId)] = byLvl;
    }
    cachedCatalog = { ITEM_SKILLS, SKILLS, CONDITIONAL_SKILL_STATS };
    return cachedCatalog;
}

function actorVitals(context = {}) {
    const actor = context?.actor;
    const hp = actor?.fetchHp ? Number(actor.fetchHp()) : undefined;
    const maxHp = actor?.fetchMaxHp ? Number(actor.fetchMaxHp()) : undefined;
    const behindTarget = context?.behindTarget === undefined ? undefined : Boolean(context.behindTarget);
    return {
        hp: Number.isFinite(hp) ? hp : undefined,
        maxHp: Number.isFinite(maxHp) ? maxHp : undefined,
        behindTarget
    };
}

function resolveItem(itemSelfId) {
    const r = requireItemsAddon().itemsEquipmentResolveItem(Number(itemSelfId) || 0);
    return r ? { skillId: r.skillId, level: r.level, name: r.name, kind: r.kind } : null;
}

function conditionalStatsFor(skillId, level = 1, context = {}) {
    const { hp, maxHp, behindTarget } = actorVitals(context);
    return statsObj(requireItemsAddon().itemsEquipmentConditionalStatsFor(
        Number(skillId) || 0,
        Number(level) || 1,
        hp,
        maxHp,
        behindTarget
    ));
}

function statsFor(skillId, level = 1, context = {}) {
    const { hp, maxHp, behindTarget } = actorVitals(context);
    const r = requireItemsAddon().itemsEquipmentStatsFor(
        Number(skillId) || 0,
        Number(level) || 1,
        hp,
        maxHp,
        behindTarget
    );
    if (!r) return null;
    const conditionalStats = {};
    for (const l of r.conditionalStatsLevels) {
        conditionalStats[String(l.level)] = l.entries.map(condEntryObj);
    }
    return {
        skillId: r.skillId,
        level: r.level,
        name: r.name,
        source: r.source,
        conditional: r.conditional,
        conditionalStats,
        stats: statsObj(r.stats)
    };
}

function effectForItem(item, context = {}) {
    const itemSelfId = Number(item?.fetchSelfId?.());
    const itemId = Number(item?.fetchId?.()) || itemSelfId;
    const WeaponSA = invoke('GameServer/Items/C4WeaponSA');
    const weaponSA = WeaponSA.definition(item);
    if (weaponSA) {
        const passive = weaponSA.passive;
        const base = passive ? statsFor(passive.skillId, passive.level) : null;
        const conditions = passive ? (catalog().CONDITIONAL_SKILL_STATS[passive.skillId]?.[passive.level] || [])
            .filter(entry => entry.condition.actorHpPercentAtMost !== undefined) : [];
        return WeaponSA.effect(item, base?.stats || {}, conditions);
    }
    const itemSkill = resolveItem(itemSelfId);
    if (!itemSkill) return null;
    const skill = statsFor(itemSkill.skillId, itemSkill.level, context);
    if (!skill || Object.keys(skill.stats).length === 0) return null;

    return {
        key: `equipment_item_skill:${[6660, 6661, 6662].includes(itemSelfId) ? 'epic' : itemId}:${skill.skillId}:${skill.level}`,
        id: skill.skillId,
        level: skill.level,
        type: 'item_passive',
        name: skill.name,
        category: CATEGORY,
        dispellable: false,
        stats: skill.stats
    };
}

function sync(actor, items = []) {
    if (!actor) return [];
    EffectStore.removeByCategory(actor, CATEGORY);
    const applied = [];
    items
        .filter((item) => !!item?.fetchEquipped?.())
        .forEach((item) => {
            const effect = effectForItem(item, { actor });
            if (effect) applied.push(EffectStore.apply(actor, effect));
        });
    return applied.filter(Boolean);
}

function conditionKey(actor, items = []) {
    const WeaponSA = invoke('GameServer/Items/C4WeaponSA');
    const selfIds = [];
    for (const item of items) {
        if (!item?.fetchEquipped?.() || WeaponSA.definition(item)) continue;
        const selfId = Number(item.fetchSelfId?.());
        if (Number.isFinite(selfId)) selfIds.push(selfId);
    }
    const { hp, maxHp } = actorVitals({ actor });
    return requireItemsAddon().itemsEquipmentConditionKey(selfIds, hp, maxHp);
}

function situationalStats(actor, context = {}) {
    const selfIds = (actor?.backpack?.fetchItems?.() || [])
        .filter((item) => !!item?.fetchEquipped?.())
        .map((item) => Number(item.fetchSelfId?.()) || 0)
        .filter(Boolean);
    if (!selfIds.length) return {};
    const { hp, maxHp, behindTarget } = actorVitals(context);
    return statsObj(requireItemsAddon().itemsEquipmentSituationalStats(selfIds, hp, maxHp, behindTarget));
}

module.exports = {
    CATEGORY,
    get ITEM_SKILLS() { return catalog().ITEM_SKILLS; },
    get SKILLS() { return catalog().SKILLS; },
    get CONDITIONAL_SKILL_STATS() { return catalog().CONDITIONAL_SKILL_STATS; },
    resolveItem,
    statsFor,
    conditionalStatsFor,
    effectForItem,
    sync,
    conditionKey,
    situationalStats
};
