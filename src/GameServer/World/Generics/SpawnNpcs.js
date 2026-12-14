'use strict';

const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const Npc       = invoke('GameServer/Npc/Npc');
const DataCache = invoke('GameServer/DataCache');
const ServerResponse = invoke('GameServer/Network/Response');
const NpcVisibility = invoke('GameServer/World/NpcVisibility');
const NpcAggro = invoke('GameServer/Npc/NpcAggro');
const RaidBossState = invoke('GameServer/World/RaidBossState');
const MinionManager = invoke('GameServer/World/RaidBossMinionManager');
const GeodataEngine = invoke('GameServer/Geodata/GeodataEngine');
const TendencyRoll = invoke('GameServer/Bot/AI/TendencyRoll');

const { inClientView } = invoke('GameServer/World/WorldConstants');

function notifyNearby(world, npc, response = ServerResponse) {
    if (!world?.user?.sessions || !npc || npc.siegeType === 'door') return;
    const packet = response.npcInfo(npc);

    world.user.sessions.forEach((session) => {
        const actor = session?.actor;
        if (
            actor?.fetchIsOnline?.() === true &&
            typeof session.dataSendToMe === 'function' &&
            inClientView(actor.fetchLocX(), actor.fetchLocY(), npc.fetchLocX(), npc.fetchLocY())
        ) {
            session.dataSendToMe(packet);
        }
    });
}

// An NPC's model inherits its template: the datapack row flattened by crushOb
// (primitives only, so no inherited value can be edited in place), one per
// deep-frozen row (DataCache.init), which never changes. Every write to the
// model (setters, spoil, manor, drop and overhit state) defines a field of the
// NPC's own: [[Set]] on an inherited writable property does not reach the
// prototype. The template is therefore not frozen (a frozen prototype refuses
// those writes, the override mistake) and never leaves this module. Any other
// row (a quest NPC's edited clone, a test literal) gets a template of its own.
const sharedTemplates = new WeakMap();
const mintedDynamicSpawns = new WeakSet();

function isDeepFrozen(value) {
    if (value === null || typeof value !== 'object') return true;
    return Object.isFrozen(value) && Object.keys(value).every((key) => isDeepFrozen(value[key]));
}

function npcModel(row, coords) {
    let template = sharedTemplates.get(row);
    if (!template) {
        template = utils.crushOb(row);
        if (row && isDeepFrozen(row)) sharedTemplates.set(row, template);
    }
    return Object.assign(Object.create(template), coords);
}

function createNpc(world, npc, coords, spawnDefinition = null) {
    const instance = new Npc(world.npc.nextId++, npcModel(npc, coords));
    instance.spawnDefinition = spawnDefinition;
    if (spawnDefinition === null) mintedDynamicSpawns.add(instance);
    instance.spawnOrigin = { locX: coords.locX, locY: coords.locY, locZ: coords.locZ };
    if (npc.template?.raidBoss === true) instance.raidInstanceId = `${Date.now()}:${instance.fetchId()}`;
    NpcAggro.armSpawnGrace(instance);
    world.npc.spawns.push(instance);
    return instance;
}

// The spawns the spot catalogue counts (SpotService.ensureIndexed):
// one NPC per spawn definition of the game day, both periods, at its
// datapack place (a territory's: a point drawn from a stream seeded by the
// definition's place in the datapack), an ordinary group leader with its
// minions drawn from the same stream (RaidBossMinionManager.catalogueMinions);
// raid bosses never hunt. Never added to the world, the grid or a timer. The
// catalogue, its spot ids (floors, joined fragments) and the generated spot
// table (scripts/generate-spot-table.js) are the same at every start and in
// the generator, whatever the period, the deaths or the live random points.
function catalogueSpawns(world) {
    const definitions = world?.npc?.definitions || [];
    const spawns = [];
    for (let at = 0; at < definitions.length; at++) {
        const definition = definitions[at];
        if (isRaidBossDefinition(definition) || definition.npc?.template?.grandBossOwnerId) continue;
        const random = TendencyRoll.seeded(`spot-catalogue:${at}`);
        const coords = utils.size(definition.spawn.coords) > 0 ? { ...definition.spawn.coords[0] }
            : { ...territoryPoint(definition.bounds, random), head: 0 };
        const leader = new Npc(-(spawns.length + 1), npcModel(definition.npc, coords));
        leader.spawnDefinition = definition;
        spawns.push(leader);
        for (const minion of MinionManager.catalogueMinions(leader, random)) {
            const instance = new Npc(-(spawns.length + 1), npcModel(minion.template, minion.coords));
            Object.assign(instance, minion.link);
            spawns.push(instance);
        }
    }
    return spawns;
}

function spawnChildNpc(world, npc, coords, metadata = {}) {
    if (!world?.npc?.spawns || !npc) return null;
    const instance = createNpc(world, npc, coords, null);
    Object.assign(instance, metadata);
    world.addNpcToGrid(instance);
    notifyNearby(world, instance);
    return instance;
}

function normalizePeriod(spawn) {
    return ['day', 'night'].includes(spawn?.period) ? spawn.period : 'always';
}

function isPeriodic(spawn) {
    return normalizePeriod(spawn) !== 'always';
}

function isPeriodActive(spawn, mode = 'day') {
    const period = normalizePeriod(spawn);
    return period === 'always' || period === mode;
}

function randomCoords(definition) {
    const { spawn, bounds } = definition;
    if (Number(spawn.selfId) === 12169) {
        const roll = Math.random();
        return { ...spawn.coords[roll < .4 ? 0 : roll < .7 ? 1 : 2] };
    }
    if (utils.size(spawn.coords) > 0) {
        const info = spawn.coords[Math.floor(Math.random() * spawn.coords.length)];
        return {
            locX: info.locX,
            locY: info.locY,
            locZ: info.locZ,
            head: definition.npc.template.kind === 'Monster' && info.head === 0 ? utils.randomNumber(65536) : info.head
        };
    }

    return { ...territoryPoint(bounds), head: utils.randomNumber(65536) };
}

// A point of a territory, drawn by `random` (a seeded stream for the spot
// catalogue, catalogueSpawns), on the ground under it.
function territoryPoint(bounds, random = Math.random) {
    const polygon = bounds.map((bound) => [bound.locX, bound.locY]);
    const draw = Math.random;
    let pos;
    // random-point-in-shape draws by Math.random (synchronous: restored before any other code runs).
    Math.random = random;
    try { pos = require('random-point-in-shape')(polygon); } finally { Math.random = draw; }
    // A territory's maxZ is a layer hint, not the surface at every XY.
    // Keep explicit datapack coordinates above unchanged (towns/dungeon floors).
    const locZ = GeodataEngine.getHeight(pos[0], pos[1], bounds[0].maxZ);
    return { locX: pos[0], locY: pos[1], locZ };
}

function isRaidBossDefinition(definition) {
    return definition?.npc?.template?.raidBoss === true;
}

function raidBossId(definition) {
    return Number(definition?.spawn?.selfId || definition?.npc?.selfId || 0);
}

function raidBossRespawnAt(definition) {
    const id = raidBossId(definition);
    const state = RaidBossState.get(id);
    return state?.respawnTime > 0 ? Number(state.respawnTime) : 0;
}

function scheduleRaidBossRespawn(world, definition, respawnAt) {
    if (!world?.npc || !isRaidBossDefinition(definition)) return null;
    const id = raidBossId(definition);
    if (!id) return null;

    const timers = world.npc.raidBossRespawnTimers || (world.npc.raidBossRespawnTimers = new Map());
    const current = timers.get(id);
    if (current?.timer) clearTimeout(current.timer);

    const at = Number(respawnAt);
    const delay = Math.max(0, Number.isFinite(at) ? at - Date.now() : 0);
    const timer = setTimeout(() => {
        timers.delete(id);
        if (!isPeriodActive(definition.spawn, world.npc.periodMode)) return;

        let spawned = null;
        try {
            spawned = spawnNpc(world, definition, { ignoreRaidBossState: true });
        } catch (error) {
            // A malformed coordinate, template, or minion attachment must not
            // kill the timer callback and strand the persisted raid boss.
            utils.infoWarn('RaidBoss', 'respawn failed for %d; retrying: %s', id, error?.message || error);
        }
        if (spawned) {
            RaidBossState.markSpawned(id);
            return;
        }

        // A transient spawn failure must not permanently lose a persisted
        // raid boss. Retry shortly while keeping the DB respawn deadline.
        scheduleRaidBossRespawn(world, definition, Date.now() + 1000);
    }, delay);
    timer.unref?.();
    timers.set(id, { timer, respawnAt: at });
    return timer;
}

function spawnDefinition(world, definition, coords, { ignoreRaidBossState = false } = {}) {
    if (!isPeriodActive(definition?.spawn, world?.npc?.periodMode)) return null;
    if (isRaidBossDefinition(definition) && !ignoreRaidBossState) {
        const respawnAt = raidBossRespawnAt(definition);
        if (respawnAt > Date.now()) {
            scheduleRaidBossRespawn(world, definition, respawnAt);
            return null;
        }
    }

    const npc = createNpc(world, definition.npc, coords, definition);
    // Raid bosses and ordinary group leaders bring their minion groups.
    MinionManager.attachBoss(world, npc);
    invoke('GameServer/RaidBoss/GrandBossRuntime').spawned(world, npc);
    if (isRaidBossDefinition(definition) && RaidBossState.get(raidBossId(definition))) {
        RaidBossState.markSpawned(raidBossId(definition));
    }
    return npc;
}

function spawnNpc(world, definition, options = {}) {
    if (!isPeriodActive(definition?.spawn, world?.npc?.periodMode)) return null;
    const coords = randomCoords(definition);
    const npc = spawnDefinition(world, definition, coords, options);
    if (!npc) return null;
    world.addNpcToGrid(npc);
    // Respawns happen independently of player movement.  Announce the new
    // object immediately, otherwise it can aggro a nearby player before that
    // player next crosses UpdateEnvironment's movement refresh threshold.
    notifyNearby(world, npc);
    return npc;
}

function templateFor(selfId) {
    const id = Number(selfId);
    const template = ItemTemplateIndex.find(DataCache.npcs, id);
    return template ? structuredClone(template) : null;
}

// Dynamic quest NPCs intentionally have no spawnDefinition: they never enter
// the ordinary respawn loop. Ownership is checked by QuestService on kill so
// one player's personal objective cannot advance another player's quest.
function spawnQuestNpc(world, {
    selfId,
    locX,
    locY,
    locZ,
    head = 0,
    ownerId = 0,
    questId = 0,
    despawnDelay = 0
} = {}) {
    if (!world?.npc?.spawns || !Number.isFinite(Number(world.npc.nextId))) return null;
    const template = templateFor(selfId);
    const coords = { locX: Number(locX), locY: Number(locY), locZ: Number(locZ), head: Number(head) || 0 };
    if (!template || !Object.values(coords).slice(0, 3).every(Number.isFinite)) return null;

    const alliance = require('../../Clan/ClanAllianceRules');
    if (Number(questId) === 501 && alliance.isChest(selfId)) {
        // Athrea tests the chest search, not the participant's class or gear.
        // Customize only this cloned quest template before HP and NpcInfo init.
        template.vitals = { ...template.vitals, maxHp: alliance.CHEST_HP, revHp: 0 };
    }

    const npc = createNpc(world, template, coords);
    npc.questSpawn = {
        ownerId: Number(ownerId) || 0,
        questId: Number(questId) || 0,
        timer: undefined
    };
    if (Number(despawnDelay) > 0) {
        npc.questSpawn.timer = setTimeout(() => despawnQuestNpc(world, npc), Number(despawnDelay));
    }
    world.addNpcToGrid(npc);
    notifyNearby(world, npc);
    return npc;
}

function clearQuestSpawn(npc) {
    if (!npc?.questSpawn) return;
    clearTimeout(npc.questSpawn.timer);
    npc.questSpawn.timer = undefined;
}

function despawnQuestNpc(world, npc, sourceSession = null) {
    const spawns = world?.npc?.spawns;
    if (!Array.isArray(spawns) || !npc) return false;
    const objectId = npc.fetchId?.();
    const hasObjectId = objectId !== undefined;
    const matches = (entry) => entry === npc || (hasObjectId && entry?.fetchId?.() === objectId);
    // Dynamic quest and siege spawns are appended after static world spawns, so
    // scanning backward checks the tail first without traversing 33k+ static entries.
    let foundIdx = -1;
    for (let i = spawns.length - 1; i >= 0; i--) {
        if (matches(spawns[i])) {
            foundIdx = i;
            break;
        }
    }
    if (foundIdx < 0) return false;

    const NpcObjectIndex = require('../NpcObjectIndex');
    const fastUniqueDynamic = NpcObjectIndex.isIndexed(world)
        && npc.spawnDefinition === null
        && mintedDynamicSpawns.has(npc);

    clearQuestSpawn(npc);
    npc.destructor?.(sourceSession || { dataSendToMeAndOthers: () => {}, dataSendToMe: () => {} });
    NpcVisibility.deleteKnownNpc(world, sourceSession, objectId);
    world.removeNpcFromGrid(npc);
    // Re-read world.npc.spawns in case destructor replaced the array. For indexed
    // dynamic quest/siege spawns minted uniquely by createNpc (monotonic IDs
    // appended at the tail), splice the exact tail index in O(tail) instead of
    // rescanning 33k+ static NPCs.
    const liveSpawns = world?.npc?.spawns;
    if (Array.isArray(liveSpawns)) {
        if (fastUniqueDynamic && liveSpawns === spawns && foundIdx < liveSpawns.length && liveSpawns[foundIdx] === npc) {
            liveSpawns.splice(foundIdx, 1);
            mintedDynamicSpawns.delete(npc);
        } else {
            for (let i = liveSpawns.length - 1; i >= 0; i--) {
                if (matches(liveSpawns[i])) liveSpawns.splice(i, 1);
            }
            mintedDynamicSpawns.delete(npc);
        }
    }
    return true;
}

function spawnNpcs() {
    this.npc.periodDefinitions = [];
    // Every definition, in datapack order (the spot catalogue's spawns, catalogueSpawns).
    this.npc.definitions = [];
    // These templates are created only by the quest encounter handler. Keeping
    // C4's old shared duel spawns would duplicate a player's personal opponent.
    const exclusive = new Set(invoke('GameServer/Quest/QuestService').quests()
        .flatMap(quest => quest.exclusiveSpawns || []));
    // Datapack rows are frozen by DataCache.init and never written by an
    // instance (its model inherits one shared flattened copy, npcModel), so
    // every definition borrows them. Only the wrapper is per instance:
    // DayNightSpawnManager and RaidBossMinionManager key on its identity.
    const templates = new Set();
    const siege = require('../../Siege/Rules');
    const signs = require('../../Events/SevenSigns/Rules').settings();
    const siegesEnabled = siege.settings(global.options?.default?.Sieges).enabled;
    let definitions = 0;
    DataCache.npcSpawns.forEach((item) => {
        const bounds = item.bounds;

        item.spawns.forEach((spawn) => {
            if (exclusive.has(Number(spawn.selfId)) || siegesEnabled && siege.MANAGED_NPCS.has(Number(spawn.selfId))) return;
            const npc = DataCache.npcRow(spawn.selfId);
            if (!npc) return;
            templates.add(npc);
            const definition = { npc, spawn, bounds };

            for (let i = 0; i < spawn.total; i++) {
                if (Number(spawn.selfId) === 12169) {
                    this.npc.definitions.push(definition);
                    definitions++;
                    spawnNpc(this, definition);
                    continue;
                }
                if (utils.size(spawn.coords) > 0) { // Explicit location
                    spawn.coords.forEach((info) => {
                        const fixedDefinition = { ...definition, spawn: { ...spawn, coords: [info] } };
                        definitions++;
                        this.npc.definitions.push(fixedDefinition);
                        // Keep catalogue ordinals stable even when live spawns are managed by the seals.
                        if (signs.enabled && [10283, 10286, 8092, 8126].includes(spawn.selfId)) return;
                        if (isPeriodic(spawn)) this.npc.periodDefinitions.push(fixedDefinition);
                        if (isPeriodActive(spawn, this.npc.periodMode)) {
                            spawnDefinition(this, fixedDefinition, {
                                locX: info.locX, locY: info.locY, locZ: info.locZ,
                                head: npc.template.kind === 'Monster' && info.head === 0 ? utils.randomNumber(65536) : info.head,
                            });
                        }
                    });
                }
                else { // Random location within bounds
                    const randomDefinition = { ...definition };
                    definitions++;
                    this.npc.definitions.push(randomDefinition);
                    if (isPeriodic(spawn)) this.npc.periodDefinitions.push(randomDefinition);
                    spawnNpc(this, randomDefinition);
                }
            }
        });
    });

    utils.infoSuccess('Spawns', '%d Npcs & Monsters (%d definitions, %d shared templates)',
        utils.size(this.npc.spawns), definitions, templates.size);
}

module.exports = spawnNpcs;
module.exports.spawnNpc = spawnNpc;
module.exports.spawnQuestNpc = spawnQuestNpc;
module.exports.spawnChildNpc = spawnChildNpc;
module.exports.despawnQuestNpc = despawnQuestNpc;
module.exports.clearQuestSpawn = clearQuestSpawn;
module.exports.notifyNearby = notifyNearby;
module.exports.catalogueSpawns = catalogueSpawns;
module.exports.isRaidBossDefinition = isRaidBossDefinition;
module.exports.raidBossRespawnAt = raidBossRespawnAt;
module.exports.scheduleRaidBossRespawn = scheduleRaidBossRespawn;
module.exports.isPeriodic = isPeriodic;
module.exports.isPeriodActive = isPeriodActive;
module.exports.shouldRespawn = function shouldRespawn(spawn) {
    return Number(spawn?.respawn) > 0;
};
module.exports.respawnDelayMs = function respawnDelayMs(spawn, random = Math.random) {
    const seconds = Math.max(0, Number(spawn?.respawn) || 0);
    const bias = Math.max(0, Number(spawn?.bias) || 0);
    return Math.round((seconds - bias + (random() * bias * 2)) * 1000);
};
module.exports.respawnDelayForDefinitionMs = function respawnDelayForDefinitionMs(definition, random = Math.random) {
    const epicDelay = require('../../RaidBoss/GrandBossRules').respawnDelayMs(definition?.npc, random);
    if (epicDelay !== null) return epicDelay;
    return isRaidBossDefinition(definition)
        ? require('../../RaidBoss/RespawnPolicy').RESPAWN_DELAY_MS
        : module.exports.respawnDelayMs(definition?.spawn, random);
};
