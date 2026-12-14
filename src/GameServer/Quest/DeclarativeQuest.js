const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const QuestNative = require('../../QuestNative');
const BeginnerReward = require('./BeginnerReward');

const currentRandom = () => Math.random();

function validate(definition) {
    if (!definition || typeof definition !== 'object') throw new Error('Invalid quest definition');
    QuestNative.validateDeclarativeJson(JSON.stringify(definition));
}

function resolveNames(refItemIds, refNpcIds) {
    if (!refItemIds.length && !refNpcIds.length) return { itemNames: [], npcNames: [] };
    const cache = invoke('GameServer/DataCache');
    const itemNames = new Array(refItemIds.length);
    for (let i = 0; i < refItemIds.length; i++) {
        const id = refItemIds[i];
        itemNames[i] = {
            id,
            name: ItemTemplateIndex.findStrict(cache?.items, id)?.template?.name || `item ${id}`,
        };
    }
    const npcNames = new Array(refNpcIds.length);
    for (let i = 0; i < refNpcIds.length; i++) {
        const id = refNpcIds[i];
        npcNames[i] = {
            id,
            name: ItemTemplateIndex.findStrict(cache?.npcs, id)?.template?.name || `NPC ${id}`,
        };
    }
    return { itemNames, npcNames };
}

function buildActorCtx(state, needRates = false) {
    const actor = state.session.actor;
    const { itemCounts, unequippedItemCounts } = QuestNative.collectBackpackCounts(actor);
    const rawShots = Number(actor?.fetchNewbieShotsReceived?.() ?? actor?.newbieShotsReceived ?? 0);
    const rawRace = actor?.fetchRace?.() ?? actor?.race;
    const rawClass = actor?.fetchClassId?.() ?? actor?.classId;
    return {
        status: QuestNative.stateStatus(state),
        variables: QuestNative.objectToKv(state.variables),
        level: QuestNative.toFiniteIntOr(actor?.fetchLevel?.() ?? actor?.level, 0),
        race: QuestNative.toExactIntOr(rawRace, -1),
        classId: QuestNative.toExactIntOr(rawClass, -1),
        newbieFlag: QuestNative.toExactNewbieFlag(actor?.fetchNewbie?.() ?? actor?.newbie ?? BeginnerReward.UNKNOWN),
        newbieShotsReceived: Number.isFinite(rawShots) ? Math.max(0, Math.trunc(rawShots)) : 0,
        newbiePolicy: BeginnerReward.policy(),
        questAdenaRate: needRates
            ? QuestNative.normalizeQuestAdenaRate(invoke('GameServer/ProgressionRates').profile().questAdena)
            : 1,
        itemCounts,
        unequippedItemCounts,
    };
}

function wrapNative(native, definition) {
    const refItemIds = native.refItemIds;
    const refNpcIds = native.refNpcIds;
    const resolvedDef = definition || JSON.parse(native.definitionJson());
    const requiredAny = Array.isArray(resolvedDef.requiredAny) ? resolvedDef.requiredAny : [];
    const step = (state, options) => require('./QuestStep').apply(state, options);

    async function executeOutcome(state, outcome, npcForRetalk, retalkDepth = 0) {
        if (outcome.kind === 'none') return null;
        if (outcome.kind === 'html') return outcome.html ?? null;
        if (outcome.kind === 'abort') {
            await step(state, QuestNative.stepToApplyOptions(outcome.step));
            return outcome.html ?? null;
        }
        const prevCond = state.getInt?.('cond');
        await step(state, QuestNative.stepToApplyOptions(outcome.step));
        if (outcome.sound) state.playSound(outcome.sound);
        if (outcome.retalk && npcForRetalk && retalkDepth < 4 && state.getInt?.('cond') !== prevCond) {
            return talkAt(state, npcForRetalk, retalkDepth + 1);
        }
        return outcome.html ?? null;
    }

    async function talkAt(state, npc, retalkDepth) {
        const status = QuestNative.stateStatus(state);
        const ctx = buildActorCtx(state, status === 'started');
        let itemIds = [];
        let npcIds = [];
        if (ctx.status === 'started') {
            itemIds = refItemIds;
            npcIds = refNpcIds;
        } else if (ctx.status !== 'completed' && requiredAny.length) {
            itemIds = requiredAny;
        }
        const { itemNames, npcNames } = resolveNames(itemIds, npcIds);
        const outcome = native.onTalk(ctx, QuestNative.toExactIntOr(npc.fetchSelfId(), -1), itemNames, npcNames, currentRandom);
        return executeOutcome(state, outcome, npc, retalkDepth);
    }

    const quest = {
        id: native.id,
        name: native.name,
        definition: resolvedDef,
        npcs: native.npcs,
        startNpcs: native.startNpcs,
        killNpcs: native.killNpcs,
        eventNpc: (event) => native.eventNpc(String(event)) ?? null,
        canTalk: (state) => native.canTalk(buildActorCtx(state, false)),
        async onEvent(state, event) {
            const ev = String(event);
            const { itemNames, npcNames } = ev === 'quit'
                ? { itemNames: [], npcNames: [] }
                : resolveNames(refItemIds, refNpcIds);
            const outcome = native.onEvent(buildActorCtx(state, true), ev, itemNames, npcNames, currentRandom);
            return executeOutcome(state, outcome, null);
        },
        onTalk: (state, npc) => talkAt(state, npc, 0),
        async onKill(state, npc) {
            const outcome = native.onKill(buildActorCtx(state, false), QuestNative.toExactIntOr(npc.fetchSelfId(), -1), currentRandom);
            await executeOutcome(state, outcome, null);
        },
        async onAbort(state) {
            const abortStep = native.onAbort(buildActorCtx(state, false));
            await step(state, QuestNative.stepToApplyOptions(abortStep));
        },
    };
    return quest;
}

function create(definition) {
    if (!definition || typeof definition !== 'object') throw new Error('Invalid quest definition');
    const native = QuestNative.createJsonDeclarative(JSON.stringify(definition));
    return wrapNative(native, definition);
}

function createBuiltin(id) {
    const native = QuestNative.createBuiltinDeclarative(id);
    return wrapNative(native, null);
}

module.exports = { create, createBuiltin, validate };
