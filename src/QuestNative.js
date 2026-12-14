'use strict';

// Worker-safe thin bridge for pure-safe Rust quest engines (`crates/l2-quest-core`).
// Zero Database / World / BotManager / Network / Global dependencies so it can be
// safely imported by `QuestRegistry.equipmentTools()` inside worker threads.

const NativeAddon = require('./NativeAddon');

const REQUIRED_EXPORTS = [
    'questBeginnerIsEligible',
    'questBeginnerIsMage',
    'questBeginnerFlagForNewChar',
    'questBeginnerPlan',
    'questRegistryEquipmentTools',
    'questRegistryDisabledReason',
    'questExportLowLevelDefsJson',
    'questExportBeginnerDefsJson',
    'questValidateDeclarativeJson',
    'NativeDeclarativeQuest',
    'questForestMeta',
    'questForestEventNpcs',
    'questForestCanTalk',
    'questForestOnTalk',
    'questForestOnEvent',
    'questForestOnKill',
    'questRecipeCapacityMessage',
    'NativeRecipeContract',
    'questThirdProfAssignments',
    'questThirdProfForClass',
    'questThirdProfKillNpcs',
    'questThirdProfReadyToFinish',
    'questThirdProfReadyToFinishForTarget',
    'questThirdProfIsValidEvent',
    'questThirdProfCanTalk',
    'questThirdProfOnTalk',
    'questThirdProfOnEvent',
    'questThirdProfOnKill',
    'questScriptedIds',
    'questScriptedMeta',
    'questScriptedEventNpc',
    'questScriptedCanTalk',
    'questScriptedOnEvent',
    'questScriptedOnTalk',
    'questScriptedOnKill',
    'questScriptedOnAbort',
    'questMidInitWolfQuiz',
    'questMidIds',
    'questMidMeta',
    'questMidEventNpcs',
    'questMidCanTalk',
    'questMidOnEvent',
    'questMidOnTalk',
    'questMidOnKill',
    'questMidOnAbort',
    'questSecondProfIds',
    'questSecondProfMeta',
    'questSecondProfEventNpcs',
    'questSecondProfClientCondition',
    'questSecondProfCanTalk',
    'questSecondProfOnTalk',
    'questSecondProfOnEvent',
    'questSecondProfOnKill',
    'questSecondProfOnAttack',
    'questSecondProfOnSummonDeath',
    'questSecondProfOnSkillSee',
    'questSecondProfOnAbort',
];

const requireAddon = NativeAddon.createRequiredLoader(REQUIRED_EXPORTS);

let cachedLowLevelDefs = null;
let cachedBeginnerDefs = null;

function exportLowLevelDefs() {
    if (!cachedLowLevelDefs) {
        cachedLowLevelDefs = JSON.parse(requireAddon().questExportLowLevelDefsJson());
    }
    return cachedLowLevelDefs;
}

function exportBeginnerDefs() {
    if (!cachedBeginnerDefs) {
        cachedBeginnerDefs = JSON.parse(requireAddon().questExportBeginnerDefsJson());
    }
    return cachedBeginnerDefs;
}

function stateStatus(state) {
    if (state?.isCompleted?.()) return 'completed';
    if (state?.isStarted?.()) return 'started';
    return String(state?.state || 'created');
}

function kvToObject(entries, decodeKillsArray = false) {
    const out = {};
    for (let i = 0; i < entries.length; i++) {
        const { key, value } = entries[i];
        if (decodeKillsArray && key === 'kills_json') {
            out.kills = JSON.parse(value);
        } else {
            out[key] = value;
        }
    }
    return out;
}

function objectToKv(vars, skipKey = null) {
    const out = [];
    if (!vars || typeof vars !== 'object') return out;
    for (const [key, value] of Object.entries(vars)) {
        if (key === skipKey || value === undefined || value === null) continue;
        out.push({ key, value: typeof value === 'string' ? value : String(value) });
    }
    return out;
}

function pairsFromStep(items) {
    const out = new Array(items.length);
    for (let i = 0; i < items.length; i++) {
        out[i] = [items[i].id, items[i].amount];
    }
    return out;
}

function stepToApplyOptions(step, decodeKillsArray = false) {
    const opts = {
        takes: pairsFromStep(step.takes),
        gives: pairsFromStep(step.gives),
        exp: step.exp,
        sp: step.sp,
        status: step.status,
        variables: kvToObject(step.variables, decodeKillsArray),
    };
    if (step.beginnerReceived !== undefined && step.beginnerReceived !== null) {
        opts.beginner = { received: step.beginnerReceived };
    }
    return opts;
}

function toExactIntOr(raw, fallback = -1) {
    if (raw === undefined || raw === null) return fallback;
    const n = Number(raw);
    return Number.isInteger(n) && (n | 0) === n ? n : fallback;
}

function toFiniteIntOr(raw, fallback = 0) {
    if (raw === undefined || raw === null) return fallback;
    const n = Number(raw);
    if (!Number.isFinite(n)) return fallback;
    return Math.max(-2147483648, Math.min(2147483647, Math.trunc(n)));
}

function toExactNewbieFlag(raw) {
    const n = Number(raw);
    if (n === 1) return 1;
    if (n === 0) return 0;
    return -1;
}

function normalizeQuestAdenaRate(raw) {
    const rate = Number(raw);
    return Number.isFinite(rate) && rate >= 0 ? rate : 1;
}

function clampU32(value) {
    const n = Number(value);
    if (!Number.isFinite(n) || n <= 0) return 0;
    return Math.min(0xFFFFFFFF, Math.trunc(n));
}

function collectBackpackCounts(actor) {
    const all = new Map();
    const unequipped = new Map();
    const items = actor?.backpack?.fetchItems?.() || [];
    for (let i = 0; i < items.length; i++) {
        const item = items[i];
        const id = Number(item.fetchSelfId());
        const amt = Number(item.fetchAmount());
        if (!Number.isInteger(id) || !Number.isFinite(amt) || amt <= 0) continue;
        all.set(id, (all.get(id) || 0) + amt);
        if (!item.fetchEquipped?.()) {
            unequipped.set(id, (unequipped.get(id) || 0) + amt);
        }
    }
    const itemCounts = [];
    for (const [id, amount] of all) itemCounts.push({ id, amount });
    const unequippedItemCounts = [];
    for (const [id, amount] of unequipped) unequippedItemCounts.push({ id, amount });
    return { itemCounts, unequippedItemCounts };
}

module.exports = {
    requireAddon,
    exportLowLevelDefs,
    exportBeginnerDefs,
    stateStatus,
    kvToObject,
    objectToKv,
    stepToApplyOptions,
    toExactIntOr,
    toFiniteIntOr,
    toExactNewbieFlag,
    normalizeQuestAdenaRate,
    clampU32,
    collectBackpackCounts,
    beginnerIsEligible: (policy, flag) =>
        requireAddon().questBeginnerIsEligible(String(policy), toExactNewbieFlag(flag)),
    beginnerIsMage: (classId, race, orcUsesSoulshots) =>
        requireAddon().questBeginnerIsMage(
            toExactIntOr(classId, -1),
            toExactIntOr(race, -1),
            Boolean(orcUsesSoulshots),
        ),
    beginnerFlagForNewChar: (policy, count) =>
        requireAddon().questBeginnerFlagForNewChar(String(policy), Number(count)),
    beginnerPlan: (policy, newbieFlag, race, classId, shotsReceived, threshold, soulshots, spiritshots, orcUsesSoulshots) =>
        requireAddon().questBeginnerPlan(
            String(policy),
            toExactNewbieFlag(newbieFlag),
            toExactIntOr(race, -1),
            toExactIntOr(classId, -1),
            toFiniteIntOr(shotsReceived, 0),
            toFiniteIntOr(threshold, 0),
            toFiniteIntOr(soulshots, 0),
            toFiniteIntOr(spiritshots, 0),
            Boolean(orcUsesSoulshots),
        ),
    equipmentTools: (activeIds) => requireAddon().questRegistryEquipmentTools(activeIds),
    disabledReason: (questId) => requireAddon().questRegistryDisabledReason(questId),
    validateDeclarativeJson: (json) => requireAddon().questValidateDeclarativeJson(json),
    createBuiltinDeclarative: (id) => requireAddon().NativeDeclarativeQuest.fromBuiltin(id),
    createJsonDeclarative: (json) => requireAddon().NativeDeclarativeQuest.fromJson(json),
    forestMeta: (id) => requireAddon().questForestMeta(id),
    forestEventNpcs: (id, event) => requireAddon().questForestEventNpcs(id, String(event)),
    forestCanTalk: (id, ctx, npcId) => requireAddon().questForestCanTalk(id, ctx, toExactIntOr(npcId, -1)),
    forestOnTalk: (id, ctx, npcId, itemNames, npcNames) =>
        requireAddon().questForestOnTalk(id, ctx, toExactIntOr(npcId, -1), itemNames, npcNames),
    forestOnEvent: (id, ctx, npcId, event, itemNames, npcNames) =>
        requireAddon().questForestOnEvent(id, ctx, toExactIntOr(npcId, -1), String(event), itemNames, npcNames),
    forestOnKill: (id, ctx, targetNpcId) =>
        requireAddon().questForestOnKill(id, ctx, toExactIntOr(targetNpcId, -1)),
    recipeCapacityMessage: (code) => requireAddon().questRecipeCapacityMessage(String(code)),
    createRecipeContract: (def) => new (requireAddon().NativeRecipeContract)(def),
    thirdProfAssignments: () => requireAddon().questThirdProfAssignments(),
    thirdProfForClass: (parentClassId) => requireAddon().questThirdProfForClass(toExactIntOr(parentClassId, -1)),
    thirdProfKillNpcs: () => requireAddon().questThirdProfKillNpcs(),
    thirdProfReadyToFinish: (parentClassId, targetClassId, cond, kills) =>
        requireAddon().questThirdProfReadyToFinish(
            toExactIntOr(parentClassId, -1),
            toExactIntOr(targetClassId, -1),
            toExactIntOr(cond, -1),
            toExactIntOr(kills, -1),
        ),
    thirdProfReadyToFinishForTarget: (routeClassId, targetClassId, cond, kills) =>
        requireAddon().questThirdProfReadyToFinishForTarget(
            toExactIntOr(routeClassId, -1),
            toExactIntOr(targetClassId, -1),
            toExactIntOr(cond, -1),
            toExactIntOr(kills, -1),
        ),
    thirdProfIsValidEvent: (event) => requireAddon().questThirdProfIsValidEvent(String(event)),
    thirdProfCanTalk: (ctx) => requireAddon().questThirdProfCanTalk(ctx),
    thirdProfOnTalk: (ctx, npcNames) => requireAddon().questThirdProfOnTalk(ctx, npcNames),
    thirdProfOnEvent: (ctx, event, npcNames) => requireAddon().questThirdProfOnEvent(ctx, String(event), npcNames),
    thirdProfOnKill: (ctx, targetNpcId) => requireAddon().questThirdProfOnKill(ctx, toExactIntOr(targetNpcId, -1)),
    scriptedIds: () => requireAddon().questScriptedIds(),
    scriptedMeta: (id) => requireAddon().questScriptedMeta(toExactIntOr(id, -1)),
    scriptedEventNpc: (id, event) => requireAddon().questScriptedEventNpc(toExactIntOr(id, -1), String(event)),
    scriptedCanTalk: (id, ctx) => requireAddon().questScriptedCanTalk(toExactIntOr(id, -1), ctx),
    scriptedOnEvent: (id, ctx, event, rng) =>
        requireAddon().questScriptedOnEvent(toExactIntOr(id, -1), ctx, String(event), rng),
    scriptedOnTalk: (id, ctx, npcId, rng) =>
        requireAddon().questScriptedOnTalk(toExactIntOr(id, -1), ctx, toExactIntOr(npcId, -1), rng),
    scriptedOnKill: (id, ctx, npcId, rng) =>
        requireAddon().questScriptedOnKill(toExactIntOr(id, -1), ctx, toExactIntOr(npcId, -1), rng),
    scriptedOnAbort: (id, ctx) => requireAddon().questScriptedOnAbort(toExactIntOr(id, -1), ctx),
    midInitWolfQuiz: (rawJson) => requireAddon().questMidInitWolfQuiz(String(rawJson)),
    midIds: () => requireAddon().questMidIds(),
    midMeta: (id) => requireAddon().questMidMeta(toExactIntOr(id, -1)),
    midEventNpcs: (id, event) => requireAddon().questMidEventNpcs(toExactIntOr(id, -1), String(event)),
    midCanTalk: (id, ctx) => requireAddon().questMidCanTalk(toExactIntOr(id, -1), ctx),
    midOnEvent: (id, ctx, event, rng) =>
        requireAddon().questMidOnEvent(toExactIntOr(id, -1), ctx, String(event), rng),
    midOnTalk: (id, ctx, npcId, rng) =>
        requireAddon().questMidOnTalk(toExactIntOr(id, -1), ctx, toExactIntOr(npcId, -1), rng),
    midOnKill: (id, ctx, npcId, rng) =>
        requireAddon().questMidOnKill(toExactIntOr(id, -1), ctx, toExactIntOr(npcId, -1), rng),
    midOnAbort: (id, ctx) => requireAddon().questMidOnAbort(toExactIntOr(id, -1), ctx),
    secondProfIds: () => requireAddon().questSecondProfIds(),
    secondProfMeta: (id) => requireAddon().questSecondProfMeta(toExactIntOr(id, -1)),
    secondProfEventNpcs: (id, event) =>
        requireAddon().questSecondProfEventNpcs(toExactIntOr(id, -1), String(event)),
    secondProfClientCondition: (id, ctx) =>
        requireAddon().questSecondProfClientCondition(toExactIntOr(id, -1), ctx),
    secondProfCanTalk: (id, ctx) =>
        requireAddon().questSecondProfCanTalk(toExactIntOr(id, -1), ctx),
    secondProfOnTalk: (id, ctx, itemNames, npcNames) =>
        requireAddon().questSecondProfOnTalk(toExactIntOr(id, -1), ctx, itemNames, npcNames),
    secondProfOnEvent: (id, ctx, event, itemNames, npcNames, rng) =>
        requireAddon().questSecondProfOnEvent(
            toExactIntOr(id, -1),
            ctx,
            String(event),
            itemNames,
            npcNames,
            rng,
        ),
    secondProfOnKill: (id, ctx, rng) =>
        requireAddon().questSecondProfOnKill(toExactIntOr(id, -1), ctx, rng),
    secondProfOnAttack: (id, ctx, rng) =>
        requireAddon().questSecondProfOnAttack(toExactIntOr(id, -1), ctx, rng),
    secondProfOnSummonDeath: (id, ctx) =>
        requireAddon().questSecondProfOnSummonDeath(toExactIntOr(id, -1), ctx),
    secondProfOnSkillSee: (id, ctx) =>
        requireAddon().questSecondProfOnSkillSee(toExactIntOr(id, -1), ctx),
    secondProfOnAbort: (id, ctx) =>
        requireAddon().questSecondProfOnAbort(toExactIntOr(id, -1), ctx),
};
