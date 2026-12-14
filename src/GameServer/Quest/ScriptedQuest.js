'use strict';

// Thin host adapter executing pure-safe Rust scripted quests (`crates/l2-quest-core::scripted`).

const QuestNative = require('../../QuestNative');

const currentRandom = () => Math.random();

function collectRelevantCounts(actor, itemIds) {
    if (!itemIds.length) return [];
    const backpack = actor?.backpack;
    if (!backpack) return [];
    if (typeof backpack.fetchItemFromSelfId === 'function') {
        const out = [];
        for (let i = 0; i < itemIds.length; i++) {
            const id = itemIds[i];
            const amt = Number(backpack.fetchItemFromSelfId(id)?.fetchAmount?.() || 0);
            if (Number.isFinite(amt) && amt > 0) out.push({ id, amount: amt });
        }
        return out;
    }
    return QuestNative.collectBackpackCounts(actor).itemCounts;
}

function readFormalCond(session) {
    const questService = invoke('GameServer/Quest/QuestService');
    const q37 = questService.quests?.().find((q) => q.id === 37);
    return q37 ? QuestNative.toFiniteIntOr(questService.stateFor(session, q37)?.getInt?.('cond'), 0) : 0;
}

function buildCtx(state, meta, npc = null) {
    const actor = state?.session?.actor;
    const variables = [];
    for (let i = 0; i < meta.varKeys.length; i++) {
        const key = meta.varKeys[i];
        variables.push({ key, value: QuestNative.toFiniteIntOr(state?.getInt?.(key), 0) });
    }
    return {
        status: QuestNative.stateStatus(state),
        level: QuestNative.toFiniteIntOr(actor?.fetchLevel?.() ?? actor?.level, 0),
        race: QuestNative.toExactIntOr(actor?.fetchRace?.() ?? actor?.race, -1),
        classId: QuestNative.toExactIntOr(actor?.fetchClassId?.() ?? actor?.classId, -1),
        equippedWeaponId: meta.needsEquippedWeapon
            ? QuestNative.toExactIntOr(
                actor?.backpack?.fetchEquippedWeapon?.()?.fetchSelfId?.()
                    ?? actor?.backpack?.fetchPaperdollSelfId?.(7),
                0,
            )
            : 0,
        formalCond: meta.needsFormalCond ? readFormalCond(state?.session) : 0,
        npcIsSpoil: Boolean(npc?.isSpoil?.()),
        variables,
        itemCounts: collectRelevantCounts(actor, meta.relevantItems),
    };
}

async function runOutcome(state, outcome) {
    const actions = outcome.actions;
    if (actions.length) {
        const questService = invoke('GameServer/Quest/QuestService');
        for (let i = 0; i < actions.length; i++) {
            const a = actions[i];
            switch (a.kind) {
                case 'setState':
                    await state.setState(a.status);
                    break;
                case 'setVar':
                    await state.set(a.key, a.intValue);
                    break;
                case 'takeItem': {
                    const ok = a.explicitAmount
                        ? await questService.takeItem(state.session, a.itemId, a.amount)
                        : await questService.takeItem(state.session, a.itemId);
                    if (!ok) {
                        if (a.onFail === 'abort_none') return null;
                        if (a.onFail === 'abort_html') return a.failHtml ?? null;
                    }
                    break;
                }
                case 'giveItem':
                    await questService.giveItem(state.session, a.itemId, a.amount);
                    break;
                case 'rewardAdena':
                    await questService.rewardAdena(state.session, a.amount);
                    break;
                case 'rewardExpSp':
                    await questService.rewardExpSp(state.session, a.exp, a.sp);
                    break;
                case 'playSound':
                    state.playSound(a.sound);
                    break;
                case 'exit':
                    await state.exit(Boolean(a.repeatable));
                    break;
                case 'addSpawn':
                    state.addSpawn(a.npcId);
                    break;
                case 'addRadar':
                    await state.addRadar(a.x, a.y, a.z);
                    break;
                case 'removeRadar':
                    await state.removeRadar(a.x, a.y, a.z);
                    break;
                case 'abandon':
                    await require('./QuestStep').abandon(state, a.questItems);
                    break;
                case 'awardFirstProfession': {
                    const res = await questService.awardFirstProfession(state, a.targetClassId);
                    if (!res.ok) {
                        if (res.reason === 'level' && a.failLevelHtml) {
                            return a.failLevelHtml.replace('{level}', String(res.requiredLevel));
                        }
                        return a.failOtherHtml ?? null;
                    }
                    break;
                }
                default:
                    throw new Error(`Unknown scripted quest action: ${a.kind}`);
            }
        }
    }
    return outcome.html ?? null;
}

const cache = new Map();

function create(id) {
    if (cache.has(id)) return cache.get(id);
    const meta = QuestNative.scriptedMeta(id);
    const quest = {
        id: meta.id,
        name: meta.name,
        npcs: meta.npcs,
        startNpcs: meta.startNpcs,
        eventNpc: (event) => QuestNative.scriptedEventNpc(meta.id, String(event)) ?? null,
        async onEvent(state, event) {
            const outcome = QuestNative.scriptedOnEvent(
                meta.id,
                buildCtx(state, meta, null),
                String(event),
                currentRandom,
            );
            return runOutcome(state, outcome);
        },
        async onTalk(state, npc) {
            const outcome = QuestNative.scriptedOnTalk(
                meta.id,
                buildCtx(state, meta, npc),
                npc?.fetchSelfId?.(),
                currentRandom,
            );
            return runOutcome(state, outcome);
        },
    };
    if (meta.questItems.length) quest.questItems = meta.questItems;
    if (meta.killNpcs.length) quest.killNpcs = meta.killNpcs;
    if (meta.questSpawns.length) quest.questSpawns = meta.questSpawns;
    if (meta.hasCanTalk) {
        quest.canTalk = (state) => QuestNative.scriptedCanTalk(meta.id, buildCtx(state, meta, null));
    }
    if (meta.hasOnKill) {
        quest.onKill = async (state, npc) => {
            const outcome = QuestNative.scriptedOnKill(
                meta.id,
                buildCtx(state, meta, npc),
                npc?.fetchSelfId?.(),
                currentRandom,
            );
            await runOutcome(state, outcome);
        };
    }
    if (meta.hasOnAbort) {
        quest.onAbort = async (state) => {
            const outcome = QuestNative.scriptedOnAbort(meta.id, buildCtx(state, meta, null));
            await runOutcome(state, outcome);
        };
    }
    cache.set(id, quest);
    return quest;
}

module.exports = { create };
