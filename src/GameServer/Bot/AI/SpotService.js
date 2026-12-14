const { SPOT_CELL_SIZE, CLIENT_VISIBILITY_RADIUS } = invoke('GameServer/World/WorldConstants');
const MAX_WALK_SPOT_DISTANCE = 12000;
const SPOT_ARRIVAL_RADIUS = 1000;
const MIN_ELIGIBLE_DENSITY = 3;
const GRID_SPOT_ID = /^(-?\d+)_(-?\d+)(?::.+)?$/;
const SpotIndex = invoke('GameServer/Bot/AI/SpotIndex');
const WorldAreaCatalog = invoke('GameServer/World/WorldAreaCatalog');
const BotRaidSafety = invoke('GameServer/Bot/AI/BotRaidSafety');
const BotHuntingTargetPolicy = invoke('GameServer/Bot/AI/BotHuntingTargetPolicy');
const BotPullEstimate = invoke('GameServer/Bot/AI/BotPullEstimate');
const GameTime = invoke('GameServer/World/GameTime');

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanSpotDistance2D',
    'botAiPlanSpotLevelMix',
    'botAiPlanSpotHuntBand',
    'botAiPlanSpotEligibleDensity',
    'botAiPlanSpotLevelFit',
    'botAiPlanSpotIsSuitable',
    'botAiPlanSpotBuildSpots',
    'botAiPlanSpotArrivalCandidates'
])();

const anonymousStateIds = new WeakMap();
let nextAnonymousStateId = 1;
const EMPTY_F64 = new Float64Array(0);
const optNum = (v) => (v == null ? undefined : Number(v));

function distance2d(a, b) {
    if (!a || !b) return 0;
    return addon.botAiPlanSpotDistance2D(a.locX, a.locY, b.locX, b.locY);
}

function locFromActor(actor) {
    return {
        locX: actor.fetchLocX(),
        locY: actor.fetchLocY(),
        locZ: actor.fetchLocZ()
    };
}

const levelMixes = new WeakMap();
const packedCounts = new WeakMap();
function packCounts(counts) {
    let packed = packedCounts.get(counts);
    if (!packed) {
        const entries = Object.entries(counts);
        const levels = new Float64Array(entries.length);
        const vals = new Float64Array(entries.length);
        for (let i = 0; i < entries.length; i++) {
            levels[i] = Number(entries[i][0]);
            vals[i] = Number(entries[i][1]) || 0;
        }
        packed = { has: entries.length > 0, levels, vals };
        packedCounts.set(counts, packed);
    }
    return packed;
}

function spotCountInputs(spot) {
    const counts = spot?.levelCounts;
    const packed = counts && typeof counts === 'object' ? packCounts(counts) : null;
    const min = Number(spot?.minLevel || 1);
    const max = Number(spot?.maxLevel || min);
    const avg = Number(spot?.avgLevel || spot?.minLevel || 1);
    return {
        has: packed?.has || false,
        levels: packed ? packed.levels : EMPTY_F64,
        vals: packed ? packed.vals : EMPTY_F64,
        min, max, avg,
        density: Number(spot?.density || 0)
    };
}

function levelMix(spot) {
    const counts = spot?.levelCounts;
    if (counts && typeof counts === 'object') {
        let mix = levelMixes.get(counts);
        if (mix === undefined) {
            const p = packCounts(counts);
            mix = p.has ? addon.botAiPlanSpotLevelMix(p.levels, p.vals, Number(spot?.minLevel || 1), Number(spot?.maxLevel || 1)) : null;
            levelMixes.set(counts, mix);
        }
        if (mix) return mix;
    }
    const min = Number(spot?.minLevel || 1);
    return { low: min, high: Number(spot?.maxLevel || min) };
}

function identitySeedForState(state) {
    for (const value of [state?.characterId, state?.name, state?.stats?.generatedIndex]) {
        if (value !== null && value !== undefined && value !== '') return String(value);
    }
    if (!state || typeof state !== 'object') return 'anonymous:primitive';
    if (!anonymousStateIds.has(state)) anonymousStateIds.set(state, nextAnonymousStateId++);
    return `anonymous:${anonymousStateIds.get(state)}`;
}

function partitionedAreaAt(loc) {
    const area = WorldAreaCatalog.resolve(loc);
    if (!area?.tags?.some((tag) => tag === 'catacomb' || tag === 'party_required')) return null;
    return area;
}

function cellAt(loc) {
    const gx = Math.floor(Number(loc.locX) / SPOT_CELL_SIZE);
    const gy = Math.floor(Number(loc.locY) / SPOT_CELL_SIZE);
    const area = partitionedAreaAt(loc);
    return { key: `${gx}_${gy}${area ? `:${area.id}` : ''}`, gx, gy, area };
}

function huntBand(targetLevel, options = {}) {
    return addon.botAiPlanSpotHuntBand(
        Number(targetLevel),
        optNum(options.minLevelGap),
        optNum(options.maxLevelGap)
    );
}

function eligibleDensity(spot, targetLevel, options = {}) {
    if (!spot) return 0;
    const inp = spotCountInputs(spot);
    return addon.botAiPlanSpotEligibleDensity(
        inp.has, inp.levels, inp.vals, inp.min, inp.max, inp.density,
        Number(targetLevel), optNum(options.minLevelGap), optNum(options.maxLevelGap)
    );
}

function levelFit(spot, targetLevel, options = {}) {
    const inp = spotCountInputs(spot);
    return addon.botAiPlanSpotLevelFit(
        inp.has, inp.levels, inp.vals, inp.min, inp.max, inp.avg, inp.density,
        Number(targetLevel), optNum(options.minLevelGap), optNum(options.maxLevelGap)
    );
}

// Mobs per hour one spawn gives back: 3600 / its respawn seconds, scaled by periodShare.
function respawnsPerHour(npc) {
    const spawn = (npc?.spawnDefinition || npc?.minionLeader?.spawnDefinition)?.spawn;
    const respawn = Number(spawn?.respawn) || 0;
    return respawn > 0 ? 3600 / respawn * GameTime.periodShare(spawn.period) : 0;
}

function isSuitable(spot, targetLevel, options = {}) {
    if (!spot) return false;
    const inp = spotCountInputs(spot);
    return addon.botAiPlanSpotIsSuitable(
        inp.has, inp.levels, inp.vals, inp.min, inp.max, inp.avg, inp.density,
        Number(targetLevel), optNum(options.minLevelGap), optNum(options.maxLevelGap),
        optNum(options.minEligibleDensity), optNum(options.minEligibleRatio)
    );
}

const SpotService = {
    MAX_WALK_SPOT_DISTANCE,
    SPOT_ARRIVAL_RADIUS,
    respawnsPerHour,
    spots: null,

    reset() {
        this.spots = null;
    },

    ensureIndexed() {
        if (this.spots) return this.spots;

        const World = invoke('GameServer/World/World');
        if (!Array.isArray(World?.npc?.definitions)) return [];
        const SocialAggro = invoke('GameServer/Npc/SocialAggro');
        const NpcAggro = invoke('GameServer/Npc/NpcAggro');
        const MinionManager = invoke('GameServer/World/RaidBossMinionManager');
        const floorBound = Math.max(SocialAggro.MAX_ASSIST_Z_DIFFERENCE, NpcAggro.MAX_AGGRO_Z_DIFFERENCE);
        const spawns = invoke('GameServer/World/Generics/SpawnNpcs').catalogueSpawns(World);
        const spawnItems = [];
        const spawnRecords = [];

        const index = (npc) => {
            if (!npc.fetchAttackable || !npc.fetchAttackable()) return;
            if (BotRaidSafety.isProtectedRaidEntity(npc)) return;
            if (!BotHuntingTargetPolicy.canHunt(npc)) return;

            const loc = {
                locX: npc.fetchLocX(),
                locY: npc.fetchLocY(),
                locZ: npc.fetchLocZ()
            };
            const cell = cellAt(loc);
            const name = npc.fetchName();
            const selfId = Number(npc.fetchSelfId?.() || 0);
            const recordIdx = spawnRecords.length;
            spawnRecords.push(BotPullEstimate.record(npc));
            spawnItems.push({
                cellKey: cell.key,
                gx: cell.gx,
                gy: cell.gy,
                suffix: cell.area ? `:${cell.area.id}` : '',
                areaId: cell.area?.id ?? undefined,
                x: loc.locX,
                y: loc.locY,
                z: loc.locZ,
                level: npc.fetchLevel(),
                name,
                selfId,
                npcKey: selfId ? `id:${selfId}` : `name:${name}`,
                production: respawnsPerHour(npc),
                recordIdx
            });
        };
        spawns.forEach(index);

        const built = addon.botAiPlanSpotBuildSpots(spawnItems, floorBound, CLIENT_VISIBILITY_RADIUS, SPOT_CELL_SIZE);
        this.spots = built.spots.map((s) => {
            const arrivalPoints = [];
            for (let i = 0; i < s.arrivalXyz.length; i += 3) {
                arrivalPoints.push({ locX: s.arrivalXyz[i], locY: s.arrivalXyz[i + 1], locZ: s.arrivalXyz[i + 2] });
            }
            const levelCounts = {};
            for (const lc of s.levelCounts) levelCounts[lc.level] = lc.count;
            return WorldAreaCatalog.decorateSpot({
                id: s.id,
                name: s.name,
                center: { locX: s.centerX, locY: s.centerY, locZ: s.centerZ },
                minLevel: s.minLevel,
                maxLevel: s.maxLevel,
                avgLevel: s.avgLevel,
                density: s.density,
                npcNames: s.npcNames,
                npcSelfIds: s.npcSelfIds,
                npcEntries: s.npcEntries,
                arrivalPoints,
                levelCounts,
                dominantLevels: s.dominantLevels,
                partitionedAreaId: s.partitionedAreaId ?? null,
                floor: s.floor ? { cell: s.floor.cell, low: s.floor.low ?? null, high: s.floor.high ?? null } : null,
                joins: s.joins ? s.joins.map((j) => ({ id: j.id, cell: j.cell, low: j.low ?? null, high: j.high ?? null })) : null,
                spawnArea: s.spawnArea ?? null,
                records: s.recordIndices.map((idx) => spawnRecords[idx])
            });
        });

        const pulls = BotPullEstimate.annotate(this.spots, {
            assistZ: SocialAggro.MAX_ASSIST_Z_DIFFERENCE,
            aggroRadius: NpcAggro.AGGRO_RADIUS,
            aggroZ: NpcAggro.MAX_AGGRO_Z_DIFFERENCE
        }, BotPullEstimate.minionJoiners(MinionManager.groupsByBoss));
        utils.infoSuccess('Spots', '%d spots (%d cells, %d floors split off, %d fragments joined, %d spawns), pull table %d of %d entries above one (~%d KB per copy)',
            this.spots.length, built.cellCount, built.splitFloors,
            built.joinedFragments, spawns.length, pulls.pulls, pulls.entries, Math.ceil(pulls.pulls * 16 / 1024));

        return this.spots;
    },

    idleMobs(npcs) {
        return npcs.filter(npc => !BotRaidSafety.isProtectedRaidEntity(npc) && npc.fetchAttackable?.() && !npc.isDead?.() && !npc.fetchDestId?.());
    },

    idlePack(npcs) {
        const SocialAggro = invoke('GameServer/Npc/SocialAggro');
        const NpcAggro = invoke('GameServer/Npc/NpcAggro');
        return BotPullEstimate.packIndex(this.idleMobs(npcs).map(BotPullEstimate.record), { assistZ: SocialAggro.MAX_ASSIST_Z_DIFFERENCE,
            aggroRadius: NpcAggro.AGGRO_RADIUS, aggroZ: NpcAggro.MAX_AGGRO_Z_DIFFERENCE });
    },

    livePull(npc, pack) {
        return BotPullEstimate.packPull(BotPullEstimate.record(npc), pack);
    },

    findById(id) {
        return SpotIndex.spotById(this.ensureIndexed(), id);
    },

    findCurrentSpot(loc, spots = null) {
        if (!loc || !Number.isFinite(Number(loc.locX)) || !Number.isFinite(Number(loc.locY))) return null;
        return SpotIndex.spotAt(spots || this.ensureIndexed(), cellAt(loc).key, Number(loc.locZ));
    },

    standingSpot(state, spots = null) {
        const catalog = spots || this.ensureIndexed();
        const declared = SpotIndex.spotById(catalog, state?.spotId || '');
        const loc = state?.loc;
        const placed = !!loc && Number.isFinite(Number(loc.locX)) && Number.isFinite(Number(loc.locY));
        if (!placed) return declared;
        if (declared?.raidBoss === true && this.arrivedAt(declared, loc)) return declared;
        return this.findCurrentSpot(loc, catalog) || (declared && this.arrivedAt(declared, loc) ? declared : null);
    },

    arrivedAt(spot, loc) {
        if (!spot?.center) return false;
        const ground = spot.raidBoss === true || GRID_SPOT_ID.test(String(spot.id || ''));
        return (ground && this.containsLocation(spot, loc)) || distance2d(spot.center, loc) <= SPOT_ARRIVAL_RADIUS;
    },

    containsLocation(spot, loc) {
        if (!loc || !['locX', 'locY', 'locZ'].every(key => Number.isFinite(Number(loc[key])))) return false;
        if (spot?.raidBoss === true) {
            return !!spot.center
                && distance2d(spot.center, loc) <= 1200
                && Math.abs(Number(spot.center.locZ) - Number(loc.locZ)) <= 500;
        }
        if (!GRID_SPOT_ID.test(String(spot?.id || ''))) return true;
        const own = spot.floor || spot.joins ? spot : SpotIndex.spotById(this.spots, spot.id) || spot;
        return SpotIndex.covers(own, cellAt(loc).key, Number(loc.locZ));
    },

    assignSpot(session, spot) {
        if (!spot) return null;
        const moved = spot.id !== session.currentSpot?.id;
        session.currentSpot = {
            id: spot.id,
            name: spot.name,
            center: { ...spot.center },
            minLevel: spot.minLevel,
            maxLevel: spot.maxLevel,
            avgLevel: spot.avgLevel,
            density: spot.density,
            npcNames: [...spot.npcNames],
            tags: [...(spot.tags || [])],
            tagsAuthoritative: spot.tagsAuthoritative === true,
            area: spot.area ? { ...spot.area } : null,
            floor: spot.floor || null,
            joins: spot.joins || null,
            route: spot.route || null
        };
        if (moved) invoke('GameServer/Bot/Population/BotLifeState').notifyNearFacts(session, 'near_spot');
        return session.currentSpot;
    },

    leaveSpot(session) {
        const had = session.currentSpot != null;
        session.currentSpot = null;
        if (had) invoke('GameServer/Bot/Population/BotLifeState').notifyNearFacts(session, 'near_left');
    },

    randomPointNear(spot, radius = 900) {
        const GeodataEngine = invoke('GameServer/Geodata/GeodataEngine');
        const angle = Math.random() * Math.PI * 2;
        const dist = Math.random() * radius;
        const locX = Math.round(spot.center.locX + Math.cos(angle) * dist);
        const locY = Math.round(spot.center.locY + Math.sin(angle) * dist);

        return {
            locX,
            locY,
            locZ: GeodataEngine.getHeight(locX, locY, spot.center.locZ)
        };
    },

    arrivalPointForState(state, spot) {
        if (!spot?.center) return null;
        const GeodataEngine = invoke('GameServer/Geodata/GeodataEngine');
        const points = spot.arrivalPoints?.length ? spot.arrivalPoints : [spot.center];
        const xyz = new Float64Array(points.length * 3);
        for (let i = 0; i < points.length; i++) {
            xyz[i * 3] = Number(points[i].locX);
            xyz[i * 3 + 1] = Number(points[i].locY);
            xyz[i * 3 + 2] = Number(points[i].locZ);
        }
        const cands = addon.botAiPlanSpotArrivalCandidates(identitySeedForState(state), String(spot.id || ''), xyz, SPOT_CELL_SIZE);
        for (let i = 0; i < cands.length; i++) {
            const c = cands[i];
            const offset = { locX: c.pointX, locY: c.pointY, locZ: GeodataEngine.getHeight(c.pointX, c.pointY, c.anchorZ) };
            if (this.containsLocation(spot, offset)) return offset;
            const grounded = { locX: c.anchorX, locY: c.anchorY, locZ: GeodataEngine.getHeight(c.anchorX, c.anchorY, c.anchorZ) };
            if (this.containsLocation(spot, grounded)) return grounded;
            const anchor = { locX: c.anchorX, locY: c.anchorY, locZ: c.anchorZ };
            if (this.containsLocation(spot, anchor)) return anchor;
        }
        return null;
    },

    arrivalPointsForParty(members, spot) {
        const anchor = this.arrivalPointForState(members[0], spot);
        if (!anchor) return null;
        const shared = { ...spot, arrivalPoints: [anchor] };
        const result = {};
        for (const member of members) {
            const point = this.arrivalPointForState(member, shared);
            const compact = point && Math.hypot(point.locX - anchor.locX, point.locY - anchor.locY) <= 400
                && Math.abs(point.locZ - anchor.locZ) <= 100;
            result[String(member.characterId)] = compact ? point : { ...anchor };
        }
        return result;
    },

    describe(spot) {
        if (!spot) return 'unknown spot';
        return `${spot.name} (Lv ${spot.minLevel}-${spot.maxLevel}, density ${spot.density})`;
    },

    MIN_ELIGIBLE_DENSITY,
    distance2d,
    eligibleDensity,
    levelMix,
    huntBand,
    isSuitable,
    levelFit,
    locFromActor
};

module.exports = SpotService;
