const assert = require('assert');

require('../src/Global');

const SpotProfiles = invoke('GameServer/Bot/Population/SpotProfiles');
const SpotService = invoke('GameServer/Bot/AI/SpotService');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const DataCache = invoke('GameServer/DataCache');
const MarketOpportunity = invoke('GameServer/Bot/Economy/MarketOpportunity');
const GearAcquisitionPlanner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const PartyRequestPlanner = invoke('GameServer/Bot/Population/PartyRequestPlanner');
const ColdNpcPlanningCatalog = require('../src/GameServer/Bot/Population/ColdNpcPlanningCatalog');
const BotRoute = require('../src/GameServer/Bot/Population/BotRoute');
const { npcPlanningCatalogRows } = require('../src/GameServer/Bot/Population/ColdSimulationCoordinator');

DataCache.init();

const originalFindForState = SpotProfiles.findForState;
const originalFindCurrentSpot = SpotService.findCurrentSpot;
const originalArrivalPointForState = SpotService.arrivalPointForState;
const originalSafeFallbackForPlan = GearAcquisitionPlanner.safeFallbackForPlan;
const originalCachedState = LifeState.cachedState;
const originalEnsure = SpotProfiles.ensure;
// One search and its trip over the catalog `spots` (the route a far bot's
// step or a party run starts).
const routeFor = (state, currentSpot, party, members, spots = [], timestamp = Date.now()) =>
    BotRoute.route(state, currentSpot, party, members || [], { spots, timestamp });

try {
    const npcCatalogRows = npcPlanningCatalogRows();
    const npcCatalog = ColdNpcPlanningCatalog.createLookup(npcCatalogRows);
    assert(Object.isFrozen(npcCatalogRows), 'the coordinator NPC catalog snapshot must be immutable');
    assert(npcCatalogRows.length > 0 && npcCatalog.itemCount > 0,
        'the cold worker must receive concrete low-tier NPC equipment offers');
    assert(Buffer.byteLength(JSON.stringify(npcCatalogRows)) < 256 * 1024,
        'the compact NPC equipment catalog must fit within the bounded worker transport');

    const npcPlanFor = (level) => GearAcquisitionPlanner.planFor({
        characterId: 7000000 + level,
        level,
        adena: 500,
        currentRegion: 'Talking Island',
        stats: { classId: 0, role: 'dps' },
        inventory: { 57: { selfId: 57, amount: 500 } }
    }, {
        spots: [],
        ...npcCatalog.plannerOptions
    });
    const noGradeNpcPlan = npcPlanFor(10);
    assert.strictEqual(noGradeNpcPlan.strategy, 'market',
        'a cold no-grade bot must plan an NPC purchase instead of direct-drop farming');
    assert.strictEqual(noGradeNpcPlan.market.sourceType, 'npc');
    assert.strictEqual(
        String(DataCache.items.find((item) => Number(item.selfId) === Number(noGradeNpcPlan.target.selfId))?.etc?.rank),
        'none'
    );

    const dGradeNpcPlan = npcPlanFor(20);
    assert.strictEqual(dGradeNpcPlan.strategy, 'market',
        'a cold D-grade bot must receive the ordinary NPC bridge plan');
    assert.strictEqual(dGradeNpcPlan.market.sourceType, 'npc');
    assert.strictEqual(
        String(DataCache.items.find((item) => Number(item.selfId) === Number(dGradeNpcPlan.target.selfId))?.etc?.rank),
        'd'
    );
    assert.notStrictEqual(dGradeNpcPlan.market.town, 'Talking Island',
        'a D-grade bot in Talking Island must route to a city that actually sells its target');
    assert(MarketOpportunity.npcOffers(dGradeNpcPlan.target.selfId, dGradeNpcPlan.market.town)
        .some((offer) => offer.available), 'the selected D-grade destination must expose the persisted NPC offer');

    const currentSpot = { id: 'starter-field', name: 'Starter fields' };
    const targetSpot = {
        id: 'mid-level-field',
        name: 'Mid-level fields',
        minLevel: 16,
        maxLevel: 22,
        avgLevel: 19,
        density: 8,
        levelCounts: { 16: 2, 18: 3, 20: 2, 22: 1 },
        capacity: 2
    };
    const destinationFor = (state) => ({
        locX: 125000 + Number(state.characterId || 0),
        locY: -176000,
        locZ: -1000
    });
    SpotService.findCurrentSpot = () => currentSpot;
    SpotService.arrivalPointForState = destinationFor;
    const routeTargetForState = (state, options) => {
        if (options?.mode === 'party') {
            assert.strictEqual(state.stats.routeMode, 'party');
            assert(state.party?.partyId);
        }
        return targetSpot;
    };
    SpotProfiles.findForState = routeTargetForState;

    const solo = routeFor({
        characterId: 1,
        phase: 'cold',
        activity: 'hunting',
        level: 16,
        spotId: currentSpot.id,
        loc: { locX: 1, locY: 2, locZ: 3 },
        stats: {}
    }, currentSpot, null, [], [currentSpot, targetSpot]);
    assert.strictEqual(solo.mode, 'solo');
    assert.strictEqual(solo.spotId, targetSpot.id);
    assert.deepStrictEqual(solo.destinations['1'], destinationFor({ characterId: 1 }));
    const crystals = invoke('GameServer/Bot/Economy/BotCrystallization');
    const originalReady = crystals.ready;
    try {
        crystals.ready = () => true;
        const lostGround = { characterId: 1, phase: 'cold', activity: 'hunting', level: 16,
            spotId: null, loc: { locX: 1, locY: 2, locZ: 3 }, stats: {} };
        assert.equal(BotRoute.trip({}, lostGround, { activity: 'hunting', spotId: targetSpot.id },
            { spots: [currentSpot, targetSpot], currentSpot, timestamp: Date.now() })?.spotId, targetSpot.id,
        'ready crystal inputs cannot prevent a selected hunting trip from recovering missing ground');
        // A bot that holds a spot but stands off it (in town after a visit) with a gear
        // plan's inputs ready goes to hunt there when its leaf says hunt.
        assert.equal(BotRoute.trip({}, { ...lostGround, spotId: targetSpot.id }, { activity: 'hunting', spotId: targetSpot.id },
            { spots: [currentSpot, targetSpot], currentSpot: null, timestamp: Date.now() })?.spotId, targetSpot.id,
        'ready crystal inputs do not hold a bot off the spot its hunting leaf names');
        assert.equal(BotRoute.trip({}, lostGround, { activity: 'improving' },
            { spots: [currentSpot, targetSpot], currentSpot, timestamp: Date.now() }), null,
        'a selected native improvement still executes before any hunting trip');
    } finally { crystals.ready = originalReady; }

    // The step's own hunting leaf names the trip when the bot may hunt there;
    // otherwise (raid profile, a spot avoided by its risk marks) the bot's
    // route search decides.
    const leafHunter = { characterId: 9, phase: 'cold', activity: 'hunting', level: 18, spotId: currentSpot.id,
        loc: { locX: 1, locY: 2, locZ: 3 }, stats: {} };
    const leafAt = Date.now();
    const wishedTrip = BotRoute.leafChoice(leafHunter, { activity: 'hunting', spotId: targetSpot.id },
        { spots: [currentSpot, targetSpot], timestamp: leafAt });
    assert.strictEqual(wishedTrip?.spotId, targetSpot.id, 'the leaf\'s spot is the trip of its own step');
    assert.strictEqual(BotRoute.record(leafHunter, wishedTrip, null, [],
        { spots: [currentSpot, targetSpot], currentSpot, timestamp: leafAt })?.spotId, targetSpot.id);
    assert.strictEqual(BotRoute.leafChoice(leafHunter, { activity: 'hunting', spotId: 'raid:1' },
        { spots: [currentSpot, { ...targetSpot, id: 'raid:1', raidBoss: true }], timestamp: leafAt }), null,
        'a raid profile is never a solo leaf trip');
    const avoiding = { ...leafHunter, stats: { spotMarks: [{ spotId: targetSpot.id, reason: 'contest_lost', answer: null }] } };
    assert.strictEqual(BotRoute.leafChoice(avoiding, { activity: 'hunting', spotId: targetSpot.id },
        { spots: [currentSpot, targetSpot], timestamp: leafAt }), null, 'a spot its contest lost is not a leaf trip');
    assert.strictEqual(BotRoute.leafChoice(leafHunter, { activity: 'resting' },
        { spots: [currentSpot, targetSpot], timestamp: leafAt }), null);

    // The held choice (BotRoute.trip on the bot's kernel record): a step that
    // moves none of its inputs walks to the held spot even when a new search
    // would choose another; moved route facts (the step's drop), a plan / request
    // field the search reads, or a leaf make the next trip start choose again.
    const otherSpot = { ...targetSpot, id: 'other-field', name: 'Other fields' };
    const keptSpots = [currentSpot, targetSpot, otherSpot];
    const keptHunter = { ...leafHunter, characterId: 10 };
    let searched = targetSpot;
    SpotProfiles.findForState = () => searched;
    const record = {};
    const sourcePlan = { status: 'active', strategy: 'direct_drop', next: { spotId: 'source', npcId: 7 } };
    const openRequest = { status: 'open', priority: 'preferred' };
    let hunter = { ...keptHunter, stats: { equipmentPlan: sourcePlan, partyRequest: openRequest } };
    const tripTo = (leaf = null) => BotRoute.trip(record, hunter, leaf,
        { spots: keptSpots, currentSpot, timestamp: leafAt })?.spotId;
    const planned = (plan, request = openRequest) => { hunter = { ...hunter, stats: { ...hunter.stats, equipmentPlan: plan, partyRequest: request } }; };
    // The search's answer flips, so a trip shows whether it searched or kept.
    const flipSearch = () => { searched = searched === targetSpot ? otherSpot : targetSpot; };
    assert.strictEqual(tripTo(), targetSpot.id, 'the first trip start chooses');
    flipSearch();
    assert.strictEqual(tripTo(), targetSpot.id, 'a step that moves no input keeps its choice');
    BotRoute.drop(record, 'sections');
    assert.strictEqual(tripTo(), otherSpot.id, 'moved route facts choose again');
    flipSearch();
    planned({ ...sourcePlan, next: { spotId: 'new-source', npcId: 7 } });
    assert.strictEqual(tripTo(), targetSpot.id, 'a new plan destination chooses again');
    flipSearch();
    planned(hunter.stats.equipmentPlan, { ...openRequest, status: 'deferred' });
    assert.strictEqual(tripTo(), otherSpot.id, 'a party request deferred chooses again');
    flipSearch();
    assert.strictEqual(tripTo({ activity: 'hunting', spotId: otherSpot.id }), otherSpot.id, 'the leaf goes first');
    hunter = keptHunter;
    const groundVerdict = invoke('GameServer/Bot/AI/LevelingRoutes').groundVerdict;
    try {
        for (const activity of ['shopping', 'crafting', 'selling', 'improving']) {
            assert.strictEqual(tripTo({ activity, itemId: 736, town: 'Oren' }), undefined,
                `a ${activity} decision reaches its executor instead of starting a hunting detour`);
        }
        // Ground it may not hunt alone (party-only ground, the ground rule).
        invoke('GameServer/Bot/AI/LevelingRoutes').groundVerdict = spot => ({ allowed: String(spot?.id) !== currentSpot.id });
        assert(tripTo({ activity: 'shopping', itemId: 736, town: 'Oren' }),
            'an unsafe-ground evacuation still owns safety before an ordinary purchase');
    } finally {
        invoke('GameServer/Bot/AI/LevelingRoutes').groundVerdict = groundVerdict;
    }
    SpotProfiles.findForState = () => { throw Error('search failed'); };
    BotRoute.drop(record, 'test');
    assert.strictEqual(tripTo(), undefined, 'a failed search starts no trip');
    SpotProfiles.findForState = () => targetSpot;
    assert.strictEqual(tripTo(), targetSpot.id, 'a failed search is not kept: the next trip start searches');
    // The crowd is no input of the choice: a leaf's spot full of other bots is still the
    // trip (the crowd is met at arrival), and the held choice does not move while the spot
    // fills on the way.
    const crowdRecord = {};
    const crowdTrip = () => BotRoute.trip(crowdRecord, keptHunter, { activity: 'hunting', spotId: otherSpot.id },
        { spots: keptSpots, currentSpot, timestamp: leafAt })?.spotId;
    const packed = count => ({ physicalSize: () => count, physicalCount: () => count, spotVersion: () => count });
    try {
        SpotProfiles.useOccupancy(() => packed(100));
        assert.strictEqual(crowdTrip(), otherSpot.id, 'a leaf\'s spot full of bots is still the trip');
        SpotProfiles.useOccupancy(() => packed(200));
        assert.strictEqual(crowdTrip(), otherSpot.id, 'filling on the way drops nothing');
    } finally { SpotProfiles.useOccupancy(null); }
    SpotProfiles.findForState = routeTargetForState;

    const raidSpot = {
        id: 'raid:10103',
        name: 'Sorcerer Isirr',
        raidBoss: true,
        center: { locX: 135872, locY: 94592, locZ: -3735 }
    };
    const raidMembers = [1, 2, 3].map((characterId) => ({
        characterId,
        phase: 'cold',
        activity: 'grouped',
        spotId: raidSpot.id,
        loc: { locX: 135200 + characterId * 20, locY: 94300, locZ: -3700 },
        vitals: { hp: 100, maxHp: 100 },
        stats: {},
        party: { partyId: 'raid-party' }
    }));
    const raidParty = {
        partyId: 'raid-party',
        spotId: raidSpot.id,
        stats: { objective: { sourceKind: 'raid', spotId: raidSpot.id, raidBossTemplateId: 10103 } }
    };
    assert.strictEqual(
        routeFor(raidMembers[0], currentSpot, raidParty, raidMembers, [currentSpot, raidSpot]),
        null,
        'a cold raid party already at its virtual raid spot must not repeat the same 25-second travel'
    );
    // The worker's spot of a bot (SpotService.standingSpot over its catalog):
    // a declared raid profile, else the spot under its position, else its
    // declared spot. The position search answers the field around the raid.
    const fieldSpot = { id: 'raid-field', name: 'Field around the raid' };
    const standingCatalog = [currentSpot, raidSpot, fieldSpot];
    const originalFindCurrentSpot = SpotService.findCurrentSpot;
    SpotService.findCurrentSpot = (loc, spots) => (loc && spots === standingCatalog ? fieldSpot : null);
    try {
        assert.strictEqual(SpotService.standingSpot(raidMembers[0], standingCatalog).id, raidSpot.id,
            'the cold resolver must receive the virtual raid profile instead of its surrounding grid sector');
        // A raid member left far from the raid (in town after it) stands where its body is, not at the boss.
        const farFromRaid = { ...raidMembers[0], loc: { locX: 80000, locY: 140000, locZ: -3000 } };
        assert.strictEqual(SpotService.standingSpot(farFromRaid, standingCatalog).id, fieldSpot.id,
            'far from its raid: the spot under it');
        assert.strictEqual(SpotService.standingSpot(farFromRaid, [raidSpot]), null, 'far from its raid on no spot: none');
        assert.strictEqual(SpotService.standingSpot({ ...raidMembers[0], spotId: currentSpot.id }, standingCatalog).id, fieldSpot.id,
            'an ordinary declared spot yields to the spot under the bot');
        assert.strictEqual(SpotService.standingSpot({ ...raidMembers[0], spotId: currentSpot.id, loc: null }, standingCatalog).id,
            currentSpot.id, 'with no position known its declared spot stands');
        // Off any spot's cell, the declared spot stands only once the body has arrived there
        // (the arrival radius): a body in town after a visit stands on none.
        const declaredSpot = { id: 'declared-field', name: 'Declared field', center: { locX: 10000, locY: 10000, locZ: 0 } };
        const offCell = [declaredSpot];
        assert.strictEqual(SpotService.standingSpot({ spotId: declaredSpot.id, loc: { locX: 10700, locY: 10000, locZ: 0 } }, offCell),
            declaredSpot, 'a body inside the arrival radius stands on its declared spot');
        assert.strictEqual(SpotService.standingSpot({ spotId: declaredSpot.id, loc: { locX: 30000, locY: 10000, locZ: 0 } }, offCell),
            null, 'a body far from its declared spot stands on none');
        // A bot rested in town keeps its field as its spot: its held choice of that field
        // is a trip there, not "already there" (no rest-in-town loop on a missing spot).
        const restedInTown = { characterId: 11, phase: 'cold', activity: 'hunting', level: 18, spotId: declaredSpot.id,
            loc: { locX: 30000, locY: 10000, locZ: 0 }, stats: {} };
        const routeAt = Date.now();
        assert.strictEqual(BotRoute.record(restedInTown, { spotId: declaredSpot.id }, null, [],
            { spots: offCell, currentSpot: null, timestamp: routeAt })?.spotId, declaredSpot.id,
        'a body far from its declared spot starts the trip to it');
        assert.strictEqual(BotRoute.record({ ...restedInTown, loc: { locX: 10700, locY: 10000, locZ: 0 } },
            { spotId: declaredSpot.id }, null, [], { spots: offCell, currentSpot: declaredSpot, timestamp: routeAt }), null,
        'a body that has arrived there takes no trip');
    } finally {
        SpotService.findCurrentSpot = originalFindCurrentSpot;
    }

    // A contest lost (turned away or displaced at an arrival) only marks the spot: the
    // route the worker searches excludes it and moves the bot off it.
    const retreatAt = Date.now();
    const retreatState = { characterId: 2, phase: 'cold', activity: 'hunting', level: 16,
        spotId: currentSpot.id, loc: { locX: 1, locY: 2, locZ: 3 },
        stats: { spotMarks: [{ spotId: currentSpot.id, reason: 'contest_lost', answer: null }] } };
    SpotProfiles.findForState = (state, options) => {
        assert(options.excludedSpotIds.has(currentSpot.id), 'voluntary avoidance reaches the real route selector');
        assert.strictEqual(options.timestamp, retreatAt);
        return targetSpot;
    };
    const retreatRoute = routeFor(retreatState, currentSpot, null, [], [currentSpot, targetSpot], retreatAt);
    assert.strictEqual(retreatRoute.spotId, targetSpot.id, 'the worker routes the avoiding bot off its spot');
    assert(!retreatRoute.spotBackoff, 'a social retreat does not invent PvE deaths or escalate their backoff');
    SpotProfiles.findForState = () => null;
    assert.strictEqual(routeFor(retreatState, currentSpot, null, [], [currentSpot, targetSpot], retreatAt), null,
        'no suitable destination: the bot stays');
    SpotProfiles.findForState = routeTargetForState;

    const batchRouteFor = (characterId) => routeFor({
        characterId,
        phase: 'cold',
        activity: 'hunting',
        level: 16,
        spotId: currentSpot.id,
        loc: { locX: 1, locY: 2, locZ: 3 },
        stats: {}
    }, currentSpot, null, [], [currentSpot, targetSpot]);
    // No place is held ahead of arrival (ARCH-08-c): every decision of one
    // spot gets the destination; its room is checked when each bot arrives
    // (test_room_at_arrival.js). The spot's capacity is 2.
    assert(batchRouteFor(20), 'the first cold decision routes to the destination');
    assert(batchRouteFor(21), 'the second cold decision routes to the destination');
    assert.strictEqual(batchRouteFor(22)?.spotId, targetSpot.id,
        'a third decision is not refused at planning: the room is checked at arrival');

    // A contest lost at an arrival (SpotContest; the contest itself: test_room_at_arrival.js),
    // here a standing bot displaced by a stronger one (its step wake's payload): the spot is
    // marked for the outing, and the next search takes another.
    const Risk = invoke('GameServer/Bot/Population/SpotRiskPolicy');
    const Situations = invoke('GameServer/Bot/Situations');
    const markedState = {
        characterId: 23,
        phase: 'cold',
        activity: 'hunting',
        spotId: targetSpot.id,
        loc: { locX: 1, locY: 2, locZ: 3 },
        stats: Situations.raise({ equipmentPlan: { status: 'active', strategy: 'direct_drop' } }, 'contest_lost',
            { spotId: targetSpot.id, reason: 'displaced', by: 99 }, Situations.OPEN, 23)
    };
    assert(Risk.excludedSpotIdsForStates([markedState]).has(String(targetSpot.id)), 'the spot of a lost contest is excluded');
    assert(Situations.woken(markedState.stats, 'earning_spot'), 'a lost contest wakes the earning spot');
    assert(Risk.excludedSpotIdsForStates([{ ...markedState, stats: { ...markedState.stats,
        earning: { spotId: 'free-destination', at: 5 } } }]).has(String(targetSpot.id)), 'the next held answer keeps the mark');
    assert.strictEqual(Risk.excludedSpotIdsForStates([{ ...markedState, stats: Situations.raise({ ...markedState.stats }, 'arrived_town',
        null, Situations.OPEN, 23) }]).size, 0, 'its next trip from town forgets it');
    const originalCache = SpotProfiles.cache;
    const savedFind = SpotProfiles.findForState;
    const savedPhysical = SpotService.findCurrentSpot;
    try {
        const free = { ...targetSpot, id: 'free-destination' };
        SpotProfiles.cache = [targetSpot, free];
        SpotProfiles.findForState = originalFindForState;
        SpotService.findCurrentSpot = () => null;
        const rerouted = SpotProfiles.findForState({ ...markedState, level: 16 },
            { timestamp: 3000 });
        assert.strictEqual(rerouted?.id, free.id, 'the next search after a full arrival takes a free alternative');
    } finally {
        SpotProfiles.cache = originalCache;
        SpotProfiles.findForState = savedFind;
        SpotService.findCurrentSpot = savedPhysical;
    }

    const dangerousSpot = {
        id: 'dangerous-party-room',
        name: 'Necropolis of Sacrifice',
        minLevel: 20,
        maxLevel: 24,
        avgLevel: 22,
        density: 20,
        tags: ['dungeon', 'catacomb'],
        tagsAuthoritative: true
    };
    // The bot stands on party-only ground (the spot under it) and the search answers that
    // ground again: it flees to the safe spot.
    SpotService.findCurrentSpot = () => dangerousSpot;
    SpotProfiles.findForState = () => dangerousSpot;
    const emergencyRoute = routeFor({
        characterId: 24,
        phase: 'cold',
        activity: 'hunting',
        level: 22,
        spotId: dangerousSpot.id,
        currentRegion: dangerousSpot.name,
        loc: { locX: 1, locY: 2, locZ: 3 },
        stats: { routeMode: 'party' }
    }, dangerousSpot, null, [], [targetSpot]);
    assert(emergencyRoute, 'a detached solo bot must receive a route out of party-only content');
    assert.strictEqual(emergencyRoute.spotId, targetSpot.id);
    assert.strictEqual(emergencyRoute.reason, 'unsafe_ground_evacuation');

    // A large world catalog must not rebuild a bot's skills and combat stats
    // for every possible evacuation destination on the server thread.
    const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
    const LevelingRoutes = invoke('GameServer/Bot/AI/LevelingRoutes');
    const originalProfileFor = ColdCombatProfile.profileFor;
    const originalAllowed = LevelingRoutes.isSpotAllowedForState;
    let profileBuilds = 0;
    const checkedSpots = [];
    ColdCombatProfile.profileFor = (...args) => {
        profileBuilds += 1;
        return originalProfileFor.apply(ColdCombatProfile, args);
    };
    LevelingRoutes.isSpotAllowedForState = (spot, ...args) => {
        checkedSpots.push(spot.id);
        return originalAllowed(spot, ...args);
    };
    try {
        const alternatives = Array.from({ length: 8 }, (_, i) => ({
            ...targetSpot, id: `evacuation-${i}`
        }));
        const outOfRange = Array.from({ length: 100 }, (_, i) => ({
            ...targetSpot, id: `out-of-range-${i}`, minLevel: 70, maxLevel: 80, avgLevel: 75, levelCounts: { 70: 4, 80: 4 }
        }));
        const catalog = [...outOfRange, ...alternatives];
        const evacuationState = {
            characterId: 26, phase: 'cold', activity: 'hunting', level: 22,
            spotId: dangerousSpot.id, currentRegion: dangerousSpot.name,
            loc: { locX: 1, locY: 2, locZ: 3 }, stats: { routeMode: 'party' }
        };
        const routeAgain = () => routeFor(evacuationState, dangerousSpot, null, [], catalog);
        const first = routeAgain();
        assert(first && alternatives.some(spot => spot.id === first.spotId),
            'evacuation must still choose a safe destination');
        assert(profileBuilds <= 3,
            `evacuation must reuse combat profiles across candidates; built ${profileBuilds}`);
        assert(!checkedSpots.some(id => id.startsWith('out-of-range-')),
            'level exclusions must run before expensive combat checks');
        const firstBuilds = profileBuilds;
        const second = routeAgain();
        assert.strictEqual(second.spotId, first.spotId);
        assert(profileBuilds > firstBuilds && profileBuilds <= firstBuilds + 3,
            'each new route decision must use fresh combat state without a catalog-sized rebuild');
    } finally {
        ColdCombatProfile.profileFor = originalProfileFor;
        LevelingRoutes.isSpotAllowedForState = originalAllowed;
    }
    SpotService.findCurrentSpot = () => currentSpot;
    SpotProfiles.findForState = routeTargetForState;

    const party = {
        partyId: 'route-party',
        leaderId: 2,
        memberIds: [2, 3],
        spotId: currentSpot.id
    };
    const members = [
        { characterId: 2, phase: 'cold', activity: 'grouped', level: 16, spotId: currentSpot.id, loc: { locX: 1, locY: 2, locZ: 3 }, stats: {} },
        { characterId: 3, phase: 'cold', activity: 'grouped', level: 16, spotId: currentSpot.id, loc: { locX: 4, locY: 5, locZ: 6 }, stats: {} }
    ];
    const partyRoute = routeFor(members[0], currentSpot, party, members, [currentSpot, targetSpot]);
    assert.strictEqual(partyRoute.mode, 'party');
    assert.strictEqual(Object.keys(partyRoute.destinations).length, 2);
    assert.deepStrictEqual(partyRoute.destinations['3'], destinationFor(members[1]));
    // No spot elsewhere has room for the whole party: it stays on its own ground while
    // that ground fits it; a ground it outgrew is none (the party breaks up).
    SpotProfiles.findForState = () => null;
    SpotService.findCurrentSpot = () => targetSpot;
    const crowded = { ...party, spotId: targetSpot.id };
    const crowdedMembers = level => members.map(m => ({ ...m, level, spotId: targetSpot.id }));
    const crowdedChoice = level => BotRoute.choose(crowdedMembers(level)[0], targetSpot, crowded, crowdedMembers(level),
        { spots: [currentSpot, targetSpot], timestamp: Date.now() })?.spotId;
    assert.strictEqual(crowdedChoice(19), targetSpot.id, 'no room elsewhere keeps the party on its ground');
    assert.strictEqual(crowdedChoice(60), null, 'a ground the party outgrew is no answer');
    // A spot the party only met at (party income) holds while it stands for the party;
    // outgrown, the objective ends and the party routes as any other (here: no ground).
    const meeting = level => BotRoute.choose(crowdedMembers(level)[0], targetSpot,
        { ...crowded, stats: { objective: { reason: 'party_progress', spotId: targetSpot.id } } }, crowdedMembers(level),
        { spots: [currentSpot, targetSpot], timestamp: Date.now() });
    assert.deepStrictEqual(meeting(19), { spotId: targetSpot.id }, 'a fitting meeting spot holds the party');
    assert.deepStrictEqual(meeting(60), { spotId: null, objectiveEnded: true }, 'an outgrown meeting spot ends the objective');
    SpotService.findCurrentSpot = () => currentSpot;
    SpotProfiles.findForState = routeTargetForState;

    const dungeonPoint = { locX: 145224, locY: 120001, locZ: -4500 };
    const lair = { ...targetSpot, id: '24_20:antharas_lair', center: dungeonPoint, name: "Antharas' Lair" };
    const displacedMembers = members.map((m, i) => ({ ...m, spotId: lair.id, vitals: { hp: 100 },
        loc: { ...dungeonPoint, ...(i ? { locZ: 160 } : {}) } }));
    const displacedParty = { ...party, spotId: lair.id };
    SpotService.findCurrentSpot = loc => SpotService.containsLocation(lair, loc) ? lair : { id: '24_20' };
    SpotProfiles.findForState = () => lair;
    SpotService.arrivalPointForState = () => dungeonPoint;
    try {
        const repairedRoute = routeFor(displacedMembers[0], lair, displacedParty, displacedMembers, [lair]);
        assert(repairedRoute?.needed);
        assert.strictEqual(repairedRoute.cause, 'position_mismatch');
        assert.strictEqual(repairedRoute.reason, 'party_spot_replan');
        const Kernel = require('../src/GameServer/Bot/Population/ColdSimulationKernel');
        const departing = require('../src/GameServer/Bot/Population/HuntingTravel').beginHuntingTrip(displacedMembers[1], repairedRoute, 1000);
        assert.strictEqual(departing.loc.locZ, 160, 'repair uses ordinary travel, not an instant move');
        const arrivalAt = departing.stats.travel.arrivalAt;
        assert.strictEqual(Kernel.finishPartyRouteTravelState(departing, arrivalAt - 1), null);
        const arrived = Kernel.finishPartyRouteTravelState(departing, arrivalAt);
        assert(SpotService.containsLocation(lair, arrived.loc));
        assert.strictEqual(arrived.spotId, lair.id);
        for (const patch of [{ phase: 'hot' }, { activity: 'resting' }, { stats: { pvpEncounter: { key: 'fighting' } } }]) {
            const blockedMembers = [displacedMembers[0], { ...displacedMembers[1], ...patch }];
            assert.strictEqual(routeFor(blockedMembers[0], lair, displacedParty, blockedMembers, [lair]), null);
        }
        const validMembers = displacedMembers.map(m => ({ ...m, loc: dungeonPoint }));
        assert.strictEqual(routeFor(validMembers[0], lair, displacedParty, validMembers, [lair]), null,
            'valid positions do not cause endless repair journeys');

        // The leader is already here, but two teammates still occupy another spot.
        const joiningMembers = [displacedMembers[0],
            { ...displacedMembers[1], spotId: currentSpot.id },
            { ...displacedMembers[1], characterId: 4, spotId: currentSpot.id }];
        const joiningParty = { ...displacedParty, memberIds: [2, 3, 4] };
        // No place is held at planning (ARCH-08-c): the repair brings the
        // missing members whatever the crowd; the party's room is checked at
        // its arrival (test_room_at_arrival.js).
        assert(routeFor(joiningMembers[0], lair, joiningParty, joiningMembers, [lair])?.needed,
            'repair brings the missing members without a reservation');
    } finally {
        SpotService.findCurrentSpot = () => currentSpot;
        SpotProfiles.findForState = routeTargetForState;
        SpotService.arrivalPointForState = destinationFor;
        LifeState.cachedState = originalCachedState;
    }

    const pressuredMembers = [
        members[0],
        {
            ...members[1],
            stats: {
                deaths: 2,
                fightsResolved: 5,
                spotRisk: { spotId: currentSpot.id, deathsAtEntry: 0, fightsAtEntry: 0 }
            }
        }
    ];
    const personalPressureRoute = routeFor(pressuredMembers[0], currentSpot, party, pressuredMembers,
        [currentSpot, targetSpot], 5000);
    assert(!personalPressureRoute.spotBackoff,
        'a member solo death history must not force the whole party to retreat');
    const partyRisk = require('../src/GameServer/Bot/Population/PartySpotRiskPolicy');
    const failedGroup = partyRisk.record(party, {
        debug: { fights: 5, wins: 3, spotId: currentSpot.id },
        partyPatch: { stats: { deaths: 2 } }
    }, 5000);
    const pressuredParty = { ...party, ...failedGroup.partyPatch };
    const pressuredPartyRoute = routeFor(members[0], currentSpot, pressuredParty, members,
        [currentSpot, targetSpot], 5000);
    assert.strictEqual(pressuredPartyRoute.reason, 'party_spot_replan');
    assert.strictEqual(pressuredPartyRoute.cause, 'death_pressure');
    assert.strictEqual(pressuredPartyRoute.spotBackoff.spotId, currentSpot.id,
        'group deaths must move the whole party without splitting it');
    assert.strictEqual(partyRisk.rounds(pressuredParty), partyRisk.rounds(party) + 1, 'a party resolve is one party round');
    const movedParty = partyRisk.withBackoff(pressuredParty, pressuredPartyRoute.spotBackoff, 5000);
    assert.strictEqual(movedParty.stats.partySpotRisk.spotBackoffs[0].untilStep - partyRisk.rounds(movedParty),
        Risk.BACKOFF_STEPS, 'a first group death mark lives the party\'s own rounds');

    const requestPlan = {
        status: 'active',
        strategy: 'direct_drop',
        partyNeed: 'required',
        next: { spotId: targetSpot.id, npcId: 414, itemId: 9001 },
        target: { selfId: 9001 }
    };
    const request = PartyRequestPlanner.partyRequestForPlan({
        characterId: 4,
        activity: 'hunting',
        stats: {}
    }, requestPlan, 1000, { economy: { worth: () => 0 } });
    assert.strictEqual(request.status, 'open', 'the worker must create a durable party request for a required plan');
    assert.strictEqual(request.priority, 'required');
    // No age closes a held request (C4 has no LFG timeout): an hour on, it stays open.
    const heldRequest = PartyRequestPlanner.partyRequestForPlan({
        characterId: 4,
        activity: 'hunting',
        stats: {
            partyRequest: {
                ...request,
                status: 'open',
                requestedAt: 1000
            }
        }
    }, requestPlan, 1000 + 60 * 60 * 1000, { economy: { worth: () => 0 } });
    assert.strictEqual(heldRequest.status, 'open', 'the worker request helper holds an unanswered request open');
    assert.strictEqual(heldRequest.requestedAt, 1000);

    const fallbackSpot = { id: 'solo-fallback', name: 'Solo fallback' };
    GearAcquisitionPlanner.safeFallbackForPlan = () => ({ spotId: fallbackSpot.id, npcId: 321 });
    const fallbackRoute = routeFor({
        characterId: 5,
        phase: 'cold',
        activity: 'hunting',
        level: 16,
        spotId: currentSpot.id,
        loc: { locX: 1, locY: 2, locZ: 3 },
        stats: { equipmentPlan: requestPlan, partyRequest: request }
    }, currentSpot, null, [], [fallbackSpot]);
    assert.strictEqual(fallbackRoute.spotId, fallbackSpot.id,
        'a bot waiting for a required party must route to a safe fallback instead of its party-only source');

    GearAcquisitionPlanner.safeFallbackForPlan = originalSafeFallbackForPlan;
    const profiles = [currentSpot, targetSpot];
    let rewardScans = 0;
    const rewards = DataCache.npcRewards;
    const originalForEach = rewards.forEach;
    rewards.forEach = function (...args) {
        rewardScans += 1;
        return originalForEach.apply(this, args);
    };
    try {
        for (const characterId of [51, 52]) {
            routeFor({
                characterId,
                phase: 'cold',
                activity: 'hunting',
                level: 16,
                spotId: currentSpot.id,
                loc: { locX: 1, locY: 2, locZ: 3 },
                stats: { equipmentPlan: {
                    status: 'active', strategy: 'direct_drop',
                    partyNeed: 'required', target: { selfId: 1 }
                }, partyRequest: request }
            }, currentSpot, null, [], profiles);
        }
        // b93aef45 keeps one static reward atlas per rewards/npcs table, so the
        // atlas built by an earlier route in this file may already serve both.
        assert(rewardScans <= 1,
            'repeated cold fallback routes must reuse the reward index across decision batches');
    } finally {
        delete rewards.forEach;
    }

    // Town plazas never count as standing on a hunting ground, even when an adjacent
    // field sector's 6000x6000 cell overlaps the town.
    {
        const dionOutskirts = {
            id: '2_22',
            name: 'Dion outskirts',
            minLevel: 15,
            maxLevel: 25,
            avgLevel: 21,
            center: { locX: 15631, locY: 136000, locZ: -2704 }
        };
        const highCamp = {
            id: '24_18',
            name: 'Fields of Massacre',
            minLevel: 55,
            maxLevel: 65,
            avgLevel: 61,
            center: { locX: 147000, locY: 20000, locZ: -3500 }
        };
        const midCamp = {
            id: '23_18',
            name: 'Appropriate camp',
            minLevel: 52,
            maxLevel: 60,
            avgLevel: 56,
            center: { locX: 141000, locY: 20000, locZ: -3500 }
        };
        const plazas = [
            ['Dion', { locX: 15631, locY: 142885, locZ: -2704 }],
            ['Orc Village', { locX: -45264, locY: -112512, locZ: -256 }],
            ['Dwarven Village', { locX: 115072, locY: -178176, locZ: -880 }],
            ['Talking Island', { locX: -84108, locY: 244604, locZ: -3728 }],
            ['Floran Village', { locX: 17144, locY: 170156, locZ: -3504 }],
            ['Rune', { locX: 43824, locY: -47664, locZ: -792 }]
        ];
        const savedFindCurrent = SpotService.findCurrentSpot;
        try {
            SpotService.findCurrentSpot = () => dionOutskirts;
            for (const [townName, loc] of plazas) {
                assert.strictEqual(SpotService.standingSpot({ spotId: dionOutskirts.id, loc }, [dionOutskirts])?.id, dionOutskirts.id,
                    `fixture: raw SpotService overlaps ${townName} plaza`);
                assert.strictEqual(BotRoute.standingSpot({ spotId: dionOutskirts.id, loc }, [dionOutskirts]), null,
                    `BotRoute.standingSpot must return null at ${townName} plaza`);
                assert.strictEqual(BotRoute.physicalSpot(loc, [dionOutskirts]), null,
                    `BotRoute.physicalSpot must return null at ${townName} plaza`);
            }
            assert.strictEqual(BotRoute.standingSpot({ spotId: null, loc: dionOutskirts.center }, [dionOutskirts])?.id, dionOutskirts.id,
                'positive control: non-town field spot still resolves as standingSpot');
            assert.strictEqual(BotRoute.physicalSpot(dionOutskirts.center, [dionOutskirts])?.id, dionOutskirts.id,
                'positive control: non-town field spot still resolves as physicalSpot');

            assert.strictEqual(BotRoute.isOutleveledGround(dionOutskirts, 61), true, 'Lv 61 outlevels Lv 25 camp');
            assert.strictEqual(BotRoute.isOutleveledGround(midCamp, 61), false, 'Lv 61 does not outlevel Lv 60 camp');
            assert.strictEqual(BotRoute.isOutleveledGround({ id: 'untyped' }, 61), false, 'camp without level metadata is not flagged outleveled');
            assert.strictEqual(BotRoute.isOutleveledGround({ id: 'zero-max', maxLevel: 0, avgLevel: 21 }, 61), true,
                'non-positive maxLevel falls back to positive avgLevel');
            assert.strictEqual(BotRoute.isOutleveledGround({ id: 'zero-max-near', maxLevel: 0, avgLevel: 58 }, 61), false,
                'non-positive maxLevel falling back to near avgLevel is not outleveled');
            assert.strictEqual(BotRoute.isOutleveledGround({ id: 'zero-all', maxLevel: 0, avgLevel: 0 }, 61), false,
                'all non-positive spot levels are not flagged outleveled');
            assert.strictEqual(BotRoute.isOutleveledGround({ id: 'neg-max', maxLevel: -5, avgLevel: 0 }, 61), false,
                'negative spot level is not flagged outleveled');
            assert.strictEqual(BotRoute.isOutleveledGround(dionOutskirts, 0), false,
                'non-positive bot level is not flagged outleveled');

            const tiPlaza = plazas[3][1];
            const tiField = { locX: -88500, locY: 241000, locZ: -3728 };
            const tiSpot = { id: '-15_40', name: 'Talking Island outskirts', minLevel: 1, maxLevel: 10, avgLevel: 5, center: tiField };
            assert.strictEqual(SpotService.arrivedAt(tiSpot, tiPlaza), true,
                'fixture: raw SpotService.arrivedAt matches overlapping Talking Island plaza');
            assert.strictEqual(BotRoute.arrivedAt(tiSpot, tiPlaza), false,
                'BotRoute.arrivedAt must return false inside Talking Island plaza');
            assert.strictEqual(BotRoute.arrivedAt(tiSpot, tiField), true,
                'positive control: BotRoute.arrivedAt returns true on non-town cell -15_40');

            const catalog = [dionOutskirts, midCamp, highCamp];
            const shoppingLeaf = { activity: 'shopping', itemId: 736, town: 'Dion' };
            const makeHunter = (loc, spotId) => ({
                characterId: 6301,
                phase: 'cold',
                activity: 'hunting',
                level: 61,
                spotId,
                loc,
                stats: {
                    activityLeaf: 42,
                    earning: { spotId: highCamp.id, shots: true, income: 1000, expected: 1000, earning: 1000, error: 0, at: 1 }
                }
            });
            const nowAt = Date.now();
            const dionPlaza = plazas[0][1];
            const inDion = makeHunter(dionPlaza, dionOutskirts.id);
            assert.strictEqual(
                BotRoute.trip({}, inDion, shoppingLeaf, {
                    spots: catalog,
                    currentSpot: BotRoute.standingSpot(inDion, catalog),
                    timestamp: nowAt
                })?.spotId,
                highCamp.id,
                'Lv 61 hunter in Dion plaza with non-hunting leaf must route to held spot'
            );
            assert.strictEqual(
                BotRoute.trip({}, inDion, shoppingLeaf, {
                    spots: catalog,
                    currentSpot: dionOutskirts,
                    timestamp: nowAt
                })?.spotId,
                highCamp.id,
                'BotRoute.trip itself must ignore town-overlapping currentSpot in Dion plaza'
            );

            const onOutleveled = makeHunter(dionOutskirts.center, dionOutskirts.id);
            assert.strictEqual(
                BotRoute.trip({}, onOutleveled, shoppingLeaf, {
                    spots: catalog,
                    currentSpot: dionOutskirts,
                    timestamp: nowAt
                })?.spotId,
                highCamp.id,
                'Lv 61 hunter standing on outleveled 2_22 with non-hunting leaf must route to held spot'
            );

            SpotService.findCurrentSpot = () => midCamp;
            const onMidCamp = makeHunter(midCamp.center, midCamp.id);
            assert.strictEqual(
                BotRoute.trip({ heldOccupation: 'shopping:42' }, onMidCamp, shoppingLeaf, {
                    spots: catalog,
                    currentSpot: midCamp,
                    timestamp: nowAt
                })?.spotId,
                highCamp.id,
                'consumed owner.heldOccupation must release occupation hold and route to held spot'
            );
            const staleLeafHunter = { ...onMidCamp, stats: { ...onMidCamp.stats, activityLeaf: 41 } };
            assert.strictEqual(
                BotRoute.trip({ heldOccupation: 'shopping:42' }, staleLeafHunter, shoppingLeaf, {
                    spots: catalog,
                    currentSpot: midCamp,
                    timestamp: nowAt,
                    activityLeaf: 42
                })?.spotId,
                highCamp.id,
                'explicit activityLeaf from a served card must match consumed owner.heldOccupation even when state.stats.activityLeaf lags'
            );
            assert.strictEqual(
                BotRoute.trip({ heldOccupation: 'shopping:42' }, staleLeafHunter, shoppingLeaf, {
                    spots: catalog,
                    currentSpot: midCamp,
                    timestamp: nowAt,
                    activityLeaf: 43
                }),
                null,
                'control: newer explicit activityLeaf keeps occupation hold when heldOccupation belongs to an older leaf'
            );
            assert.strictEqual(
                BotRoute.trip({}, onMidCamp, shoppingLeaf, {
                    spots: catalog,
                    currentSpot: midCamp,
                    timestamp: nowAt
                }),
                null,
                'positive control: non-outleveled unconsumed occupation still holds on current camp'
            );
        } finally {
            SpotService.findCurrentSpot = savedFindCurrent;
        }
    }

    // Situations.spotAsk dropped-ask recovery, bounded backoff on repeated 'none',
    // and conditional earning_spot wake in Situations.delta on town transitions.
    {
        const MIN = 60 * 1000;
        const baseNow = 10_000_000;

        // 1. Dropped-ask recovery: pending=true waits, pending=false re-asks immediately.
        const droppedMem = {};
        assert.strictEqual(Situations.spotAsk(droppedMem, { spotId: null, at: 1 }, 6401, { now: baseNow, pending: false }), 'ask',
            'first ask returns ask');
        assert.strictEqual(Situations.spotAsk(droppedMem, { spotId: null, at: 1 }, 6401, { now: baseNow + 1000, pending: true }), 'wait',
            'pending earning_spot stays in wait');
        assert.strictEqual(Situations.spotAsk(droppedMem, { spotId: null, at: 1 }, 6401, { now: baseNow + 2000, pending: false }), 'ask',
            'dropped ask with pending=false must recover instead of latching wait forever');

        // 2. Bounded retry backoff after 'none': 5m -> 10m -> 15m (capped at 15m).
        const retryMem = {};
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 1 }, 6402, { now: baseNow, pending: false }), 'ask');
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 2 }, 6402, { now: baseNow, pending: false }), 'none',
            'new null answer transitions to none with 5m retry backoff');
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 2 }, 6402, { now: baseNow + 4 * MIN, pending: false }), 'none',
            'still none at +4m before first retry window');
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 2 }, 6402, { now: baseNow + 5 * MIN, pending: false }), 'ask',
            'retries at +5m');
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 2 }, 6402, { now: baseNow + 5 * MIN + 1000, pending: true }), 'wait',
            'waits while retry ask is pending');

        const t1 = baseNow + 5 * MIN + 2000;
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 3 }, 6402, { now: t1, pending: false }), 'none',
            '2nd null answer backs off to 10m');
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 3 }, 6402, { now: t1 + 9 * MIN, pending: false }), 'none');
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 3 }, 6402, { now: t1 + 10 * MIN, pending: false }), 'ask',
            '2nd retry fires at +10m');

        const t2 = t1 + 10 * MIN + 2000;
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 4 }, 6402, { now: t2, pending: false }), 'none',
            '3rd null answer backs off to 15m');
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 4 }, 6402, { now: t2 + 14 * MIN, pending: false }), 'none');
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 4 }, 6402, { now: t2 + 15 * MIN, pending: false }), 'ask',
            '3rd retry fires at +15m');

        const t3 = t2 + 15 * MIN + 2000;
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 5 }, 6402, { now: t3, pending: false }), 'none',
            '4th null answer stays capped at 15m');
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 5 }, 6402, { now: t3 + 14 * MIN, pending: false }), 'none');
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 5 }, 6402, { now: t3 + 15 * MIN, pending: false }), 'ask',
            'retry backoff remains capped at 15m');

        // 3. Another situation updating earning.at during none updates ask.at without bypassing retryAt.
        const t4 = t3 + 15 * MIN + 2000;
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 6 }, 6402, { now: t4, pending: false }), 'none');
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 7 }, 6402, { now: t4 + 5 * MIN, pending: false }), 'none',
            'updated at during backoff stays none before retryAt');
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 7 }, 6402, { now: t4 + 15 * MIN, pending: false }), 'ask',
            'retries at retryAt with updated at');
        assert.strictEqual(Situations.spotAsk(retryMem, { spotId: null, at: 7 }, 6402, { now: t4 + 15 * MIN + 1000, pending: true }), 'wait',
            'wait check matches updated at');

        // 4. Synthetic { at: -1, none: true } fixture without retryAt never retries.
        const syntheticMem = { spotAsk: { at: -1, none: true } };
        assert.strictEqual(Situations.spotAsk(syntheticMem, { spotId: null, at: 99 }, 6403, { now: Date.now(), pending: false }), 'none',
            'synthetic { at: -1, none: true } fixture stays none');

        // 5. Situations.delta conditionally wakes earning_spot on town transitions iff earning.spotId == null.
        for (const name of ['arrived_town', 'arrived_town:own', 'goal_done:visit', 'goal_done:goal']) {
            const nullEarning = Situations.delta(name, null, Situations.OPEN, { woken: 0, earning: { spotId: null, at: 1 } });
            assert(Boolean(nullEarning.woken & Situations.BITS.earning_spot),
                `${name} must wake earning_spot when earning.spotId is null`);
            const validEarning = Situations.delta(name, null, Situations.OPEN, { woken: 0, earning: { spotId: '9_2', at: 1 } });
            assert.strictEqual(validEarning.woken & Situations.BITS.earning_spot, 0,
                `control: ${name} must not wake earning_spot when earning.spotId is valid`);
        }

        // 6. DecisionEvents.needSpot waits while spot_empty is queued in session.nearRaise,
        // and recovers to 'ask' + raises spot_empty again if nearRaise clears without advancing earning.at.
        const DecisionEvents = invoke('GameServer/Bot/AI/DecisionEvents');
        const savedCached = LifeState.cachedState;
        const savedNotify = LifeState.notifyNearFacts;
        const notifications = [];
        try {
            LifeState.cachedState = id => (Number(id) === 6404 || Number(id) === 6405) ? { phase: 'hot' } : null;
            LifeState.notifyNearFacts = (_session, reason) => notifications.push(reason);
            const hotSession = {
                actor: { fetchId: () => 6404 },
                accountId: 'bot_headless_need_spot',
                coldLifeState: {
                    characterId: 6404,
                    stats: { woken: 0, waiting: 0, earning: { spotId: null, at: 11 } }
                }
            };
            assert.strictEqual(DecisionEvents.needSpot(hotSession), 'ask', 'first needSpot asks and queues spot_empty');
            assert.strictEqual(DecisionEvents.inBag(hotSession, 'spot_empty'), true);
            assert.deepStrictEqual(notifications, ['spot_empty']);
            const seqAfterFirst = hotSession.nearRaise.seq;

            assert.strictEqual(DecisionEvents.needSpot(hotSession), 'wait',
                'pending spot_empty in session.nearRaise must keep needSpot in wait without re-raising');
            assert.strictEqual(hotSession.nearRaise.seq, seqAfterFirst);
            assert.strictEqual(notifications.length, 1);

            hotSession.nearRaise = null;
            assert.strictEqual(DecisionEvents.needSpot(hotSession), 'ask',
                'cleared nearRaise without advancing earning.at must recover to ask and raise spot_empty');
            assert.strictEqual(DecisionEvents.inBag(hotSession, 'spot_empty'), true);
            assert.deepStrictEqual(notifications, ['spot_empty', 'spot_empty']);

            // 7. TOWN-plane waiting (e.g. field gear_changed -> 0x0706) must not mask DecisionEvents.needSpot.
            const townWaitBits = ((Situations.BITS.earning_spot | Situations.BITS.build | Situations.BITS.gear_plan) << 8)
                | Situations.BITS.build | Situations.BITS.gear_plan;
            const waitingSession = {
                actor: { fetchId: () => 6405 },
                accountId: 'bot_headless_town_wait_spot',
                coldLifeState: {
                    characterId: 6405,
                    stats: { woken: 0, waiting: townWaitBits, earning: { spotId: null, at: 21 } }
                }
            };
            assert.strictEqual(Situations.raised(waitingSession.coldLifeState.stats, 'earning_spot'), true,
                'fixture: TOWN-plane waiting makes Situations.raised true');
            assert.strictEqual(Situations.woken(waitingSession.coldLifeState.stats, 'earning_spot'), false,
                'fixture: TOWN-plane waiting keeps Situations.woken false');
            assert.strictEqual(DecisionEvents.needSpot(waitingSession), 'ask', 'first needSpot asks');
            waitingSession.nearRaise = null;
            assert.strictEqual(DecisionEvents.needSpot(waitingSession), 'ask',
                'cleared nearRaise with only TOWN-plane waiting must re-ask instead of latching wait');
            waitingSession.nearRaise = null;
            waitingSession.coldLifeState.stats.woken = Situations.BITS.earning_spot;
            assert.strictEqual(DecisionEvents.needSpot(waitingSession), 'wait',
                'control: actively woken earning_spot still waits');
        } finally {
            LifeState.cachedState = savedCached;
            LifeState.notifyNearFacts = savedNotify;
        }
    }

    // Outleveled-ground deadlock recovery when earning.spotId === null and gear_changed waits on TOWN plane:
    // Wall 1 (DecisionSections.outleveledOn), Wall 2 (woken vs TOWN-plane waiting), Wall 3 (BotRoute.trip).
    {
        const DecisionSections = invoke('GameServer/Bot/Economy/DecisionSections');
        const SpotValueTable = invoke('GameServer/Bot/AI/SpotValueTable');
        const keltirId = '-9_-19';
        const viableId = '-1_-20';
        assert.strictEqual(SpotValueTable.outleveled(keltirId, 26), 1, 'fixture: Lv 26 outlevels -9_-19 in SpotValueTable');
        assert.strictEqual(SpotValueTable.outleveled(viableId, 26), 0, 'fixture: Lv 26 does not outlevel -1_-20 in SpotValueTable');

        const fieldLoc = { locX: -47974, locY: -110822, locZ: -240 };
        const dionPlaza = { locX: 15670, locY: 142983, locZ: -2705 };
        const townWaitBits = ((Situations.BITS.earning_spot | Situations.BITS.build | Situations.BITS.gear_plan) << 8)
            | Situations.BITS.build | Situations.BITS.gear_plan;

        // Wall 1: DecisionSections outleveled fact falls back to state.spotId for solo field hunters with null earning.spotId.
        const nullEarningBase = {
            characterId: 6410,
            phase: 'cold',
            activity: 'hunting',
            level: 26,
            spotId: keltirId,
            loc: fieldLoc,
            vitals: { hp: 700, maxHp: 700, mp: 450, maxMp: 450 },
            inventory: {},
            stats: {
                classId: 50,
                role: 'buffer',
                woken: 0,
                waiting: townWaitBits,
                earning: {
                    spotId: null, shots: true, income: 0, expected: 0, earning: 0, error: 0, at: 100, drinks: false,
                    facts: { dead: 0, outleveled: 0, occupation: 0, riskDeaths: 0, recovery: 0, karma: 0, lines: 0 }
                },
                wishSections: { at: 50, outleveled: 0 }
            }
        };
        assert.strictEqual(DecisionSections.semanticFacts(nullEarningBase).outleveled, 1,
            'solo hunter on outleveled field spot with earning.spotId === null must report outleveled === 1');
        assert(Situations.detect(nullEarningBase, nullEarningBase).includes('spot_outleveled'),
            'Situations.detect must emit spot_outleveled on 0 -> 1 flip when earning.spotId is null');

        const restingNull = { ...nullEarningBase, activity: 'resting' };
        assert.strictEqual(DecisionSections.semanticFacts(restingNull).outleveled, 1,
            'solo resting bot on outleveled field spot with earning.spotId === null must report outleveled === 1');

        // Wall 1 controls: no spam when already recorded, no false trigger on viable spot, valid earning.spotId, party, town activity, or town plaza.
        const alreadyRecorded = {
            ...nullEarningBase,
            stats: {
                ...nullEarningBase.stats,
                earning: { ...nullEarningBase.stats.earning, facts: { ...nullEarningBase.stats.earning.facts, outleveled: 1 } }
            }
        };
        assert.strictEqual(Situations.detect(alreadyRecorded, alreadyRecorded).includes('spot_outleveled'), false,
            'control: recorded earning.facts.outleveled === 1 must not spam spot_outleveled');
        assert.strictEqual(DecisionSections.semanticFacts({ ...nullEarningBase, spotId: viableId }).outleveled, 0,
            'control: non-outleveled state.spotId with null earning.spotId stays outleveled === 0');
        assert.strictEqual(DecisionSections.semanticFacts({
            ...nullEarningBase,
            stats: { ...nullEarningBase.stats, earning: { ...nullEarningBase.stats.earning, spotId: viableId } }
        }).outleveled, 0, 'control: non-null earning.spotId takes precedence over outleveled state.spotId');
        assert.strictEqual(DecisionSections.semanticFacts({
            ...nullEarningBase,
            party: { partyId: 'headless-party-1', role: 'buffer' }
        }).outleveled, 0, 'control: party member with null earning.spotId must not trigger solo outleveled');
        assert.strictEqual(DecisionSections.semanticFacts({ ...nullEarningBase, activity: 'shopping' }).outleveled, 0,
            'control: shopping activity in town must not trigger field outleveled');
        assert.strictEqual(DecisionSections.semanticFacts({ ...nullEarningBase, activity: 'traveling' }).outleveled, 0,
            'control: traveling activity must not trigger field outleveled');
        assert.strictEqual(DecisionSections.semanticFacts({ ...nullEarningBase, activity: undefined }).outleveled, 0,
            'control: missing activity must not trigger field outleveled');
        assert.strictEqual(DecisionSections.semanticFacts({ ...nullEarningBase, loc: dionPlaza }).outleveled, 0,
            'control: town-plaza coordinates must not trigger field outleveled');

        // Wall 2 + Wall 3: BotRoute.trip consults spotAsk on outleveled ground when earning.spotId === null
        // and does not let TOWN-plane waiting mask earning_spot as pending.
        const keltirsSpot = {
            id: keltirId,
            name: 'Prairie Keltir fields',
            minLevel: 1,
            maxLevel: 4,
            avgLevel: 2,
            density: 10,
            tagsAuthoritative: true,
            tags: ['starter'],
            center: fieldLoc
        };
        const viableSpot = {
            id: viableId,
            name: 'Orc Barracks outskirts',
            minLevel: 17,
            maxLevel: 20,
            avgLevel: 18,
            density: 12,
            tagsAuthoritative: true,
            tags: [],
            center: { locX: -6000, locY: -115000, locZ: -3000 }
        };
        const levelMatchedSpot = {
            id: '2_26',
            name: 'Matched Lv 26 camp',
            minLevel: 24,
            maxLevel: 28,
            avgLevel: 26,
            density: 12,
            tagsAuthoritative: true,
            tags: [],
            center: { locX: 16000, locY: 162000, locZ: -3000 }
        };
        const catalog = [keltirsSpot, viableSpot, levelMatchedSpot];
        const savedFindCurrent = SpotService.findCurrentSpot;
        try {
            SpotService.findCurrentSpot = loc => {
                if (loc?.locX === fieldLoc.locX) return keltirsSpot;
                if (loc?.locX === levelMatchedSpot.center.locX) return levelMatchedSpot;
                return viableSpot;
            };
            const owner = {};
            const baseNow = 20_000_000;
            const MIN = 60 * 1000;

            assert.strictEqual(
                BotRoute.trip(owner, nullEarningBase, null, { spots: catalog, currentSpot: keltirsSpot, timestamp: baseNow })?.ask,
                'spot_empty',
                'outleveled ground with null earning.spotId must ask spot_empty via BotRoute.trip'
            );
            assert.strictEqual(
                BotRoute.trip(owner, nullEarningBase, null, { spots: catalog, currentSpot: keltirsSpot, timestamp: baseNow + 1000 })?.ask,
                'spot_empty',
                'dropped ask with TOWN-plane waiting (0x0706) must re-ask instead of latching wait'
            );
            const activelyWoken = {
                ...nullEarningBase,
                stats: Situations.raise({ ...nullEarningBase.stats }, 'spot_empty', null, Situations.place(nullEarningBase), 6410)
            };
            assert.strictEqual(
                BotRoute.trip(owner, activelyWoken, null, { spots: catalog, currentSpot: keltirsSpot, timestamp: baseNow + 2000 }),
                null,
                'actively woken earning_spot waits without re-asking'
            );
            const stillNullAfterAsk = {
                ...nullEarningBase,
                stats: { ...nullEarningBase.stats, earning: { ...nullEarningBase.stats.earning, at: 101 } }
            };
            assert.strictEqual(
                BotRoute.trip(owner, stillNullAfterAsk, null, { spots: catalog, currentSpot: keltirsSpot, timestamp: baseNow + 3000 }),
                null,
                'if decideEarning still returns null, bot hunts locally during backoff instead of looping'
            );
            assert.strictEqual(
                BotRoute.trip(owner, stillNullAfterAsk, null, { spots: catalog, currentSpot: keltirsSpot, timestamp: baseNow + 3000 + 5 * MIN })?.ask,
                'spot_empty',
                'bounded 5m retry re-asks from outleveled ground'
            );

            // Controls: non-outleveled ground with null earning.spotId does NOT ask; valid earning.spotId routes or stays without asking.
            const onMatched = { ...nullEarningBase, spotId: levelMatchedSpot.id, loc: levelMatchedSpot.center };
            assert.strictEqual(
                BotRoute.trip({}, onMatched, null, { spots: catalog, currentSpot: levelMatchedSpot, timestamp: baseNow }),
                null,
                'control: non-outleveled ground with null earning.spotId holds without asking spot_empty'
            );
            const withValidEarning = {
                ...nullEarningBase,
                stats: { ...nullEarningBase.stats, earning: { ...nullEarningBase.stats.earning, spotId: viableSpot.id } }
            };
            assert.strictEqual(
                BotRoute.trip({}, withValidEarning, null, { spots: catalog, currentSpot: keltirsSpot, timestamp: baseNow })?.spotId,
                viableSpot.id,
                'positive control: valid earning.spotId routes cleanly from outleveled ground to viableSpot'
            );
            const withGreyRecoveryEarning = {
                ...nullEarningBase,
                stats: { ...nullEarningBase.stats, earning: { ...nullEarningBase.stats.earning, spotId: keltirsSpot.id } }
            };
            assert.strictEqual(
                BotRoute.trip({}, withGreyRecoveryEarning, null, { spots: catalog, currentSpot: keltirsSpot, timestamp: baseNow }),
                null,
                'control: intentional grey-ground recovery holding keltirsSpot as earning.spotId stays without asking'
            );
        } finally {
            SpotService.findCurrentSpot = savedFindCurrent;
        }
    }

    // Non-earning builds preserve outleveled baseline instead of swallowing spot_outleveled,
    // and grade_changed on an already-outleveled spot wakes immediately rather than parking in STOP.
    {
        const Situations = invoke('GameServer/Bot/Situations');
        const DecisionSections = invoke('GameServer/Bot/Economy/DecisionSections');
        const Table = invoke('GameServer/Bot/AI/SpotValueTable');
        const keltirId = '-9_-19';
        const viableId = '-1_-20';
        assert.strictEqual(Table.outleveled(keltirId, 26), 1, 'fixture: Lv 26 outlevels -9_-19');
        assert.strictEqual(Table.outleveled(viableId, 26), 0, 'fixture: Lv 26 does not outlevel -1_-20');
        const greyHunter = {
            characterId: 6411,
            name: 'GreyConHunter',
            phase: 'cold',
            activity: 'hunting',
            level: 26,
            spotId: keltirId,
            loc: { locX: -85000, locY: 243000, locZ: -3700 },
            vitals: { hp: 700, maxHp: 700, mp: 450, maxMp: 450 },
            inventory: {},
            stats: {
                classId: 50,
                role: 'buffer',
                woken: 0,
                waiting: 0,
                earning: {
                    spotId: keltirId, shots: false, income: 0, expected: 0, earning: 0, error: 0, at: 100, drinks: false,
                    facts: { dead: 0, outleveled: 0, occupation: 0, riskDeaths: 0, recovery: 0, karma: 0, lines: 0 }
                },
                wishSections: { at: 100, outleveled: 0, grade: 'D' }
            }
        };
        const mockCtx = earningDecided => ({
            timestamp: 200,
            earning: greyHunter.stats.earning,
            earningDecided,
            network: { queue: [] },
            statsPacket: { kitRates: null },
            persona: { understanding: 0.5 }
        });
        const nonEarningSnap = DecisionSections.snapshot(greyHunter, mockCtx(false));
        assert.strictEqual(nonEarningSnap.outleveled, 0,
            'non-earning build preserves outleveled: 0 baseline instead of swallowing spot_outleveled');
        const afterNonEarning = { ...greyHunter, stats: { ...greyHunter.stats, wishSections: nonEarningSnap } };
        assert(Situations.detect(afterNonEarning, afterNonEarning).includes('spot_outleveled'),
            'spot_outleveled still fires after a non-earning build');
        const earningSnap = DecisionSections.snapshot(greyHunter, mockCtx(true));
        assert.strictEqual(earningSnap.outleveled, 1,
            'positive control: a build that decided earning_spot advances outleveled to 1');

        // A newly issued player_command to an already-outleveled spot takes earning_spot
        // (earningDecided: false) and MUST advance outleveled to 1 so round 1 does not
        // immediately fire spot_outleveled and replace the player command.
        const commandedStats = Situations.raise(
            { woken: 0, waiting: 0, earning: { spotId: viableId, at: 100 }, wishSections: { at: 150, outleveled: 0, grade: 'D' } },
            'player_command', { spotId: keltirId, at: 200, by: 1 },
            Situations.place({ phase: 'cold', activity: 'hunting', stats: {} }), 6411);
        assert.strictEqual(commandedStats.earning.command, true, 'fixture: player_command marks earning.command');
        assert.strictEqual(Situations.woken(commandedStats, 'earning_spot'), false, 'fixture: player_command took earning_spot');
        const commandedHunter = { ...greyHunter, stats: commandedStats };
        const commandedSnap = DecisionSections.snapshot(commandedHunter, {
            ...mockCtx(false), timestamp: 250, earning: commandedStats.earning
        });
        assert.strictEqual(commandedSnap.outleveled, 1,
            'newly issued player_command records outleveled: 1 baseline so commanded spot holds');
        const afterCommand = { ...commandedHunter, stats: { ...commandedHunter.stats, wishSections: commandedSnap } };
        assert.strictEqual(Situations.detect(afterCommand, afterCommand).includes('spot_outleveled'), false,
            'player_command to an already-outleveled spot does not immediately trigger spot_outleveled');
        // Negative control: once an older command's baseline was recorded as outleveled: 0
        // (commanded at in-level, later outleveled), a subsequent non-earning build must NOT
        // swallow spot_outleveled.
        const agedCommandHunter = { ...greyHunter, stats: {
            ...commandedStats, wishSections: { at: 250, outleveled: 0, grade: 'D' }
        } };
        const agedCommandSnap = DecisionSections.snapshot(agedCommandHunter, {
            ...mockCtx(false), timestamp: 300, earning: commandedStats.earning
        });
        assert.strictEqual(agedCommandSnap.outleveled, 0,
            'control: aged player_command whose baseline was 0 does not let a non-earning build swallow spot_outleveled');
        assert(Situations.detect({ ...agedCommandHunter, stats: { ...agedCommandHunter.stats, wishSections: agedCommandSnap } },
            { ...agedCommandHunter, stats: { ...agedCommandHunter.stats, wishSections: agedCommandSnap } }).includes('spot_outleveled'),
        'control: aged player_command still raises spot_outleveled after leveling past the spot');

        const greyStats = { woken: 0, waiting: 0, wishSections: { at: 200, outleveled: 1 }, earning: { spotId: keltirId, at: 100 } };
        const workPlace = Situations.place({ phase: 'cold', activity: 'hunting', stats: {} });
        const raisedGrey = Situations.raise({ ...greyStats }, 'grade_changed', null, workPlace, 6411);
        assert.strictEqual(Situations.woken(raisedGrey, 'earning_spot'), true,
            'grade_changed on an already-outleveled spot wakes earning_spot immediately');
        assert.strictEqual(Situations.woken(raisedGrey, 'build'), true,
            'grade_changed on an already-outleveled spot wakes build immediately');
        assert.strictEqual(Situations.woken(raisedGrey, 'gear_plan'), true,
            'grade_changed on an already-outleveled spot wakes gear_plan immediately');
        const normalStats = { woken: 0, waiting: 0, wishSections: { at: 200, outleveled: 0 }, earning: { spotId: viableId, at: 100 } };
        const raisedNormal = Situations.raise({ ...normalStats }, 'grade_changed', null, workPlace, 6411);
        assert.strictEqual(Situations.woken(raisedNormal, 'build'), false,
            'control: grade_changed on a non-outleveled spot still waits for STOP');
        assert.notStrictEqual(raisedNormal.waiting & 7, 0,
            'control: non-outleveled grade_changed parks bits in STOP waiting');
    }

    console.log('Cold worker leveling route planning checks passed');
} finally {
    SpotProfiles.findForState = originalFindForState;
    SpotService.findCurrentSpot = originalFindCurrentSpot;
    SpotService.arrivalPointForState = originalArrivalPointForState;
    GearAcquisitionPlanner.safeFallbackForPlan = originalSafeFallbackForPlan;
    LifeState.cachedState = originalCachedState;
    SpotProfiles.ensure = originalEnsure;
}
