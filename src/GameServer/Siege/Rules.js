const NativeAddon = require('../../NativeAddon');
const services = require('../../../data/World/c4_castle_services.json');
const { isBotAccount } = require('../AfkTrade/BoardRules');
const requireSiegeAddon = NativeAddon.createRequiredLoader(['siegeGludioDefinition', 'siegeCastleCatalog']);
const normZone = z => (z.areas ? { areas: z.areas } : z.points ? { bounds: z.bounds, points: z.points } : z.bounds);
const normCastle = c => ({ ...c, battlefield: normZone(c.battlefield), castleGrounds: normZone(c.castleGrounds) });
const gludioRaw = requireSiegeAddon().siegeGludioDefinition();
const gludio = { ...normCastle(gludioRaw), headquartersField: normZone(gludioRaw.headquartersField), noHeadquarters: normZone(gludioRaw.noHeadquarters) };
const catalog = (() => { const raw = requireSiegeAddon().siegeCastleCatalog(); return { ...raw, castles: raw.castles.map(normCastle) }; })();
const residenceFor = id => services.castles.find(entry => entry.id === id);
const taxRegions = new Map(Object.entries(services.taxRegions)
    .flatMap(([castleId, cells]) => cells.map(cell => [cell, Number(castleId)])));

function territoryCastleId({ locX, locY }) {
    return taxRegions.get(`${(locX >> 15) + 20}_${(locY >> 15) + 18}`);
}

function isSiegeBotMember(accountName, generatedCold) {
    return isBotAccount(accountName) || Number(generatedCold) === 1;
}

const GLUDIO = { ...gludio, residence: residenceFor(gludio.id), artifacts: [gludio.artifact], town: 'gludio_town', gatekeeperIds: [7256],
    lifeTowers: gludio.towers.filter(tower => tower.npcId === 12314), doormen: [
        { npcId: 7492, group: 'outer', position: { locX: -18424, locY: 113250, locZ: -2760, head: 16384 } },
        { npcId: 7492, group: 'outer', position: { locX: -18478, locY: 112902, locZ: -2768, head: 32768 } },
        { npcId: 7493, group: 'inner', position: { locX: -18216, locY: 110597, locZ: -2512, head: 16384 } },
        { npcId: 7493, group: 'inner', position: { locX: -18317, locY: 110336, locZ: -2512, head: 32768 } }
    ] };
const CASTLES = [GLUDIO, ...catalog.castles.map(castle => ({
    ...castle, residence: residenceFor(castle.id), lifeTowers: castle.towers.filter(tower => tower.npcId === 12314)
}))];
const NPC_TEMPLATES = new Map(catalog.npcs.map(npc => [npc.selfId, npc]));
const MANAGED_NPCS = new Set(CASTLES.flatMap(castle => [
    castle.herald.npcId, ...castle.artifacts.map(npc => npc.npcId), ...(castle.doormen || []).map(npc => npc.npcId),
    ...castle.residence.npcs.map(([, id]) => id)
]));

const MINUTE = 60000;
const DAY = 24 * 60 * MINUTE;
const SUNDAY_UTC = Date.UTC(2026, 1, 15, 20);
const MIN_CLAN_LEVEL = 4;
const SEAL = 246;
const HEADQUARTERS = 247;
const SIEGE_SUMMONS = [13, 299];
const SIEGE_WEAPON_SKILLS = [4079, 4230];

function settings(config = {}, castle = GLUDIO) {
    const positive = (value, fallback) => Number.isFinite(Number(value)) && Number(value) > 0 ? Number(value) : fallback;
    return {
        enabled: config.enabled !== false && String(config.enabled).toLowerCase() !== 'false',
        firstStart: Date.parse(config[castle.name.toLowerCase() + 'FirstStartAt'] || config.firstStartAt || ''),
        offset: (castle.scheduleOffsetHours || 0) * 60 * MINUTE,
        interval: positive(config.intervalDays, 7) * DAY,
        applicationLead: Math.max(0, Number(config.registrationLeadMinutes ?? 1440) || 0) * MINUTE,
        botAssemblyLead: positive(config.botAssemblyLeadMinutes, 20) * MINUTE,
        duration: positive(config.durationMinutes, 120) * MINUTE
    };
}

function firstWindow(now, config) {
    if (Number.isFinite(config.firstStart)) {
        return config.firstStart + Math.max(0, Math.ceil((now - config.duration - config.firstStart + 1) /
            config.interval)) * config.interval;
    }
    const anchor = SUNDAY_UTC + config.offset;
    return anchor + Math.ceil((now + config.applicationLead + 1 - anchor) / config.interval) * config.interval;
}

function position(actor) {
    return { locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ(), head: actor.fetchHead?.() || 0 };
}

function contains(coords, zone) {
    if (zone.areas) return zone.areas.some(area => contains(coords, area));
    const [minX, minY, minZ, maxX, maxY, maxZ] = zone.bounds || zone;
    if (!(coords.locX >= minX && coords.locX <= maxX && coords.locY >= minY && coords.locY <= maxY
        && coords.locZ >= minZ && coords.locZ <= maxZ)) return false;
    if (!zone.points) return true;
    const { locX: x, locY: y } = coords;
    let inside = false;
    for (let i = 0, j = zone.points.length - 1; i < zone.points.length; j = i++) {
        const [ax, ay] = zone.points[j], [bx, by] = zone.points[i];
        if ((ay > y) !== (by > y) && x < ax + (bx - ax) * (y - ay) / (by - ay)) inside = !inside;
    }
    return inside;
}

function distance(first, second) {
    return Math.hypot(first.locX - second.locX, first.locY - second.locY, first.locZ - second.locZ);
}

function side(state, clanId) {
    if (!clanId) return null;
    if (clanId === state.owner) return 'defender';
    const entry = state.registrations[clanId];
    if (entry === 'attacker' || state.battle?.formerOwners.includes(clanId)) return 'attacker';
    if (entry === 'defender' && (!state.battle || state.battle.originalOwner === state.owner)) return 'defender';
    if (entry === 'defender') return 'attacker';
    return null;
}

function rivalHeadquarters(state, clanId) {
    return Object.entries(state.battle?.flags || {})
        .filter(([id, flag]) => Number(id) !== clanId && flag.hp > 0)
        .map(([id, flag]) => ({ clanId: Number(id), destination: flag.position }));
}

function freshBattle(owner) {
    return { originalOwner: owner, captured: false, formerOwners: [], flags: {}, doors: {}, towers: {}, deadGuards: {} };
}

function firstState(now, config) {
    const startsAt = firstWindow(now, config);
    return { startsAt, endsAt: startsAt + config.duration, owner: 0, registrations: {}, battle: null };
}

function nextStartAt(startsAt, now, interval, applicationLead = 0) {
    const skipped = Math.max(1, Math.floor((now + applicationLead - startsAt) / interval) + 1);
    return startsAt + skipped * interval;
}

function nextState(state, now, config) {
    const startsAt = nextStartAt(state.startsAt, now, config.interval, config.applicationLead);
    return { startsAt, endsAt: startsAt + config.duration, owner: state.owner, registrations: {}, battle: null,
        ...(state.residence ? { residence: structuredClone(state.residence) } : {}) };
}

function exitRestart(castle = GLUDIO) {
    return castle.exit || require('../World/TownRespawn').towns.gludin_village;
}

const STRIFE_MERCENARY_SKILLS = [
    ...[12725, 12730, 12755, 12760].map(npcId => ({ npcId, skillId: 4027, level: 1 })),
    ...[12726, 12731, 12756, 12761].map(npcId => ({ npcId, skillId: 4026, level: 1 }))
];

module.exports = {
    GLUDIO, CASTLES, NPC_TEMPLATES, MANAGED_NPCS, guardSkills: [...catalog.guardSkills, ...STRIFE_MERCENARY_SKILLS],
    MIN_CLAN_LEVEL, SEAL, HEADQUARTERS, SIEGE_SUMMONS, SIEGE_WEAPON_SKILLS,
    settings, position, contains, distance, side, rivalHeadquarters, freshBattle, firstState, nextStartAt, nextState, exitRestart,
    territoryCastleId, isSiegeBotMember
};
