const FailureLog = require('../../FailureLog');
const SANTA_ID = 12617;
const TREE_ID = 12619;
const SPECIAL_TREE_ID = 12620;
const TREE_LIFETIME_MS = 20 * 60_000;
const RECOVERY_INTERVAL_MS = 5000;
const SANTA_INTERVAL_MS = 15_000;
const MAX_DROP_LEVEL_GAP = 9;
const RECOVERY = { key: 'christmas_tree_recovery', id: 2139, name: 'Special Tree Recovery Bonus',
    durationMs: 10_000, stats: { regHp: 1.4, regMp: 1.2 } };
const worlds = new WeakMap();

// Mobius C4 Christmas: the reference uses 13006/13007 for the trees and
// 31863 for Santa. Use the corresponding Lisvus IDs in L2Solo's datapack.
// Reference: L2J_Mobius_C4_ScionsOfDestiny, revision 6674a607, Christmas
// config.xml and multisell/3186301.xml.
const STAR = 5556, BEAD = 5557, BRANCH = 5558, POT = 5559;
const TREE_ITEM = 5560, SPECIAL_TREE_ITEM = 5561, SANTA_HAT_ITEM = 7836;
const TREE_UPGRADE_COUNT = 10;
const EXCHANGE_INPUTS = Object.freeze([STAR, BEAD, BRANCH, POT, TREE_ITEM]);
const CAROLS = [5562, 5563, 5564, 5565, 5566, 5583, 5584, 5585, 5586, 5587];
const EVENT_ITEMS = new Set([...EXCHANGE_INPUTS, SPECIAL_TREE_ITEM, ...CAROLS, SANTA_HAT_ITEM]);
const DROPS = [[STAR, 0.04], [BEAD, 0.04], [BRANCH, 0.08], [POT, 0.01],
    ...CAROLS.slice(0, 5).map(id => [id, 0.02])];

const item = (selfId, amount = 1) => ({ selfId, amount });
const recipe = (result, ...required) => ({ result: item(result), required });
const EXCHANGES = [
    recipe(TREE_ITEM, item(STAR, 4), item(BEAD, 4), item(BRANCH, 10), item(POT)),
    recipe(SPECIAL_TREE_ITEM, item(TREE_ITEM, TREE_UPGRADE_COUNT)),
    ...CAROLS.map(id => recipe(id, item(STAR), item(BEAD), item(POT, 2))),
    recipe(SANTA_HAT_ITEM, item(TREE_ITEM, TREE_UPGRADE_COUNT))
];

// Map the event NPC effects to the matching levels of the player buffs
// so they use L2Solo's usual stats and stacking rules.
const SHARED_BLESSINGS = [[4322, 1, 1204, 2], [4323, 1, 1040, 3], [4396, 2, 1036, 2]];
const FIGHTER_BLESSINGS = [[4324, 1, 1045, 6], [4325, 1, 1268, 4], [4326, 1, 1044, 3], [4327, 1, 1086, 1]];
const MAGE_BLESSINGS = [[4328, 1, 1048, 6], [4329, 1, 1085, 3], [4330, 1, 1078, 1], [4331, 1, 1059, 1]];

function enabled(key) {
    return /^true$/i.test(String(global.options?.default?.SeasonalEvents?.[key] ?? '').trim());
}

function eventEnabled() {
    return enabled('christmasEvent');
}

function isEventItem(selfId) {
    return EVENT_ITEMS.has(Number(selfId));
}

function exchangeList() {
    return eventEnabled() ? EXCHANGES : [];
}

function rollDrops(npc, playerLevel, rng = Math.random) {
    if (!eventEnabled() || !['Monster', 'Boss'].includes(npc.fetchKind?.())
        || npc.fetchIsSummon?.() || npc.siegeType || npc.questSpawn) return [];
    const monsterLevel = npc.fetchLevel?.();
    if (!Number.isFinite(playerLevel) || !Number.isFinite(monsterLevel)
        || playerLevel - monsterLevel > MAX_DROP_LEVEL_GAP) return [];
    return DROPS.filter(([, chance]) => rng() < chance).map(([id]) => id);
}

function stateFor(world) {
    let state = worlds.get(world);
    if (!state) {
        state = { placedTrees: new Map(), townTrees: [], santas: [], lastRecoveryAt: 0, lastSantaAt: 0 };
        worlds.set(world, state);
    }
    return state;
}

function start(world) {
    if (!enabled('christmasDecorations') && !eventEnabled()) return;
    const state = stateFor(world);
    if (state.townTrees.length || state.santas.length) return;
    const { townTrees, santaTrainees } = require('../../../data/World/c4_christmas.json');
    const add = (id, points) => {
        const template = invoke('GameServer/DataCache').npcRow(id);
        if (!template) throw Error(`Missing Christmas NPC template ${id}`);
        const spawn = invoke('GameServer/World/Generics/SpawnNpcs').spawnChildNpc;
        return points.map(({ locX, locY, locZ, head }) => spawn(world, template, { locX, locY, locZ, head }));
    };
    if (enabled('christmasDecorations')) state.townTrees = add(TREE_ID, townTrees);
    if (eventEnabled()) {
        state.santas = add(SANTA_ID, santaTrainees);
        schedule(world, state);
    }
}

function schedule(world, state) {
    state.timer ??= setInterval(() => {
        try { tick(world); }
        catch (error) { FailureLog.note('event.christmas_tick', error); }
    }, 1000).unref();
}

function trackTree(world, npc) {
    const state = stateFor(world);
    state.placedTrees.set(npc, Date.now() + TREE_LIFETIME_MS);
    schedule(world, state);
}

function santas(world) {
    return worlds.get(world)?.santas || [];
}

function hasPlantedTreeNear(world, actor, distance) {
    const trees = worlds.get(world)?.placedTrees;
    if (!trees) return false;
    for (const npc of trees.keys()) if (near(actor, npc, distance)) return true;
    return false;
}

function near(actor, npc, distance) {
    return Math.hypot(actor.fetchLocX() - npc.fetchLocX(), actor.fetchLocY() - npc.fetchLocY()) <= distance
        && Math.abs(actor.fetchLocZ() - npc.fetchLocZ()) <= 200;
}

function applyRecovery(world, trees) {
    const effects = invoke('GameServer/Effects/EffectStore');
    const ticker = invoke('GameServer/Effects/EffectTicker');
    for (const session of world.user?.sessions || []) {
        const actor = session.actor;
        if (!actor?.fetchIsOnline?.() || actor.isDead() || !trees.some(tree => near(actor, tree, 200))) continue;
        const effect = effects.apply(actor, RECOVERY);
        if (effect) {
            ticker.scheduleExpiry(session, actor, effect);
            ticker.refreshEffects(session, actor);
        }
    }
}

function applySantaBlessings(world, santas) {
    const effects = invoke('GameServer/Effects/EffectStore');
    const ticker = invoke('GameServer/Effects/EffectTicker');
    const rules = invoke('GameServer/Skills/C4SkillRules');
    const { isMage } = require('../Quest/BeginnerReward');
    for (const session of world.user?.sessions || []) {
        const actor = session.actor;
        if (!actor?.fetchIsOnline?.() || actor.isDead() || session.persistenceMode === 'ephemeral'
            || !santas.some(santa => near(actor, santa, 500))) continue;
        const active = effects.list(actor);
        const blessings = isMage(actor) ? MAGE_BLESSINGS : FIGHTER_BLESSINGS;
        let applied = false;
        for (const [id, level, selfId, playerLevel] of [...SHARED_BLESSINGS, ...blessings]) {
            const rule = rules.resolveCached({ selfId, level: playerLevel });
            if (active.some(effect => effect.key === rule.effect
                || (rule.stackFamily && effect.stackFamily === rule.stackFamily))) continue;
            const effect = effects.apply(actor, { key: rule.effect, id, level, durationMs: 3_600_000,
                stackFamily: rule.stackFamily, stackOrder: rule.stackOrder, stats: rule.stats });
            if (!effect) continue;
            ticker.scheduleExpiry(session, actor, effect);
            applied = true;
        }
        if (applied) {
            ticker.refreshStats(session, actor);
            ticker.refreshEffects(session, actor);
        }
    }
}

function tick(world, now = Date.now()) {
    const state = worlds.get(world);
    if (!state) return;
    const despawn = invoke('GameServer/World/Generics/SpawnNpcs').despawnQuestNpc;
    const specialTrees = [];
    for (const [npc, expiresAt] of state.placedTrees) {
        if (expiresAt <= now) {
            despawn(world, npc);
            state.placedTrees.delete(npc);
        } else if (npc.fetchSelfId() === SPECIAL_TREE_ID) specialTrees.push(npc);
    }
    if (!state.placedTrees.size && !state.santas.length) {
        clearInterval(state.timer);
        state.timer = null;
    }
    if (specialTrees.length && now - state.lastRecoveryAt >= RECOVERY_INTERVAL_MS) {
        state.lastRecoveryAt = now;
        applyRecovery(world, specialTrees);
    }
    if (state.santas.length && now - state.lastSantaAt >= SANTA_INTERVAL_MS) {
        state.lastSantaAt = now;
        applySantaBlessings(world, state.santas);
    }
}

function stop(world) {
    const state = worlds.get(world);
    if (!state) return;
    clearInterval(state.timer);
    worlds.delete(world);
    const despawn = invoke('GameServer/World/Generics/SpawnNpcs').despawnQuestNpc;
    for (const npc of [...state.townTrees, ...state.santas, ...state.placedTrees.keys()]) despawn(world, npc);
}

function welcome(session, actor) {
    if (!eventEnabled() || invoke('GameServer/World/World').isBotSession(session)) return;
    session.dataSendToMe(invoke('GameServer/Network/Response').speak(actor, { kind: 10,
        text: 'Christmas is here! Collect holiday items from monsters and visit a Santa Trainee in town.' }));
}

module.exports = { SANTA_ID, TREE_ITEM, SPECIAL_TREE_ITEM, SANTA_HAT_ITEM, TREE_UPGRADE_COUNT, EXCHANGE_INPUTS, TREE_LIFETIME_MS, RECOVERY, eventEnabled, isEventItem,
    exchangeList, rollDrops, start, stop, trackTree, santas, hasPlantedTreeNear, tick, welcome };
