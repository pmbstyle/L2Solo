const FailureLog = require('../../FailureLog');
const DEFAULT_EFFECT_LEVEL = 1;
const BUFF_LIMIT = 20;
const DEBUFF_RESERVED_SLOTS = 10;
const SELF_PACKET_LIMIT = 30;
const PARTY_PACKET_LIMIT = 20;
const HP_REGENERATION_SKILLS = new Set([1044, 2139, 4326]);

let effectSequence = 0;

// C4 abnormal-effect bits used by CharInfo/NpcInfo. MagicEffectIcons is only
// sent to the affected player, so nearby clients need this mask to render
// persistent control effects on another creature.
const ABNORMAL_MASKS = {
    bleed: 0x0001,
    poison: 0x0002,
    stun: 0x0040,
    sleep: 0x0080,
    silence: 0x0100,
    root: 0x0200,
    paralyze: 0x0400,
    petrification: 0x0800
};

function now() {
    return Date.now();
}

function ensure(actor) {
    if (!actor) return {};
    if (!actor.effects) {
        actor.effects = {};
    }
    return actor.effects;
}

function normalize(effect = {}) {
    const key = effect.key || effect.name || String(effect.id || effect.skillId || '');
    const skillId = Number(effect.id || effect.skillId || effect.selfId || 0);
    const level = Number(effect.level || DEFAULT_EFFECT_LEVEL);
    const durationMs = Number(effect.durationMs || effect.duration || 0);
    const expiresAt = effect.expiresAt || (durationMs > 0 ? now() + durationMs : null);
    // Normal Regeneration, the special tree and Santa share HP_REGEN_UP.
    // Resolve it by ID so saved effects from older worlds join the same stack.
    const stackFamily = effect.stackFamily || (HP_REGENERATION_SKILLS.has(skillId) ? 'HP_REGEN_UP' : null);

    return {
        key,
        id: skillId,
        level,
        type: effect.type || 'buff',
        negateType: effect.negateType || null,
        magicLevel: Number(effect.magicLevel) || 0,
        name: effect.name || key,
        category: effect.category || null,
        stackFamily,
        stackOrder: resolveStackOrder(effect, stackFamily),
        dispellable: effect.dispellable !== false,
        toggle: effect.toggle === true,
        requires: effect.requires || null,
        stats: effect.stats || {},
        conditionalStats: effect.conditionalStats || [],
        situationalStats: effect.situationalStats || [],
        dot: effect.dot || null,
        healthDot: effect.healthDot || null,
        manaDot: effect.manaDot || null,
        manaHot: effect.manaHot || null,
        hot: effect.hot ? { ...effect.hot } : null,
        confusionMobOnly: effect.confusionMobOnly === true,
        expiresAt,
        sequence: claimSequence(effect.sequence)
    };
}

function claimSequence(value) {
    const restored = Number(value);
    if (Number.isFinite(restored) && restored > 0) {
        effectSequence = Math.max(effectSequence, restored);
        return restored;
    }
    effectSequence += 1;
    return effectSequence;
}

function resolveStackOrder(effect, stackFamily = effect.stackFamily) {
    if (stackFamily === 'HP_REGEN_UP') return Number(effect.stats?.regHp) || 0;
    const explicit = Number(effect.stackOrder);
    if (Number.isFinite(explicit)) return explicit;

    const stats = effect.stats || {};
    switch (stackFamily) {
        case 'SpeedUp': return Number(stats.runSpdAdd) || 0;
        case 'pAtk': return Number(stats.pAtkMul) || 0;
        case 'pDef': return Number(stats.pDefMul) || 0;
        case 'pAtkSpeedUp': return Number(stats.pAtkSpdMul) || 0;
        case 'mAtkSpeedUp': return Number(stats.castSpdMul) || 0;
        case 'mAtk': return Number(stats.mAtkMul) || 0;
        default: return Number(effect.level || DEFAULT_EFFECT_LEVEL);
    }
}

function clearLegacyMarker(actor, key) {
    if (actor?.activeBuffs?.[key] !== undefined) {
        delete actor.activeBuffs[key];
    }
}

function removeStored(actor, key, clearTimer = true) {
    if (!actor?.effects?.[key]) return false;
    if (clearTimer) {
        try {
            invoke('GameServer/Effects/EffectTicker').clear(actor, key);
        } catch (error) { FailureLog.note('combat.effect_timer_clear', error); } // its expiry timer may stay armed
    }
    delete actor.effects[key];
    clearLegacyMarker(actor, key);
    return true;
}

function prune(actor) {
    if (!actor) return {};
    const store = ensure(actor);
    const current = now();
    Object.keys(store).forEach((key) => {
        const effect = store[key];
        if (effect?.expiresAt && effect.expiresAt <= current) {
            delete store[key];
            clearLegacyMarker(actor, key);
        }
    });
    return store;
}

// The C4 stack rule for one new effect over a plain effect list: the effects
// next displaces, or null when it does not land. Hot apply and the cold buff
// landings (party casts, bought buffs) call it, so both hold one slot the same way.
function displacedBy(effects, next) {
    const list = effects || [];
    if (next.stackFamily) {
        const order = resolveStackOrder(next);
        const stacked = list.filter((entry) => entry?.stackFamily === next.stackFamily);
        if (stacked.some((entry) => resolveStackOrder(entry) > order)) return null;
        if (next.type === 'debuff' && stacked.some((entry) => (
            entry.type === 'debuff' && resolveStackOrder(entry) === order
        ))) return null;
        // Lisvus runs with CancelLesserEffect enabled: once a stronger or equal
        // member wins the stack, the displaced effect is removed rather than kept
        // as an inactive stat/icon source.
        return stacked;
    }
    const existing = list.find((entry) => entry?.key === next.key);
    if (!existing) return [];
    const existingLevel = Number(existing.level || 0);
    const level = Number(next.level || DEFAULT_EFFECT_LEVEL);
    // Lisvus does not restart an equal offensive effect. Repeated NPC casts
    // therefore keep the original expiry instead of extending a debuff forever.
    if (next.type === 'debuff' && existingLevel >= level) return null;
    if (next.type !== 'debuff' && existingLevel > level) return null;
    return [existing];
}

function apply(actor, effect) {
    if (!actor) return null;
    const normalized = normalize(effect);
    if (!normalized.key || !normalized.id) return null;
    const store = prune(actor);
    const displaced = displacedBy(Object.values(store), normalized);
    if (!displaced) return null;
    const removedEffects = [];
    displaced.forEach((entry) => {
        if (removeStored(actor, entry.key)) removedEffects.push(entry);
    });

    store[normalized.key] = normalized;
    removedEffects.push(...enforceSlotLimits(actor));
    Object.defineProperty(normalized, 'removedEffects', {
        value: removedEffects,
        enumerable: false
    });
    return normalized;
}

function includedInBuffCount(effect) {
    return effect.type !== 'debuff'
        && effect.type !== 'item_passive'
        && effect.toggle !== true
        && !['hp_recover', 'life_force_orc'].includes(effect.stackFamily);
}

function orderedEffects(actor) {
    const effects = Object.values(prune(actor));
    if (effects.length === 0) return effects;
    const bySequence = (a, b) => Number(a.sequence || 0) - Number(b.sequence || 0);
    const commonBuffs = effects.filter((effect) => (
        effect.type !== 'debuff' && effect.toggle !== true && !(effect.id > 4360 && effect.id < 4367)
    )).sort(bySequence);
    const specialBuffs = effects.filter((effect) => (
        effect.type !== 'debuff' && (effect.toggle === true || (effect.id > 4360 && effect.id < 4367))
    )).sort(bySequence);
    const debuffs = effects.filter((effect) => effect.type === 'debuff').sort(bySequence);
    return [...commonBuffs, ...specialBuffs, ...debuffs];
}

function enforceSlotLimits(actor) {
    const effects = orderedEffects(actor);
    const debuffCount = effects.filter((effect) => effect.type === 'debuff').length;
    const allowedBuffs = Math.max(0, BUFF_LIMIT - Math.max(0, debuffCount - DEBUFF_RESERVED_SLOTS));
    const countedBuffs = effects.filter(includedInBuffCount);
    const excess = Math.max(0, countedBuffs.length - allowedBuffs);
    return countedBuffs.slice(0, excess).filter((effect) => removeStored(actor, effect.key));
}

function remove(actor, key) {
    return removeStored(actor, key);
}

function removeByCategory(actor, category, maxLevel = Infinity) {
    const removed = [];
    list(actor).forEach((effect) => {
        const matches = effect.key === category || effect.category === category;
        const allowedLevel = Number(effect.level || 0) <= Number(maxLevel);
        if (matches && allowedLevel && remove(actor, effect.key)) {
            removed.push(effect);
        }
    });
    return removed;
}

function removeBySkillId(actor, skillId, maxLevel = Infinity) {
    const removed = [];
    const id = Number(skillId);
    list(actor).forEach((effect) => {
        const matches = Number(effect.id || 0) === id;
        const allowedLevel = Number(effect.level || 0) <= Number(maxLevel);
        if (matches && allowedLevel && remove(actor, effect.key)) {
            removed.push(effect);
        }
    });
    return removed;
}

function remainingMs(actor, key) {
    const effect = prune(actor)[key];
    if (!effect) return 0;
    if (!effect.expiresAt) return 0;
    return Math.max(0, effect.expiresAt - now());
}

function list(actor, options = {}) {
    const includeBuffs = options.includeBuffs !== false;
    const includeDebuffs = options.includeDebuffs !== false;
    const effects = orderedEffects(actor);
    if (effects.length === 0) return effects;
    return effects
        .filter((effect) => (
            (effect.type === 'debuff' && includeDebuffs) ||
            (effect.type !== 'debuff' && includeBuffs)
        ))
        .sort((a, b) => a.id - b.id);
}

function packetEffects(actor, options = {}) {
    const includeBuffs = options.includeBuffs !== false;
    const includeDebuffs = options.includeDebuffs !== false;
    const effects = orderedEffects(actor)
        .filter((effect) => effect.type !== 'item_passive')
        .filter((effect) => (
            (effect.type === 'debuff' && includeDebuffs) ||
            (effect.type !== 'debuff' && includeBuffs)
        ))
        .filter((effect) => options.includeShortBuffs !== false || effect.stackFamily !== 'life_force_orc')
        .map((effect) => ({
            id: effect.id,
            level: effect.level || DEFAULT_EFFECT_LEVEL,
            duration: effect.toggle && !effect.expiresAt
                ? 0x7fffffff
                : Math.max(0, Math.round(remainingMs(actor, effect.key) / 1000)),
            type: effect.type,
            key: effect.key
        }))
        .filter((effect) => effect.duration > 0);
    return limitPacketEffects(effects, options.limit);
}

function shortBuff(actor) {
    return orderedEffects(actor).find((effect) => (
        effect.type !== 'debuff' && effect.stackFamily === 'life_force_orc'
    )) || null;
}

function limitPacketEffects(effects = [], limit = Infinity) {
    const capacity = Number(limit);
    if (!Number.isFinite(capacity) || capacity <= 0 || effects.length <= capacity) {
        return capacity <= 0 ? [] : [...effects];
    }

    const visible = effects.slice(0, capacity);
    effects.slice(capacity).forEach((effect, index) => {
        visible[index % capacity] = effect;
    });
    return visible;
}

function activeDebuffs(actor) {
    return list(actor, { includeBuffs: false, includeDebuffs: true });
}

function hasDebuff(actor, keys) {
    const wanted = new Set(Array.isArray(keys) ? keys : [keys]);
    return activeDebuffs(actor).some((effect) => wanted.has(effect.key) || wanted.has(effect.category));
}

function impairments(actor) {
    const debuffs = activeDebuffs(actor);
    return {
        disabled: debuffs.some((effect) => ['stun', 'sleep', 'paralyze', 'fear'].includes(effect.key) || ['stun', 'sleep', 'paralyze', 'fear'].includes(effect.category)),
        afraid: debuffs.some((effect) => effect.key === 'fear' || effect.category === 'fear'),
        confused: debuffs.some((effect) => effect.key === 'confusion' || effect.category === 'confusion'),
        rooted: debuffs.some((effect) => effect.key === 'root' || effect.category === 'root'),
        silenced: debuffs.some((effect) => effect.key === 'silence' || effect.category === 'silence'),
        physicalMuted: debuffs.some((effect) => effect.stats?.physicalMute === true),
        magicMuted: debuffs.some((effect) => effect.stats?.magicMute === true),
        slowed: debuffs.some((effect) => effect.key === 'slow' || effect.category === 'slow')
    };
}

function abnormalMask(actor) {
    return activeDebuffs(actor).reduce((mask, effect) => {
        const key = effect.key || effect.category;
        const category = effect.category || effect.key;
        return mask | (ABNORMAL_MASKS[key] || ABNORMAL_MASKS[category] || 0);
    }, 0);
}

module.exports = {
    BUFF_LIMIT,
    includedInBuffCount,
    DEBUFF_RESERVED_SLOTS,
    SELF_PACKET_LIMIT,
    PARTY_PACKET_LIMIT,
    apply,
    displacedBy,
    remove,
    removeByCategory,
    removeBySkillId,
    remainingMs,
    list,
    packetEffects,
    shortBuff,
    limitPacketEffects,
    activeDebuffs,
    hasDebuff,
    impairments,
    abnormalMask,
    prune
};
