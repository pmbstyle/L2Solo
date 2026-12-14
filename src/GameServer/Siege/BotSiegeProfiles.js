'use strict';

const NativeAddon = require('../../NativeAddon');
const { GLUDIO, CASTLES } = require('./Rules');

const requireSiegeAddon = NativeAddon.createRequiredLoader([
    'siegeStaticProfile',
    'siegeStandardLayout'
]);

const transformPoint = (pt, origin, target, rotation) => {
    const dx = pt.locX - origin.locX;
    const dy = pt.locY - origin.locY;
    const [rx, ry] = rotation === 32768 ? [-dx, -dy] : [-dy, dx];
    return { locX: target.locX + rx, locY: target.locY + ry, locZ: target.locZ + pt.locZ - origin.locZ };
};

const transformBounds = (bounds, origin, target, rotation) => {
    const a = transformPoint({ locX: bounds[0], locY: bounds[1], locZ: bounds[2] }, origin, target, rotation);
    const b = transformPoint({ locX: bounds[3], locY: bounds[4], locZ: bounds[5] }, origin, target, rotation);
    return [Math.min(a.locX, b.locX), Math.min(a.locY, b.locY), a.locZ, Math.max(a.locX, b.locX), Math.max(a.locY, b.locY), b.locZ];
};

const point = (locX, locY, locZ) => ({ locX, locY, locZ });

function hydrateStaticProfile(id) {
    const raw = requireSiegeAddon().siegeStaticProfile(id);
    if (!raw) return undefined;
    if (Array.isArray(raw.crystalRooms)) {
        raw.crystalRooms = Object.fromEntries(raw.crystalRooms.map(c => [c.key, { door: c.door, post: c.post }]));
    }
    const towers = [raw.outerTower, raw.innerTower].filter(Boolean);
    if (Array.isArray(raw.approaches)) {
        for (const approach of raw.approaches) {
            if (!approach.towers) approach.towers = id === 1 ? towers : [raw.steps.find(s => s.tower)?.tower].filter(Boolean);
        }
    }
    if (id === 1) {
        raw.steps = standardSteps(raw);
    }
    return raw;
}

const profiles = new Map([1, 5, 7].map(id => [id, hydrateStaticProfile(id)]));
const gludio = profiles.get(1);

function standardSteps(profile) {
    const { courtyard, outerTower, inner, innerYard, innerTower, sealHall, hall, seal, approaches } = profile;
    return [
        { phase: 'courtyard', zone: courtyard, entry: approaches[0].inside },
        { phase: 'outer_tower', tower: outerTower, entry: approaches[0].inside },
        { phase: 'inner', gate: inner },
        { phase: 'inner_yard', zone: innerYard, passage: inner },
        { phase: 'inner_tower', tower: innerTower, passage: inner },
        { phase: 'seal_hall', zone: sealHall, passage: inner },
        { phase: 'seal', anchor: hall, seal, entrances: profile.sealEntrances, passage: inner, teleportApproach: profile.teleportApproach }
    ];
}

function standardProfile(castle, { rotation, townWaypoints, bridgeBypass }) {
    const geo = invoke('GameServer/Geodata/GeodataEngine');
    const origin = GLUDIO.doors[0].position;
    const front = castle.doors.find(door => door.group === 'outer');
    const interior = castle.doors.find(door => door.group === 'inner');
    const walls = castle.doors.filter(door => door.group === 'wall');
    const target = front.position;
    const ground = from => {
        const to = transformPoint(from, origin, target, rotation);
        return { ...to, locZ: geo.getHeight(to.locX, to.locY, to.locZ) };
    };
    const zone = from => ({
        point: ground(from.point),
        bounds: transformBounds(from.bounds, origin, target, rotation)
    });
    const doorRoute = (from, door) => {
        const result = { door, outside: ground(from.outside), inside: ground(from.inside) };
        if (from.golem) result.golem = true;
        for (const key of ['bridgeEntry', 'golemDeploy', 'strike']) {
            if (from[key]) result[key] = ground(from[key]);
        }
        if (from.firingPoints) result.firingPoints = from.firingPoints.map(ground);
        if (from.counterfire) result.counterfire = from.counterfire.map(ground);
        if (from.via) result.via = from.via.map(ground);
        if (from.defenses) {
            result.defenses = from.defenses.map(defense => ({
                ...zone(defense), muster: ground(defense.muster), rally: ground(defense.rally),
                flanks: defense.flanks?.map(ground)
            }));
        }
        return result;
    };
    const outerTower = { id: gludio.outerTower.id, point: ground(gludio.outerTower.point) };
    const innerTower = { id: gludio.innerTower.id, point: ground(gludio.innerTower.point) };
    const profile = {
        id: castle.id, town: castle.town, townWaypoints, heading: (gludio.heading + rotation) % 65536,
        camp: ground(gludio.camp), courtyard: zone(gludio.courtyard), outerTower, innerTower,
        rearExit: gludio.rearExit.map(ground),
        approaches: [front, ...walls].map((door, index) => ({
            ...doorRoute(gludio.approaches[index], door.id), towers: [outerTower, innerTower]
        })),
        inner: doorRoute(gludio.inner, interior.id), innerYard: zone(gludio.innerYard),
        sealHall: zone(gludio.sealHall), hall: ground(gludio.hall), seal: ground(gludio.seal),
        sealEntrances: gludio.sealEntrances.map(ground), teleportApproach: ground(gludio.teleportApproach)
    };
    if (bridgeBypass) profile.approaches[0].bridgeBypass = bridgeBypass;
    profile.steps = standardSteps(profile);
    return profile;
}

function profileFor(id) {
    if (!profiles.has(id)) {
        const layout = requireSiegeAddon().siegeStandardLayout(id);
        if (layout) {
            profiles.set(id, standardProfile(CASTLES.find(castle => castle.id === id), layout));
        }
    }
    return profiles.get(id);
}

function advanceBetween(from, to, heading) {
    const angle = heading * Math.PI / 32768;
    return (to.locX - from.locX) * Math.cos(angle) + (to.locY - from.locY) * Math.sin(angle);
}

function onFieldSide(route, pt, origin = route.outside) {
    return (pt.locX - origin.locX) * (route.outside.locX - route.inside.locX)
        + (pt.locY - origin.locY) * (route.outside.locY - route.inside.locY) >= 0;
}

module.exports = { profileFor, advanceBetween, onFieldSide, point };
