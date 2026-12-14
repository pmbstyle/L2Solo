const { contracts } = require('../Items/RecipeFieldContracts');
const InventoryMutations = require('../Inventory/InventoryMutationQueue');
const PickupCapacity = require('../Inventory/PickupCapacity');
const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const NpcIndex = require('../World/NpcObjectIndex');
const QuestNative = require('../../QuestNative');

const currentRandom = () => Math.random();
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

function create(id) {
    const row = contracts.find((c) => c.id === id);
    const { name, npc, level, brief, hunts, pools, rewardIds, partyKillCredit, requiresContractId } = row;
    const nextContract = contracts.find((c) => c.requiresContractId === id) || null;
    const killNpcs = [...new Set(hunts.flatMap((hunt) => hunt.targets))];
    const native = QuestNative.createRecipeContract({
        id,
        name,
        npc,
        level,
        brief,
        partyKillCredit: Boolean(partyKillCredit),
        requiresContractId: requiresContractId ?? undefined,
        hunts: hunts.map((h) => ({ name: h.name, targets: h.targets, count: h.count })),
        pools: pools.map((p) => ({ name: p.name ?? undefined, recipes: p.recipes })),
        rewardIds,
        nextContract: nextContract ? { id: nextContract.id, name: nextContract.name, level: nextContract.level } : undefined,
    });

    function buildCtx(state) {
        const killsRaw = state.get('kills', []);
        const kills = Array.isArray(killsRaw) ? killsRaw.map((v) => QuestNative.clampU32(v)) : [];
        return {
            status: QuestNative.stateStatus(state),
            kills,
            rewardId: state.getInt('rewardId'),
            completedOnce: state.get('completedOnce') === '1',
            variables: QuestNative.objectToKv(state.variables, 'kills'),
            level: QuestNative.toFiniteIntOr(state.session?.actor?.fetchLevel?.(), 0),
            requiredContractCompletedOnce: requiresContractId != null
                && state.session?.questStates?.get(requiresContractId)?.get('completedOnce') === '1',
        };
    }

    const onAbort = (state) => {
        const abortStep = native.onAbort(buildCtx(state));
        return steps().abandon(state, [], QuestNative.kvToObject(abortStep.variables));
    };

    function onTalk(state) {
        const ctx = buildCtx(state);
        const items = ctx.status === 'started' && ctx.rewardId ? [ctx.rewardId] : [];
        const npcs = ctx.status === 'started' && !ctx.rewardId ? killNpcs : [];
        const { itemNames, npcNames } = resolveNames(items, npcs);
        return native.onTalk(ctx, itemNames, npcNames);
    }

    async function claim(state) {
        if (!state.isStarted()) return null;
        const recipeId = state.getInt('rewardId');
        if (!rewardIds.includes(recipeId)) return null;
        const { session } = state;
        const { actor, activeNpcTalk } = session;
        const stillTalking = () => session.actor === actor && !session.characterLeaving && session.activeNpcTalk === activeNpcTalk;
        const pendingHtml = (msg = '') => native.pendingPage(recipeId, msg, resolveNames([recipeId], []).itemNames);

        return InventoryMutations.run(actor.backpack, async () => {
            if (!state.isStarted() || state.getInt('rewardId') !== recipeId || !stillTalking() || !NpcIndex.nearbyTalkNpc(invoke('GameServer/World/World'), session)) return null;
            const reservation = PickupCapacity.reserve(actor, recipeId, 1, {});
            if (reservation.reason) {
                return pendingHtml(QuestNative.recipeCapacityMessage(`quest_reward_${reservation.reason}`) || '');
            }
            const kept = state.get('completedOnce') === '1' ? { completedOnce: '1' } : {};
            try {
                await steps().apply(state, {
                    gives: [[recipeId, 1]],
                    status: 'created',
                    variables: nextContract ? { completedOnce: '1' } : kept,
                    checkCapacity: true,
                });
            } catch (error) {
                const capMsg = QuestNative.recipeCapacityMessage(error.message);
                if (capMsg) return stillTalking() ? pendingHtml(capMsg) : null;
                throw error;
            } finally {
                reservation.release();
            }
            if (!stillTalking()) return null;
            state.playSound('ItemSound.quest_finish');
            return native.postClaimPage(recipeId, Math.trunc(Number(actor.fetchLevel()) || 0), resolveNames([recipeId], []).itemNames);
        });
    }

    return {
        id,
        name,
        npcs: [npc],
        startNpcs: [npc],
        killNpcs,
        partyKillCredit,
        clientJournal: false,
        canTalk: (state) => native.canTalk(buildCtx(state)),
        eventNpc: (event) => native.eventNpc(String(event)) ?? null,
        onTalk,
        onAbort,
        async onEvent(state, event) {
            if (!NpcIndex.nearbyTalkNpc(invoke('GameServer/World/World'), state.session)) return null;
            const ev = String(event);
            if (ev === 'claim') return state.isStarted() ? claim(state) : null;
            const ctx = buildCtx(state);
            const needItems = ev.startsWith('reward_') && ctx.status === 'started' ? rewardIds : [];
            const needNpcs = ev === 'start' && ctx.status !== 'started' ? killNpcs : [];
            const { itemNames, npcNames } = resolveNames(needItems, needNpcs);
            const outcome = native.onEvent(ctx, ev, itemNames, npcNames, currentRandom);
            if (outcome.kind === 'none') return null;
            if (outcome.kind === 'html') return outcome.html ?? null;
            if (outcome.kind === 'abort') {
                await onAbort(state);
                return outcome.html ?? null;
            }
            await steps().apply(state, QuestNative.stepToApplyOptions(outcome.step, true));
            if (outcome.sound) state.playSound(outcome.sound);
            return outcome.html ?? null;
        },
        async onKill(state, target) {
            const outcome = native.onKill(buildCtx(state), QuestNative.toExactIntOr(target.fetchSelfId(), -1));
            if (outcome.kind !== 'step') return;
            await steps().apply(state, QuestNative.stepToApplyOptions(outcome.step, true));
            if (outcome.sound) state.playSound(outcome.sound);
        },
    };
}

module.exports = { create };
