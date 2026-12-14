'use strict';

// Thin, worker-safe host adapter for pure-safe Rust C4 second-profession trials
// (`Q211..Q233`) and Little Wing pet quests (`Q420`, `Q421`).

const QuestNative = require('../../QuestNative');
const NpcIndex = require('../World/NpcObjectIndex');

const currentRandom = () => Math.random();
const helper = () => require('./SecondProfessionQuest');
const petHelper = () => require('../Pets/PetQuest');

// Preserved metadata exports used by `tests/test_pet_progression.js`.
const Q420_DRAGONS = [
    { npc: 7748, name: 'Exarion', mob: 580, prey: 'Leto Lizardman Warriors', scale: 3822, egg: 3823 },
    { npc: 7749, name: 'Zwov', mob: 233, prey: 'Marsh Spiders', scale: 3824, egg: 3825 },
    { npc: 7750, name: 'Kalibran', mob: 551, prey: 'Road Scavengers', scale: 3826, egg: 3827 },
    { npc: 7751, name: 'Suzet', mob: 270, prey: 'Breka Orc Overlords', scale: 3828, egg: 3829 },
    { npc: 7752, name: 'Shamhai', mob: 202, prey: 'Dead Seekers', scale: 3830, egg: 3831 },
];
const q420Materials = (deluxe) => (deluxe
    ? [[1870, 10], [1871, 10], [2131, 1], [1873, 5], [1875, 1], [3820, 20], [3819, 1]]
    : [[1870, 10], [1871, 10], [2130, 1], [1873, 3], [3820, 10], [3818, 1]]);
const Q421_TREES = [5185, 5186, 5187, 5188];

// Per-NPC Spoil receipt tracking for Q216 (`onSkillSee`).
const spoilSeen = new WeakMap();

function q421Hatchling(state, requireNearby = true) {
    const actor = state?.session?.actor;
    const pet = actor?.pet;
    if (
        !actor
        || actor.fetchLevel() < 45
        || !pet
        || ![12311, 12312, 12313].includes(pet.fetchSelfId())
        || pet.fetchLevel() < 55
        || pet.state?.fetchDead?.()
        || pet.evolving
        || pet.ownerTeleport
        || actor.fetchMounted?.()
        || actor.mounted
    ) {
        return null;
    }
    if (
        requireNearby
        && Math.hypot(
            pet.fetchLocX() - actor.fetchLocX(),
            pet.fetchLocY() - actor.fetchLocY(),
            pet.fetchLocZ() - actor.fetchLocZ(),
        ) > 100
    ) {
        return null;
    }
    if (state.isStarted() && state.getInt('controlId') !== pet.fetchPetControlItemObjectId()) {
        return null;
    }
    return pet;
}

function actorCoordsOf(actor) {
    const x = Number(actor?.fetchLocX?.() ?? actor?.locX ?? 0);
    const y = Number(actor?.fetchLocY?.() ?? actor?.locY ?? 0);
    const z = Number(actor?.fetchLocZ?.() ?? actor?.locZ ?? 0);
    return [
        Number.isFinite(x) ? Math.trunc(x) : 0,
        Number.isFinite(y) ? Math.trunc(y) : 0,
        Number.isFinite(z) ? Math.trunc(z) : 0,
    ];
}

function npcCoordsOf(npc) {
    if (!npc) return undefined;
    const vals = [npc.fetchLocX?.(), npc.fetchLocY?.(), npc.fetchLocZ?.()].map(Number);
    if (!vals.every(Number.isFinite)) return undefined;
    return [Math.trunc(vals[0]), Math.trunc(vals[1]), Math.trunc(vals[2])];
}

function hasLivingPersonalSpawn(state, questId, spawnSelfId) {
    if (!spawnSelfId) return false;
    const actorId = Number(state?.session?.actor?.fetchId?.());
    if (!Number.isFinite(actorId)) return false;
    const world = invoke('GameServer/World/World');
    const candidates = NpcIndex.ofTemplate(world, spawnSelfId);
    for (const npc of candidates) {
        if (
            Number(npc?.questSpawn?.ownerId) === actorId
            && Number(npc?.questSpawn?.questId) === questId
            && Number(npc?.fetchSelfId?.()) === spawnSelfId
            && !npc.isDead?.()
        ) {
            return true;
        }
    }
    return false;
}

function collectTrialCounts(actor, meta) {
    const backpack = actor?.backpack;
    if (!backpack) return [];
    if (meta.isPetQuest && typeof backpack.fetchItemFromSelfId === 'function' && typeof backpack.fetchItems !== 'function') {
        const out = [];
        const ids = meta.questItems;
        for (let i = 0; i < ids.length; i++) {
            const id = ids[i];
            const amt = Number(backpack.fetchItemFromSelfId(id)?.fetchAmount?.() || 0);
            if (Number.isFinite(amt) && amt > 0) out.push({ id, amount: amt });
        }
        return out;
    }
    const items = backpack.fetchItems?.() || [];
    const allowEquipped = meta.equippedQuestItems.length ? new Set(meta.equippedQuestItems) : null;
    const totals = new Map();
    for (let i = 0; i < items.length; i++) {
        const item = items[i];
        const id = Number(item.fetchSelfId());
        const amt = Number(item.fetchAmount());
        if (!Number.isInteger(id) || !Number.isFinite(amt) || amt <= 0) continue;
        if (!meta.isPetQuest && item.fetchEquipped?.() && !(allowEquipped && allowEquipped.has(id))) {
            continue;
        }
        totals.set(id, (totals.get(id) || 0) + amt);
    }
    const out = [];
    for (const [id, amount] of totals) out.push({ id, amount });
    return out;
}

function collectNames(meta) {
    if (!meta.needsNames) return { itemNames: [], npcNames: [] };
    const H = helper();
    const seenItems = new Set();
    const itemNames = [];
    const pushItem = (id) => {
        if (seenItems.has(id)) return;
        seenItems.add(id);
        itemNames.push({ id, name: H.itemName(id) });
    };
    for (let i = 0; i < meta.questItems.length; i++) pushItem(meta.questItems[i]);
    for (let i = 0; i < meta.extraNameItemIds.length; i++) pushItem(meta.extraNameItemIds[i]);

    const seenNpcs = new Set();
    const npcNames = [];
    const pushNpc = (id) => {
        if (seenNpcs.has(id)) return;
        seenNpcs.add(id);
        npcNames.push({ id, name: H.npcName(id) });
    };
    for (let i = 0; i < meta.npcs.length; i++) pushNpc(meta.npcs[i]);
    for (let i = 0; i < meta.killNpcs.length; i++) pushNpc(meta.killNpcs[i]);
    for (let i = 0; i < meta.extraNameNpcIds.length; i++) pushNpc(meta.extraNameNpcIds[i]);
    return { itemNames, npcNames };
}

function emptyCtx(state) {
    const actor = state?.session?.actor;
    return {
        status: QuestNative.stateStatus(state),
        variables: [],
        level: QuestNative.toFiniteIntOr(actor?.fetchLevel?.() ?? actor?.level, 0),
        race: QuestNative.toExactIntOr(actor?.fetchRace?.() ?? actor?.race, -1),
        classId: QuestNative.toExactIntOr(actor?.fetchClassId?.() ?? actor?.classId, -1),
        actorId: Number(actor?.fetchId?.() || 0),
        actorCoords: [0, 0, 0],
        actorMounted: false,
        equippedWeaponId: 0,
        activeNpcTalkId: -1,
        activeNpcTalkOwned: false,
        targetNpcId: -1,
        targetNpcOwned: false,
        targetNpcDead: false,
        targetNpcCoords: undefined,
        hasLivingPersonalSpawn: false,
        hasActiveSummon: false,
        sourceIsValidPet: false,
        sourceId: 0,
        damage: 0,
        skillId: 0,
        spoilValid: false,
        hatchlingValidNearby: false,
        hatchlingControlId: 0,
        questAdenaRate: 1,
        itemCounts: [],
    };
}

function buildCtx(state, meta, opts = {}) {
    const session = state?.session;
    const actor = session?.actor;
    const npc = opts.npc || null;
    const source = opts.source || null;
    const targetNpcId = QuestNative.toExactIntOr(npc?.fetchSelfId?.(), -1);
    const activeTalk = session?.activeNpcTalk;
    const activeNpcTalkId = QuestNative.toExactIntOr(activeTalk?.selfId, -1);

    let targetNpcOwned = false;
    if (npc && opts.checkTargetOwned) {
        targetNpcOwned = helper().owns(state, npc);
    }
    let activeNpcTalkOwned = false;
    if (opts.checkActiveTalkOwned && activeTalk && activeNpcTalkId >= 0) {
        activeNpcTalkOwned = helper().owns(state, {
            fetchSelfId: () => activeTalk.selfId,
            fetchId: () => activeTalk.objectId,
        });
    }

    let hasActiveSummon = false;
    let sourceIsValidPet = false;
    if (meta.needsActiveSummon && opts.checkSummon) {
        const activePet = invoke('GameServer/Npc/SummonControl').activeSummon(actor);
        hasActiveSummon = Boolean(activePet);
        if (source) {
            sourceIsValidPet = Boolean(
                source === activePet
                && source.fetchIsSummon?.() === true
                && Number(source.fetchOwnerId?.()) === Number(actor?.fetchId?.()),
            );
        }
    }

    let hatchlingValidNearby = false;
    let hatchlingControlId = 0;
    if (meta.needsHatchling) {
        if (opts.checkHatchlingAttack) {
            const pet = q421Hatchling(state, false);
            sourceIsValidPet = Boolean(pet && source === pet);
        } else if (opts.checkHatchlingNearby) {
            const pet = q421Hatchling(state, true);
            if (pet) {
                hatchlingValidNearby = true;
                hatchlingControlId = Number(pet.fetchPetControlItemObjectId?.() || 0);
            }
        }
    }

    let spoilValid = false;
    let skillId = 0;
    if (opts.skill && npc) {
        skillId = QuestNative.toExactIntOr(opts.skill.fetchSelfId?.(), 0);
        const world = invoke('GameServer/World/World');
        const actual = NpcIndex.find(world, npc.fetchId?.());
        const spoilSweep = invoke('GameServer/Npc/SpoilSweep');
        const actorId = actor?.fetchId?.();
        const receipts = spoilSeen.get(npc);
        spoilValid = Boolean(
            actual === npc
            && !npc.isDead?.()
            && npc.isSpoil?.()
            && spoilSweep.spoilerId(npc) === actorId
            && !(receipts && receipts.has(actorId)),
        );
    }

    const questAdenaRate = opts.needAdenaRate && meta.needsAdenaRate
        ? QuestNative.normalizeQuestAdenaRate(invoke('GameServer/Quest/QuestService').questRates().questAdena)
        : 1;

    return {
        status: QuestNative.stateStatus(state),
        variables: QuestNative.objectToKv(state?.variables),
        level: QuestNative.toFiniteIntOr(actor?.fetchLevel?.() ?? actor?.level, 0),
        race: QuestNative.toExactIntOr(actor?.fetchRace?.() ?? actor?.race, -1),
        classId: QuestNative.toExactIntOr(actor?.fetchClassId?.() ?? actor?.classId, -1),
        actorId: Number(actor?.fetchId?.() || 0),
        actorCoords: opts.needCoords ? actorCoordsOf(actor) : [0, 0, 0],
        actorMounted: Boolean(actor?.fetchMounted?.() || actor?.mounted),
        equippedWeaponId: meta.needsEquippedWeapon
            ? QuestNative.toExactIntOr(actor?.backpack?.fetchEquippedWeapon?.()?.fetchSelfId?.(), 0)
            : 0,
        activeNpcTalkId,
        activeNpcTalkOwned,
        targetNpcId,
        targetNpcOwned,
        targetNpcDead: Boolean(npc?.state?.fetchDead?.() || npc?.isDead?.()),
        targetNpcCoords: opts.needCoords ? npcCoordsOf(npc) : undefined,
        hasLivingPersonalSpawn: opts.checkLivingSpawn
            ? hasLivingPersonalSpawn(state, meta.id, meta.livingSpawnCheckNpc)
            : false,
        hasActiveSummon,
        sourceIsValidPet,
        sourceId: Number(source?.fetchId?.() || 0),
        damage: QuestNative.toFiniteIntOr(opts.damage, 0),
        skillId,
        spoilValid,
        hatchlingValidNearby,
        hatchlingControlId,
        questAdenaRate,
        itemCounts: collectTrialCounts(actor, meta),
    };
}

async function runOutcome(quest, state, meta, outcome, extra = {}) {
    const actions = outcome.actions;
    for (let i = 0; i < actions.length; i++) {
        const a = actions[i];
        switch (a.kind) {
            case 'hStep': {
                const s = a.hStep;
                const opts = {
                    takes: s.takes.map((x) => [x.id, x.amount]),
                    gives: s.gives.map((x) => [x.id, x.amount]),
                };
                if (s.variablesPatch.length) opts.variables = QuestNative.kvToObject(s.variablesPatch);
                if (s.status) opts.status = s.status;
                if (s.exp) opts.exp = s.exp;
                if (s.sp) opts.sp = s.sp;
                if (s.removeRecipes.length) opts.removeRecipes = s.removeRecipes;
                await helper().step(state, s.cond, opts);
                break;
            }
            case 'petStep': {
                const s = a.petStep;
                await petHelper().step(
                    state,
                    QuestNative.kvToObject(s.variables),
                    s.takes.map((x) => [x.id, x.amount]),
                    s.gives.map((x) => [x.id, x.amount]),
                    s.status,
                );
                break;
            }
            case 'petEvolve':
                await petHelper().evolve(state);
                break;
            case 'markSpoilSeen': {
                const target = extra.npc;
                const owner = state?.session?.actor?.fetchId?.();
                if (target && owner !== undefined) {
                    const receipts = spoilSeen.get(target) || new Set();
                    receipts.add(owner);
                    spoilSeen.set(target, receipts);
                }
                break;
            }
            case 'spawn': {
                const delay = a.despawnDelay > 0 ? a.despawnDelay : 600000;
                helper().spawn(state, a.npcId, a.coords, delay);
                break;
            }
            case 'spawnGroup':
                helper().spawnGroup(state, a.npcId, a.positions, a.remaining);
                break;
            case 'clearSpawns':
                helper().clearSpawns(state, a.npcId ?? undefined);
                break;
            case 'clearRadars':
                helper().clearRadars(state);
                break;
            case 'addRadar':
                state.addRadar(a.coords[0], a.coords[1], a.coords[2]);
                break;
            case 'removeRadar':
                state.removeRadar(a.coords[0], a.coords[1], a.coords[2]);
                break;
            case 'teleport':
                invoke(global.path.actor).teleportTo(state.session, state.session.actor, {
                    locX: a.coords[0],
                    locY: a.coords[1],
                    locZ: a.coords[2],
                });
                break;
            case 'abort':
                if (meta.isPetQuest) await petHelper().abort(state);
                else await helper().abort(state);
                break;
            default:
                throw new Error(`Unknown second_prof action: ${a.kind}`);
        }
    }
    if (outcome.retalkNpcId !== undefined && outcome.retalkNpcId !== null) {
        const retalkNpc = {
            fetchSelfId: () => outcome.retalkNpcId,
            fetchId: () => state?.session?.activeNpcTalk?.objectId,
        };
        return quest.onTalk(state, retalkNpc);
    }
    return outcome.html ?? null;
}

const cache = new Map();

function create(id) {
    if (cache.has(id)) return cache.get(id);
    const meta = QuestNative.secondProfMeta(id);
    const personalSet = meta.personalNpcs.length ? new Set(meta.personalNpcs) : null;
    const quest = {
        id: meta.id,
        name: meta.name,
        npcs: meta.npcs,
        startNpcs: meta.startNpcs,
        questItems: meta.questItems,
        eventNpc: (event) => {
            const r = QuestNative.secondProfEventNpcs(meta.id, String(event));
            if (r.kind === 'one') return r.single;
            if (r.kind === 'many') return r.many;
            return null;
        },
        canTalk: (state, npc) => {
            const targetNpcId = QuestNative.toExactIntOr(npc?.fetchSelfId?.(), -1);
            const isPersonal = Boolean(personalSet && personalSet.has(targetNpcId));
            if (isPersonal) {
                return QuestNative.secondProfCanTalk(
                    meta.id,
                    buildCtx(state, meta, { npc, checkTargetOwned: true }),
                );
            }
            const ctx = emptyCtx(state);
            ctx.targetNpcId = targetNpcId;
            return QuestNative.secondProfCanTalk(meta.id, ctx);
        },
        async onTalk(state, npc) {
            const { itemNames, npcNames } = collectNames(meta);
            const ctx = buildCtx(state, meta, {
                npc,
                checkTargetOwned: Boolean(personalSet && personalSet.has(QuestNative.toExactIntOr(npc?.fetchSelfId?.(), -1))),
                checkSummon: meta.needsActiveSummon,
                checkHatchlingNearby: meta.needsHatchling,
            });
            const outcome = QuestNative.secondProfOnTalk(meta.id, ctx, itemNames, npcNames);
            return runOutcome(quest, state, meta, outcome);
        },
        async onEvent(state, event) {
            const { itemNames, npcNames } = collectNames(meta);
            const ctx = buildCtx(state, meta, {
                checkActiveTalkOwned: Boolean(personalSet),
                checkSummon: meta.needsActiveSummon,
                checkHatchlingNearby: meta.needsHatchling,
                needCoords: true,
                needAdenaRate: meta.needsAdenaRate,
            });
            const outcome = QuestNative.secondProfOnEvent(
                meta.id,
                ctx,
                String(event),
                itemNames,
                npcNames,
                currentRandom,
            );
            return runOutcome(quest, state, meta, outcome);
        },
        async onAbort(state) {
            const outcome = QuestNative.secondProfOnAbort(meta.id, buildCtx(state, meta));
            await runOutcome(quest, state, meta, outcome);
        },
    };
    if (meta.killNpcs.length) quest.killNpcs = meta.killNpcs;
    if (meta.questSpawns.length) quest.questSpawns = meta.questSpawns;
    if (meta.personalNpcs.length) quest.personalNpcs = meta.personalNpcs;
    if (meta.exclusiveSpawns.length) quest.exclusiveSpawns = meta.exclusiveSpawns;
    if (meta.equippedQuestItems.length) quest.equippedQuestItems = meta.equippedQuestItems;
    if (meta.questRecipes.length) quest.questRecipes = meta.questRecipes;
    if (meta.attackNpcs.length) quest.attackNpcs = meta.attackNpcs;
    if (meta.skillNpcs.length) quest.skillNpcs = meta.skillNpcs;
    if (meta.radarPoints.length) quest.radarPoints = meta.radarPoints;
    if (meta.hasClientCondition) {
        quest.clientCondition = (state) => QuestNative.secondProfClientCondition(
            meta.id,
            buildCtx(state, meta),
        );
    }
    if (meta.hasOnKill) {
        quest.onKill = async (state, npc, source) => {
            const outcome = QuestNative.secondProfOnKill(
                meta.id,
                buildCtx(state, meta, {
                    npc,
                    source,
                    checkTargetOwned: Boolean(meta.questSpawns.length),
                    checkSummon: meta.needsActiveSummon,
                    checkLivingSpawn: meta.livingSpawnCheckNpc > 0,
                    needCoords: true,
                }),
                currentRandom,
            );
            await runOutcome(quest, state, meta, outcome, { npc });
        };
    }
    if (meta.hasOnAttack) {
        quest.onAttack = async (state, npc, source, damage) => {
            const outcome = QuestNative.secondProfOnAttack(
                meta.id,
                buildCtx(state, meta, {
                    npc,
                    source,
                    damage,
                    checkTargetOwned: Boolean(meta.questSpawns.length),
                    checkSummon: meta.needsActiveSummon,
                    checkHatchlingAttack: meta.needsHatchling,
                }),
                currentRandom,
            );
            await runOutcome(quest, state, meta, outcome, { npc });
        };
    }
    if (meta.hasOnSummonDeath) {
        quest.onSummonDeath = async (state, pet) => {
            const outcome = QuestNative.secondProfOnSummonDeath(
                meta.id,
                buildCtx(state, meta, { source: pet }),
            );
            await runOutcome(quest, state, meta, outcome);
        };
    }
    if (meta.hasOnSkillSee) {
        quest.onSkillSee = async (state, npc, skill) => {
            const outcome = QuestNative.secondProfOnSkillSee(
                meta.id,
                buildCtx(state, meta, { npc, skill }),
            );
            await runOutcome(quest, state, meta, outcome, { npc });
        };
    }
    if (id === 420) {
        quest.dragons = Q420_DRAGONS;
        quest.materials = q420Materials;
    } else if (id === 421) {
        quest.trees = Q421_TREES;
        quest.hatchling = q421Hatchling;
    }
    cache.set(id, quest);
    return quest;
}

module.exports = { create };
