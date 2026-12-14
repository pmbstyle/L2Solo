'use strict';
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botActivationPlaceConstants', 'botActivationPlaceRoadSteps', 'botActivationPlaceRallyIndices',
    'botActivationPlaceMobAnchors', 'botActivationPlaceRingCandidates',
    'botActivationPlaceResolvePlan', 'botActivationPlaceGroupValid'
])();
const C = addon.botActivationPlaceConstants();
const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const SpotService = invoke('GameServer/Bot/AI/SpotService');
const Geo = invoke('GameServer/Geodata/GeodataEngine');
const Metrics = invoke('GameServer/Bot/Population/PopulationMetrics');
const PartyHuntingTarget = invoke('GameServer/Bot/Population/PartyHuntingTarget');
const TownTransitPolicy = invoke('GameServer/Bot/AI/TownTransitPolicy');
const SUMMONED_RADII = [48, 80, 128, 192, 256];

function toLoc(loc) {
    if (!loc) return null;
    const { locX, locY, locZ } = loc;
    if (locX == null || locY == null || locZ == null) return null;
    if (String(locX).trim() === '' || String(locY).trim() === '' || String(locZ).trim() === '') return null;
    const x = Number(locX), y = Number(locY), z = Number(locZ);
    return Number.isFinite(x) && Number.isFinite(y) && Number.isFinite(z) ? { locX: x, locY: y, locZ: z } : null;
}

function physicalSpot(loc) {
    if (loc && loc.locX != null && loc.locY != null
        && Number.isFinite(Number(loc.locX)) && Number.isFinite(Number(loc.locY))
        && typeof globalThis.utils?.isInTownZone === 'function'
        && globalThis.utils.isInTownZone(loc.locX, loc.locY)) return null;
    return SpotService.findCurrentSpot(loc) || null;
}

const distance = (a, b) => Math.hypot(a.locX - b.locX, a.locY - b.locY);

function floor(loc, above, below = C.floorBelow) {
    const valid = toLoc(loc);
    if (!valid) return null;
    const locX = Math.round(valid.locX), locY = Math.round(valid.locY), locZ = valid.locZ;
    let cell = Geo.getCellData(locX, locY, locZ);
    if (!Geo.hasGeo(locX, locY)) return null;
    if (cell.z > locZ + above) {
        const under = Geo.getCellData(locX, locY, 2 * locZ - cell.z);
        cell = under.z <= locZ + above && under.z >= locZ - below ? under : Geo.getCellData(locX, locY, locZ - below / 2);
    }
    return cell.nswe && Number.isFinite(cell.z) && cell.z <= locZ + above && cell.z >= locZ - below
        ? { locX, locY, locZ: cell.z } : null;
}

const samplePoint = (anchor, minRadius, maxRadius) => {
    const angle = Math.random() * Math.PI * 2, radius = minRadius + Math.random() * (maxRadius - minRadius);
    return { locX: Math.round(anchor.locX + Math.cos(angle) * radius), locY: Math.round(anchor.locY + Math.sin(angle) * radius), locZ: anchor.locZ };
};

const connected = (from, to) => Geo.canWalkStraight(from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ)
    && Geo.canWalkStraight(to.locX, to.locY, to.locZ, from.locX, from.locY, from.locZ);

function clear(center) {
    if (!center) return null;
    for (const [dx, dy] of [[16, 0], [-16, 0], [0, 16], [0, -16]]) {
        const edge = floor({ locX: center.locX + dx, locY: center.locY + dy, locZ: center.locZ }, C.cellStep, C.cellStep);
        if (!edge || !connected(center, edge)) return null;
    }
    return center;
}

const ground = (loc, above) => clear(floor(loc, above));

function roadStepBack(loc, from) {
    const a = toLoc(loc), b = toLoc(from);
    if (!a || !b) return null;
    for (const candidate of addon.botActivationPlaceRoadSteps(a, b)) {
        const point = ground(candidate, C.roadAbove);
        if (point) return point;
    }
    return null;
}

function spotRally(spot, loc, stands) {
    const from = toLoc(loc);
    if (!from) return null;
    const valid = (spot.arrivalPoints || []).filter(p => toLoc(p));
    const points = valid.length ? addon.botActivationPlaceRallyIndices(valid.map(toLoc), from).map(i => valid[i]) : [];
    if (spot.raidBoss !== true && spot.center) points.push(spot.center);
    for (const point of points) {
        const rally = stands(point);
        if (rally) return rally;
    }
    return null;
}

const onHeldSpot = (state, spot) => !!spot && spot.raidBoss !== true
    && Array.isArray(spot.npcEntries) && SpotService.containsLocation(spot, state.loc);

function huntedMobs(state, spot) {
    const npcId = PartyHuntingTarget.competitionNpcId(null, state, spot);
    if (!npcId) return [];
    const from = { locX: Number(state.loc.locX), locY: Number(state.loc.locY), locZ: Number(state.loc.locZ) }, mobs = [];
    for (const npc of invoke('GameServer/World/World').fetchNpcsInRadius(from.locX, from.locY, C.mobScan)) {
        if (Number(npc.fetchSelfId?.()) !== npcId || npc.isDead?.()) continue;
        const loc = { locX: npc.fetchLocX(), locY: npc.fetchLocY(), locZ: npc.fetchLocZ() };
        if (SpotService.containsLocation(spot, loc)) mobs.push(loc);
    }
    return addon.botActivationPlaceMobAnchors(mobs, from);
}

const crowded = (loc, gap = C.bodyGap) => invoke('GameServer/World/World').actorSessionsNear(loc, gap).length > 0;

function recoverSiegeLocation(source, {
    accept = () => true, radii = [16, 32, 48, 64, 96, 128], directions = 8, bodyGap = C.bodyGap
} = {}) {
    const src = toLoc(source);
    if (!src) return null;
    const anchor = floor(src, C.placeAbove, C.cellStep);
    const barriers = require('../../Siege/Barriers');
    for (const candidate of addon.botActivationPlaceRingCandidates(src, radii, directions, false)) {
        const loc = clear(floor(candidate, C.placeAbove, C.cellStep));
        if (!loc || barriers.blocks(src.locX, src.locY, src.locZ, loc.locX, loc.locY, loc.locZ) || crowded(loc, bodyGap)) continue;
        if (anchor && !Geo.canWalkStraight(anchor.locX, anchor.locY, anchor.locZ, loc.locX, loc.locY, loc.locZ)) continue;
        if (!accept(loc)) continue;
        return { loc, spot: physicalSpot(loc) };
    }
    return null;
}

function resolve(state, options = {}) {
    const fixed = options.keepStoreLocation === true;
    const summoned = options.forceNearPlayer === true && !fixed;
    const savedSpot = state?.spotId ? SpotService.findById(state.spotId)
        || (/^raid:\d+$/.test(state.spotId)
            ? invoke('GameServer/RaidBoss/RaidBossSourceCatalog').findById(state.spotId) : null) : null;
    const source = fixed ? (options.storeLoc || state?.loc)
        : options.forceNearPlayer ? options.playerLoc : state?.loc || savedSpot?.center;
    const player = options.playerLoc;
    if (player && !toLoc(player)) return null;
    if (fixed) {
        const loc = ground(source, C.placeAbove);
        return loc ? { loc, spot: physicalSpot(loc) } : null;
    }
    const raid = !summoned && savedSpot?.raidBoss === true;
    const bossFloor = raid ? floor(savedSpot.center, C.placeAbove) : null;
    if (raid && !bossFloor) return null;
    const rally = (point) => {
        const loc = ground(point, C.placeAbove);
        return loc && SpotService.containsLocation(savedSpot, loc) && connected(bossFloor, loc) ? loc : null;
    };
    const road = !summoned && !!options.roadFrom;
    const startTown = road && toLoc(source) && toLoc(options.roadFrom)
        ? TownTransitPolicy.townAt(options.roadFrom) : null;
    const inStartTown = !!startTown && TownTransitPolicy.townAt(source) === startTown;
    const plan = addon.botActivationPlaceResolvePlan({
        fixed, summoned, hasRoadFrom: Boolean(options.roadFrom), roadFromLanding: options.roadFromLanding === true,
        inStartTown, roadDistFromStart: road && options.roadFromLanding === true && !inStartTown ? distance(source, options.roadFrom) : 0,
        raid, onHeldSpot: onHeldSpot(state, savedSpot), group: options.group === true, aroundLead: options.aroundLead === true,
        finiteSource: Boolean(toLoc(source)), finiteRoadFrom: Boolean(toLoc(options.roadFrom)),
        hasPlacementRadiusOpt: options.placementRadius != null, placementRadiusOpt: Number(options.placementRadius),
        minPlayerDistance: Number(Config.activationMinPlayerDistance), configPlacementRadius: Number(Config.activationPlacementRadius)
    });
    const playerLoc = player ? toLoc(player) : null;
    const acceptable = (point, from) => {
        if (playerLoc) {
            const dist = distance(point, playerLoc);
            if (dist < plan.nearest || dist > Config.activationRadius) return null;
        }
        const loc = ground(point, C.floorBelow);
        if (!loc || (raid && !SpotService.containsLocation(savedSpot, loc)) || !connected(from, loc)) return null;
        return { loc, spot: physicalSpot(loc) };
    };
    const mobs = plan.hunter ? huntedMobs(state, savedSpot) : [];
    for (let i = 0; mobs.length && i < Config.activationPlacementAttempts; i++) {
        const mob = floor(mobs[i % mobs.length], C.placeAbove);
        if (!mob) continue;
        const placement = acceptable(samplePoint(mob, C.mobNear, C.mobFar), mob);
        if (placement && SpotService.containsLocation(savedSpot, placement.loc) && !crowded(placement.loc)) {
            return { loc: placement.loc, spot: savedSpot };
        }
    }
    const around = (anchor) => {
        if (summoned) {
            for (const cand of addon.botActivationPlaceRingCandidates(anchor, SUMMONED_RADII, 8, true)) {
                const placement = acceptable(cand, anchor);
                if (placement) return placement;
            }
        }
        if (options.preferAnchor === true) {
            const placement = acceptable(anchor, anchor);
            if (placement) return placement;
        }
        for (let i = 0; i < Config.activationPlacementAttempts; i++) {
            const placement = acceptable(samplePoint(anchor, 0, plan.placementRadius), anchor);
            if (placement) return placement;
        }
        return acceptable(anchor, anchor);
    };
    if (inStartTown) {
        const start = ground(options.roadFrom, C.placeAbove);
        const placement = start && around(start);
        if (placement) Metrics.recordWalkerStartTownPlacement();
        return placement;
    }
    let anchor = raid ? rally(source) : floor(source, plan.anchorAbove);
    if (anchor && plan.recoveryKind && !raid && !clear(anchor)) anchor = null;
    if (anchor || !plan.recoveryKind) return anchor ? around(anchor) : null;
    anchor = plan.recoveryKind === 'road' ? roadStepBack(source, options.roadFrom)
        : spotRally(savedSpot, source, raid ? rally : (point) => {
            const loc = ground(point, C.placeAbove);
            return loc && SpotService.containsLocation(savedSpot, loc) ? loc : null;
        });
    const placement = anchor && around(anchor);
    if (placement) {
        if (plan.recoveryKind === 'road') Metrics.recordWalkerRoadStepBack();
        else Metrics.recordSpotPlaceRecovery();
    }
    return placement;
}

function resolveGroup(states, leadIndex, options, spread) {
    const lead = module.exports.resolve(states[leadIndex],
        { ...options, group: true, preferAnchor: true, placementRadius: C.leadRadius })
        || module.exports.resolve(states[leadIndex], { ...options, group: true });
    if (!lead) return null;
    const placements = states.map((state, index) => index === leadIndex ? lead
        : module.exports.resolve({ ...state, loc: lead.loc },
            { ...options, group: true, aroundLead: true, placementRadius: C.groupRadius }));
    return addon.botActivationPlaceGroupValid(lead.loc, placements.map(p => (p ? p.loc : undefined)), Number(spread))
        ? placements : null;
}

module.exports = { resolve, resolveGroup, recoverSiegeLocation };
