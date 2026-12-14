const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const NpcIndex = require('../World/NpcObjectIndex');
const QuestNative = require('../../QuestNative');

const steps = () => require('./QuestStep');

function resolveNames(itemIds, npcIds) {
    if (!itemIds.length && !npcIds.length) return { itemNames: [], npcNames: [] };
    const cache = invoke('GameServer/DataCache');
    const itemNames = itemIds.map((id) => ({
        id,
        name: ItemTemplateIndex.findStrict(cache?.items, id)?.template?.name || `item ${id}`,
    }));
    const npcNames = npcIds.map((id) => ({
        id,
        name: ItemTemplateIndex.findStrict(cache?.npcs, id)?.template?.name || `NPC ${id}`,
    }));
    return { itemNames, npcNames };
}

function buildCtx(state, meta, needRates = false) {
    const actor = state.session?.actor;
    const held = actor?.backpack?.fetchItems && meta.itemIds.length ? steps().heldItems(state, meta.itemIds) : [];
    const killsRaw = state.get?.('kills', []) ?? [];
    const kills = Array.isArray(killsRaw) ? killsRaw.map((v) => QuestNative.clampU32(v)) : [];
    const questStates = state.session?.questStates;
    return {
        status: QuestNative.stateStatus(state),
        cond: state.getInt?.('cond') ?? 0,
        kills,
        variables: QuestNative.objectToKv(state.variables, 'kills'),
        level: QuestNative.toFiniteIntOr(actor?.fetchLevel?.(), 0),
        questAdenaRate: needRates
            ? QuestNative.normalizeQuestAdenaRate(invoke('GameServer/ProgressionRates').profile().questAdena)
            : 1,
        unequippedCounts: held.map(([id, amount]) => ({ id, amount })),
        prevCompleted: meta.prevId != null && Boolean(questStates?.get(meta.prevId)?.isCompleted()),
        nextStartedOrCompleted: meta.nextId != null && Boolean(
            questStates?.get(meta.nextId)?.isStarted() || questStates?.get(meta.nextId)?.isCompleted()
        ),
    };
}

function create(id) {
    const meta = QuestNative.forestMeta(id);

    function onTalk(state, npc) {
        const ctx = buildCtx(state, meta, false);
        const { itemNames, npcNames } = ctx.status === 'started'
            ? resolveNames(meta.itemIds, meta.killNpcs)
            : { itemNames: [], npcNames: [] };
        return QuestNative.forestOnTalk(id, ctx, npc.fetchSelfId(), itemNames, npcNames) ?? null;
    }

    return {
        id: meta.id,
        name: meta.name,
        npcs: meta.npcs,
        startNpcs: meta.startNpcs,
        killNpcs: meta.killNpcs,
        clientJournal: false,
        canTalk(state, npc) {
            return QuestNative.forestCanTalk(id, buildCtx(state, meta, false), npc.fetchSelfId());
        },
        eventNpc(event) {
            const npcs = QuestNative.forestEventNpcs(id, event);
            if (!npcs.length) return null;
            return npcs.length === 1 && event === 'start' ? npcs[0] : npcs;
        },
        onTalk,
        async onEvent(state, event) {
            const npc = NpcIndex.nearbyTalkNpc(invoke('GameServer/World/World'), state.session);
            if (!npc) return null;
            const ev = String(event);
            const isAbandonFlow = ev === 'confirm_abandon' || ev === 'abandon';
            const { itemNames, npcNames } = isAbandonFlow
                ? { itemNames: [], npcNames: [] }
                : resolveNames(meta.itemIds, meta.killNpcs);
            const outcome = QuestNative.forestOnEvent(
                id,
                buildCtx(state, meta, !isAbandonFlow && ev !== 'start'),
                npc.fetchSelfId(),
                ev,
                itemNames,
                npcNames,
            );
            if (outcome.kind === 'none') return null;
            if (outcome.kind === 'html') return outcome.html ?? null;
            if (outcome.kind === 'abort') {
                await steps().abandon(state);
                return outcome.html ?? null;
            }
            await steps().apply(state, QuestNative.stepToApplyOptions(outcome.step, true));
            if (outcome.sound) state.playSound(outcome.sound);
            return outcome.html ?? null;
        },
        async onKill(state, npc) {
            const outcome = QuestNative.forestOnKill(id, buildCtx(state, meta, false), npc.fetchSelfId());
            if (outcome.kind !== 'step') return;
            await steps().apply(state, QuestNative.stepToApplyOptions(outcome.step, true));
            if (outcome.sound) state.playSound(outcome.sound);
        },
    };
}

module.exports = { create };
