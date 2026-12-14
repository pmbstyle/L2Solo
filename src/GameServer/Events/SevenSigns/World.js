'use strict';

const R = require('./Rules');
const C = require('./Catalog');
const Event = require('./index');
const Mammon = require('./Mammon');
const Index = require('../../World/NpcObjectIndex');
const Spawn = () => invoke('GameServer/World/Generics/SpawnNpcs');
const isBoss = id => id === 10283 || id === 10286;
const raidRows = require('../../../../data/Npcs/Spawns/c4_raid_bosses.json').flatMap(group => group.spawns)
    .filter(spawn => isBoss(spawn.selfId));

function populate(run, rotation, movingOnly) {
    const { world, state, objects } = run;
    const previous = new Map();
    for (const [npc, id] of objects) {
        if (C.priest(id) || C.guide(id) || movingOnly && !Mammon.traveling(id)) continue;
        if (movingOnly) previous.set(id, Event.position(npc));
        Spawn().despawnQuestNpc(world, npc);
        objects.delete(npc);
    }
    const avarice = R.controls(state, R.AVARICE), gnosis = R.controls(state, R.GNOSIS);
    for (const [key, locations] of Object.entries(C.locations)) {
        const id = Number(key);
        if (movingOnly && !Mammon.traveling(id)) continue;
        if (C.priest(id) || C.guide(id)) {
            if (Array.from(Index.ofTemplate(world, id)).length) continue;
        } else if (id === 8092) {
            if (!R.marketOpen(state)) continue;
        } else if ([8111, 8112, 8113].includes(id) ? !avarice : !gnosis) continue;
        const moving = Mammon.traveling(id);
        const points = moving ? [locations[((rotation % locations.length) + locations.length) % locations.length]] : locations;
        for (const point of points) {
            if (id === 8092 && [...Index.ofTemplate(world, id)].some(n => Event.distance(n, point) < 100)) continue;
            const npc = Spawn().spawnChildNpc(world, C.template(id), C.coords(point), { sevenSigns: true });
            objects.set(npc, id);
            if (previous.has(id) && Event.distance(npc, previous.get(id)) > 0) Mammon.announceMove(world, npc);
        }
    }
    if (movingOnly) return;
    for (const spawn of raidRows) {
        const id = spawn.selfId;
        const active = avarice && id === (state.winner === R.DAWN ? 10283 : 10286);
        const existing = [...Index.ofTemplate(world, id)];
        if (active) {
            if (!existing.length && !world.npc.raidBossRespawnTimers.has(id)) {
                Spawn().spawnNpc(world, { spawn, npc: invoke('GameServer/DataCache').npcRow(id) });
            }
        } else {
            clearTimeout(world.npc.raidBossRespawnTimers.get(id)?.timer);
            world.npc.raidBossRespawnTimers.delete(id);
            for (const boss of existing) {
                invoke('GameServer/World/RaidBossMinionManager').removeMinions(world, boss);
                Spawn().despawnQuestNpc(world, boss);
            }
        }
    }
}

function applySigns(session, state) {
    const actor = session.actor;
    const side = state.players[actor.fetchId()]?.side;
    if (!side) return;
    const won = state.winner === side;
    if (!C.locations[won ? 8094 : 8093].some(pt => Event.distance(actor, pt) < 500)) return;
    const store = invoke('GameServer/Effects/EffectStore');
    const ticker = invoke('GameServer/Effects/EffectTicker');
    const mage = require('../../Quest/BeginnerReward').isMage(actor);
    const id = (won ? 4364 : 4361) + Number(mage);
    if (store.list(actor).some(effect => effect.id === id)) return;
    const stats = won ? { rootVuln: 0.75, stunVuln: 0.75, paralyzeVuln: 0.75,
        ...(mage ? { derangementVuln: 0.75, cancelResist: 25 } : { maxLoadMul: 1.25, poisonVuln: 0.75, bleedVuln: 0.75 }) }
        : { sleepVuln: 1.5, rootVuln: 1.5, stunVuln: 1.5, ...(mage ? { castSpdMul: 0.7 } : { pAccuracyCombatAdd: -10 }) };
    const effect = store.apply(actor, { key: 'seven_signs', id, level: 2, durationMs: 1200000,
        dispellable: false, type: won ? 'buff' : 'debuff', stats });
    if (!effect) return;
    ticker.scheduleExpiry(session, actor, effect);
    ticker.refreshStats(session, actor);
    ticker.refreshEffects(session, actor);
}

// Lisvus boss zones 12011 and 12012, including the passage between the two
// rooms. The ordinary Disciples hunting area ends before this lower floor.
function inChamber({ locX, locY, locZ }) {
    return locX >= 184165 && locX <= 185971 && locY >= -13498 && locY <= -8711
        && locZ >= -5504 && locZ <= -5104;
}

function blockedDungeon(actor, point) {
    const run = Event.current();
    if (run && inChamber(point)) {
        if (R.controls(run.state, R.AVARICE) && run.state.players[actor.fetchId()]?.side === run.state.winner) return;
        return require('../../World/C4SevenSignsDungeonTeleports').DUNGEONS.find(d => d.name === 'Necropolis of the Disciples');
    }
    if (point.locZ > -3800 || !run?.cfg.restrictDungeons) return;
    const areas = require('../../World/WorldAreaCatalog');
    const dungeon = require('../../World/C4SevenSignsDungeonTeleports').DUNGEONS.find(d =>
        areas.AREAS.some(area => area.name === d.name && areas.matches(area, point)));
    if (!dungeon) return;
    const seal = dungeon.name.startsWith('Necropolis') ? R.AVARICE : R.GNOSIS;
    if (Event.mayEnter(actor, seal)) return;
    if (Math.hypot(point.locX - dungeon.outside.spawn[0], point.locY - dungeon.outside.spawn[1]) < 260) return;
    return dungeon;
}

function enforce(session, actor) {
    const dungeon = blockedDungeon(actor, C.coords(Event.position(actor)));
    if (!dungeon) return;
    Event.teleport(session, dungeon.inside.destination);
    Event.send(session, 'Your faction does not have access to this dungeon.');
}

function sync(run, now) {
    const { world, state, cfg } = run;
    const rotation = state.period === R.VALIDATE ? Math.max(0, Math.floor((now - state.start) / cfg.rotation) || 0) : 0;
    const key = run.phase + '/' + rotation;
    if (run.population !== key) {
        populate(run, rotation, run.population?.startsWith(run.phase + '/'));
        run.population = key;
    }
    if (run.scanAt > now) return;
    run.scanAt = now + 5000;
    for (const session of world.user.sessions) {
        const actor = session.actor;
        if (!actor?.fetchIsOnline?.() || actor.isDead() || session.persistenceMode === 'ephemeral'
            || session.characterLeaving) continue;
        enforce(session, actor);
        if (R.controls(state, R.GNOSIS)) applySigns(session, state);
    }
}

module.exports = { sync, enforce, blockedDungeon };
