const { zones } = require('../../../../data/World/c4_water_zones.json');
const ServerResponse = invoke('GameServer/Network/Response');
const EffectStats = invoke('GameServer/Effects/EffectStats');
const ConsoleText = invoke('GameServer/ConsoleText');

const BASE_BREATH_MS = 60000;
const DROWN_TICK_MS = 1000;

const REGION_SIZE = 32768;
const minWaterZ = Math.min(...zones.map(zone => zone.minZ));
const maxWaterZ = Math.max(...zones.map(zone => zone.maxZ));
const regionOf = coordinate => Math.floor(coordinate / REGION_SIZE);
const zonesByRegion = new Map();
for (const zone of zones) {
    for (let regionX = regionOf(zone.minX); regionX <= regionOf(zone.maxX); regionX++) {
        for (let regionY = regionOf(zone.minY); regionY <= regionOf(zone.maxY); regionY++) {
            const key = `${regionX}:${regionY}`;
            if (!zonesByRegion.has(key)) zonesByRegion.set(key, []);
            zonesByRegion.get(key).push(zone);
        }
    }
}

function inWaterZone(x, y, z) {
    if (z < minWaterZ || z > maxWaterZ) return false;
    const nearby = zonesByRegion.get(`${regionOf(x)}:${regionOf(y)}`);
    // All Lisvus water polygons are rectangles. ZoneNPoly excludes the
    // upper XY edges, while ZoneCuboid includes them.
    return nearby?.some(zone => z >= zone.minZ && z <= zone.maxZ
        && x >= zone.minX && y >= zone.minY && (zone.shape === 'Cuboid'
            ? x <= zone.maxX && y <= zone.maxY
            : x < zone.maxX && y < zone.maxY)) === true;
}

function stop(actor, session) {
    const wasUnderwater = actor.stateWater;
    clearTimeout(actor.waterTimer);
    actor.waterTimer = undefined;
    actor.stateWater = false;
    if (wasUnderwater && !session?.socket?.destroyed) session?.dataSendToMe?.(ServerResponse.skillDurationBar(0, 2));
}

function updateWaterState(session, actor, underwater) {
    if (!underwater) {
        if (actor.stateWater) stop(actor, session);
        return;
    }
    if (actor.stateWater || actor.state?.fetchDead?.()) return;

    // Lisvus computes breathing time once, when entering the water.
    const duration = Math.max(0, Math.floor(BASE_BREATH_MS * EffectStats.multiplier(actor, 'breath')
        + EffectStats.add(actor, 'breathAdd')));
    actor.stateWater = true;
    session.dataSendToMe(ServerResponse.skillDurationBar(duration, 2));
    const tick = () => {
        if (session.actor !== actor || !actor.stateWater || actor.state?.fetchDead?.()) {
            stop(actor);
            return;
        }
        const damage = Math.max(1, actor.fetchMaxHp() / 100);
        invoke(path.actor).receivedHit(session, actor, damage, { source: null });
        ConsoleText.transmit(session, ConsoleText.caption.drownDamage, [
            { kind: ConsoleText.kind.number, value: Math.floor(damage) }
        ]);
        if (actor.stateWater && !actor.state?.fetchDead?.()) {
            actor.waterTimer = setTimeout(tick, DROWN_TICK_MS);
            actor.waterTimer.unref?.();
        }
    };
    actor.waterTimer = setTimeout(tick, duration);
    actor.waterTimer.unref?.();
}

function underwaterCheck(session, actor) {
    const wasUnderwater = actor.stateWater === true;
    updateWaterState(session, actor, inWaterZone(actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ()));
    if (wasUnderwater !== (actor.stateWater === true)) {
        session.dataSendToOthers?.(ServerResponse.charInfo(actor), actor);
    }
}

module.exports = underwaterCheck;
module.exports.stop = stop;
module.exports.inWaterZone = inWaterZone;
