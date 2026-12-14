'use strict';

// Thin host adapter for pure-safe Rust mid/high & wolf pet quests (`crates/l2-quest-core::mid_quest`).

const fs = require('fs');
const path = require('path');
const QuestNative = require('../../QuestNative');
const NpcIndex = require('../World/NpcObjectIndex');

const PENITENT_MANACLES = 4425;
const SIN_EATER_NPC = 12564;
const currentRandom = () => Math.random();
const steps = () => require('./QuestStep');

let wolfQuizLoaded = false;
function ensureWolfQuizLoaded() {
    if (wolfQuizLoaded) return;
    const raw = fs.readFileSync(path.join(__dirname, '../../../data/Pets/c4-wolf-quiz.json'), 'utf8');
    QuestNative.midInitWolfQuiz(raw);
    wolfQuizLoaded = true;
}

function collectCounts(actor, fallbackIds) {
    const backpack = actor?.backpack;
    if (!backpack) return [];
    if (typeof backpack.fetchItems === 'function') {
        return QuestNative.collectBackpackCounts(actor).itemCounts;
    }
    if (typeof backpack.fetchItemFromSelfId === 'function' && fallbackIds.length) {
        const out = [];
        for (let i = 0; i < fallbackIds.length; i++) {
            const id = fallbackIds[i];
            const amt = Number(backpack.fetchItemFromSelfId(id)?.fetchAmount?.() || 0);
            if (Number.isFinite(amt) && amt > 0) out.push({ id, amount: amt });
        }
        return out;
    }
    return [];
}

function findOwnedSpawns(state, meta) {
    const actorId = Number(state?.session?.actor?.fetchId?.());
    if (!Number.isFinite(actorId) || !meta.questSpawns.length) return [];
    const world = invoke('GameServer/World/World');
    const out = [];
    for (let i = 0; i < meta.questSpawns.length; i++) {
        const sid = meta.questSpawns[i];
        const candidates = NpcIndex.ofTemplate(world, sid);
        for (const npc of candidates) {
            if (
                Number(npc?.questSpawn?.ownerId) === actorId
                && Number(npc?.questSpawn?.questId) === meta.id
            ) {
                out.push(sid);
                break;
            }
        }
    }
    return out;
}

function findOwnedSpawnObj(state, questId, selfId) {
    const actorId = Number(state?.session?.actor?.fetchId?.());
    if (!Number.isFinite(actorId)) return null;
    const world = invoke('GameServer/World/World');
    const candidates = NpcIndex.ofTemplate(world, selfId);
    for (const npc of candidates) {
        if (
            Number(npc?.fetchSelfId?.()) === selfId
            && Number(npc?.questSpawn?.ownerId) === actorId
            && Number(npc?.questSpawn?.questId) === questId
        ) {
            return npc;
        }
    }
    return null;
}

function sinEaterInfo(actor) {
    let level = 0;
    const items = actor?.backpack?.fetchItems?.() || [];
    for (let i = 0; i < items.length; i++) {
        if (Number(items[i]?.fetchSelfId?.()) === PENITENT_MANACLES) {
            level = QuestNative.toFiniteIntOr(items[i]?.fetchPetData?.()?.level, 0);
            break;
        }
    }
    const summoned = Number(actor?.pet?.fetchSelfId?.()) === SIN_EATER_NPC;
    return { level, summoned };
}

function buildCanTalkCtx(state) {
    const actor = state?.session?.actor;
    return {
        status: QuestNative.stateStatus(state),
        variables: [],
        level: QuestNative.toFiniteIntOr(actor?.fetchLevel?.() ?? actor?.level, 0),
        race: QuestNative.toExactIntOr(actor?.fetchRace?.() ?? actor?.race, -1),
        classId: QuestNative.toExactIntOr(actor?.fetchClassId?.() ?? actor?.classId, -1),
        pkCount: 0,
        sinEaterLevel: 0,
        sinEaterSummoned: false,
        activeQuestCount: 0,
        activeNpcTalkId: -1,
        killNpcLevel: 0,
        questAdenaRate: 1,
        ownedSpawns: [],
        itemCounts: [],
    };
}

function buildCtx(state, meta, { needRates = false, needTalkNpc = false, needOwnedSpawns = false, killNpc = null } = {}) {
    const session = state?.session;
    const actor = session?.actor;
    let activeNpcTalkId = -1;
    if (needTalkNpc) {
        if (meta.needsNearbyTalkNpc) {
            const nearby = NpcIndex.nearbyTalkNpc(invoke('GameServer/World/World'), session);
            activeNpcTalkId = QuestNative.toExactIntOr(nearby?.fetchSelfId?.(), -1);
        } else if (meta.needsActiveNpcTalk) {
            activeNpcTalkId = QuestNative.toExactIntOr(session?.activeNpcTalk?.selfId, -1);
        }
    }
    const pkCount = meta.needsPkAndSinEater ? QuestNative.toFiniteIntOr(actor?.fetchPk?.(), 0) : 0;
    const se = meta.needsPkAndSinEater ? sinEaterInfo(actor) : { level: 0, summoned: false };
    const activeQuestCount = meta.needsActiveQuestCount
        ? QuestNative.toFiniteIntOr(invoke('GameServer/Quest/QuestService').active(session)?.length, 0)
        : 0;
    const questAdenaRate = needRates && meta.needsAdenaRate
        ? QuestNative.normalizeQuestAdenaRate(invoke('GameServer/ProgressionRates').profile().questAdena)
        : 1;
    return {
        status: QuestNative.stateStatus(state),
        variables: QuestNative.objectToKv(state?.variables),
        level: QuestNative.toFiniteIntOr(actor?.fetchLevel?.() ?? actor?.level, 0),
        race: QuestNative.toExactIntOr(actor?.fetchRace?.() ?? actor?.race, -1),
        classId: QuestNative.toExactIntOr(actor?.fetchClassId?.() ?? actor?.classId, -1),
        pkCount,
        sinEaterLevel: se.level,
        sinEaterSummoned: se.summoned,
        activeQuestCount,
        activeNpcTalkId,
        killNpcLevel: QuestNative.toFiniteIntOr(killNpc?.fetchLevel?.(), 0),
        questAdenaRate,
        ownedSpawns: needOwnedSpawns && meta.needsOwnedSpawns ? findOwnedSpawns(state, meta) : [],
        itemCounts: collectCounts(actor, meta.questItems),
    };
}

async function runOutcome(state, meta, outcome, killNpc = null) {
    const actions = outcome.actions;
    for (let i = 0; i < actions.length; i++) {
        const a = actions[i];
        switch (a.kind) {
            case 'applyStep': {
                const s = a.step;
                const opts = {
                    takes: s.takes.map((x) => [x.id, x.amount]),
                    gives: s.gives.map((x) => [x.id, x.amount]),
                    exp: s.exp,
                    sp: s.sp,
                    status: s.status,
                    variables: s.preserveLiveVars ? { ...state.variables } : QuestNative.kvToObject(s.variables),
                };
                if (s.pkExpected !== undefined && s.pkExpected !== null && s.pkNext !== undefined && s.pkNext !== null) {
                    opts.pk = { expected: s.pkExpected, next: s.pkNext };
                }
                await steps().apply(state, opts);
                break;
            }
            case 'abandon':
                await steps().abandon(state, a.questItems);
                break;
            case 'setState':
                await state.setState(a.status);
                break;
            case 'setVar':
                await state.set(a.key, a.intValue !== undefined && a.intValue !== null ? a.intValue : a.strValue);
                break;
            case 'giveItem':
                await invoke('GameServer/Quest/QuestService').giveItem(state.session, a.itemId, a.amount);
                break;
            case 'giveQuestDrop': {
                const qs = invoke('GameServer/Quest/QuestService');
                const backpack = state.session?.actor?.backpack;
                const current = typeof backpack?.fetchItemFromSelfId === 'function'
                    ? Number(backpack.fetchItemFromSelfId(a.itemId)?.fetchAmount?.() || 0)
                    : Number(
                        (backpack?.fetchItems?.() || [])
                            .filter((item) => Number(item?.fetchSelfId?.()) === a.itemId)
                            .reduce((sum, item) => sum + Number(item?.fetchAmount?.() || 0), 0),
                    );
                const amount = qs.questDropAmount(a.amount, a.limit, current);
                if (amount > 0) await qs.giveItem(state.session, a.itemId, amount);
                break;
            }
            case 'takeItem': {
                const ok = await invoke('GameServer/Quest/QuestService').takeItem(state.session, a.itemId, a.amount);
                if (!ok && a.abortOnFail) return null;
                break;
            }
            case 'completeWolfQuest':
                await invoke('GameServer/Quest/QuestService').completeWolfQuest(state);
                break;
            case 'playSound':
                state.playSound(a.sound);
                break;
            case 'spawnAtNpc': {
                const opts = {
                    locX: killNpc?.fetchLocX?.(),
                    locY: killNpc?.fetchLocY?.(),
                    locZ: killNpc?.fetchLocZ?.(),
                    head: killNpc?.fetchHead?.() ?? 0,
                };
                if (a.despawnDelay > 0) opts.despawnDelay = a.despawnDelay;
                const spawned = state.addSpawn(a.npcId, opts);
                spawned?.questSpawn?.timer?.unref?.();
                break;
            }
            case 'spawnAtActor': {
                const actor = state.session.actor;
                const spawned = invoke('GameServer/World/World').spawnQuestNpc({
                    selfId: a.npcId,
                    locX: actor.fetchLocX?.(),
                    locY: actor.fetchLocY?.(),
                    locZ: actor.fetchLocZ?.(),
                    head: actor.fetchHead?.() ?? 0,
                    ownerId: actor.fetchId(),
                    questId: meta.id,
                    despawnDelay: a.despawnDelay,
                });
                spawned?.questSpawn?.timer?.unref?.();
                break;
            }
            case 'despawnOwned': {
                const target = findOwnedSpawnObj(state, meta.id, a.npcId);
                if (target) invoke('GameServer/World/World').despawnQuestNpc(target, state.session);
                break;
            }
            case 'teleport':
                invoke('GameServer/Actor/Generics/TeleportTo')(
                    state.session,
                    state.session.actor,
                    { locX: a.x, locY: a.y, locZ: a.z },
                );
                break;
            default:
                throw new Error(`Unknown mid quest action: ${a.kind}`);
        }
    }
    return outcome.html ?? null;
}

const cache = new Map();

function create(id) {
    if (cache.has(id)) return cache.get(id);
    if (id === 419) ensureWolfQuizLoaded();
    const meta = QuestNative.midMeta(id);
    const quest = {
        id: meta.id,
        name: meta.name,
        npcs: meta.npcs,
        startNpcs: meta.startNpcs,
        eventNpc: (event) => {
            const r = QuestNative.midEventNpcs(meta.id, String(event));
            if (r.kind === 'one') return r.single;
            if (r.kind === 'many') return r.many;
            return null;
        },
        canTalk: (state) => QuestNative.midCanTalk(meta.id, buildCanTalkCtx(state)),
        async onEvent(state, event) {
            const outcome = QuestNative.midOnEvent(
                meta.id,
                buildCtx(state, meta, { needRates: true, needTalkNpc: true, needOwnedSpawns: true }),
                String(event),
                currentRandom,
            );
            return runOutcome(state, meta, outcome, null);
        },
        async onTalk(state, npc) {
            const outcome = QuestNative.midOnTalk(
                meta.id,
                buildCtx(state, meta, { needRates: true, needOwnedSpawns: true }),
                npc?.fetchSelfId?.(),
                currentRandom,
            );
            return runOutcome(state, meta, outcome, null);
        },
    };
    if (meta.questItems.length) quest.questItems = meta.questItems;
    if (meta.killNpcs.length) quest.killNpcs = meta.killNpcs;
    if (meta.questSpawns.length) quest.questSpawns = meta.questSpawns;
    if (meta.hasOnKill) {
        quest.onKill = async (state, npc) => {
            const outcome = QuestNative.midOnKill(
                meta.id,
                buildCtx(state, meta, { needRates: meta.needsAdenaRate, killNpc: npc }),
                npc?.fetchSelfId?.(),
                currentRandom,
            );
            await runOutcome(state, meta, outcome, npc);
        };
    }
    if (meta.hasOnAbort) {
        quest.onAbort = async (state) => {
            const outcome = QuestNative.midOnAbort(meta.id, buildCtx(state, meta, { needRates: false }));
            await runOutcome(state, meta, outcome, null);
        };
    }
    cache.set(id, quest);
    return quest;
}

module.exports = { create };
