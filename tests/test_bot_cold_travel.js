// Native input catalogue and own paths precede all game modules.
require('./helpers/databaseIsolation');
delete process.env.L2NODE_CONFIG_FILE;
delete process.env.L2NODE_SHARED_CONFIG_FILE;
delete process.env.N53_GAME_ROOT;
const fixture = require('./helpers/isolatedSocialDatabase')('late-cold-travel');
process.once('exit', () => require('node:fs').rmSync(fixture.directory, { recursive: true, force: true }));
const assert = require('assert');

require('../src/Global');
fixture.assertConfigured(options.default);
invoke('GameServer/DataCache').init();

const GoalExecutor = invoke('GameServer/Bot/Goals/GoalExecutor');
const BackgroundResolver = invoke('GameServer/Bot/Population/BackgroundResolver');
const SpotService = invoke('GameServer/Bot/AI/SpotService');

const state = {
    characterId: 7,
    name: 'Traveler',
    activity: 'hunting',
    currentRegion: 'Dion',
    loc: { locX: 15631, locY: 142885, locZ: -2704 },
    // Town trips are paid (N2, user 2026-10-04): a Scroll of Escape and the gatekeeper fee.
    adena: 100000,
    inventory: { 57: { selfId: 57, amount: 100000 }, 736: { selfId: 736, amount: 3 } },
    stats: {},
    vitals: { hp: 100, maxHp: 100, mp: 50, maxMp: 50 }
};
const goal = { type: 'upgrade_gear', plan: { expectedBenefit: 'market_search_for_weapon' } };
const started = GoalExecutor.beginMarketTravel(state, goal, Date.now());
assert.strictEqual(started.activity, 'traveling');
assert.strictEqual(started.stats.travel.townName, 'Giran');
assert.strictEqual(started.stats.travel.method, 'soe_gatekeeper');
assert(started.stats.travel.viaTown, 'market travel should first use SoE to the regional town');
assert.strictEqual(started.timing.nextResolveAt, started.stats.travel.arrivalAt, 'travel must sleep until its arrival event');

const nativeMidway = {
    ...started,
    stats: {
        ...started.stats,
        travel: {
            ...started.stats.travel,
            startedAt: Date.now() - 1000,
            arrivalAt: Date.now() + 10000
        }
    }
};
const nativeTransit = BackgroundResolver.resolveSolo({ state: nativeMidway, spot: null, timestamp: nativeMidway.stats.travel.startedAt + 1 });
assert.deepStrictEqual(nativeTransit.patch.loc, state.loc, 'SoE/gatekeeper transit must not visibly interpolate across the map');
assert.strictEqual(nativeTransit.patch.activity, 'traveling', 'native transit must remain traveling until its short cast/transit completes');
assert.strictEqual(nativeTransit.nextResolveAt, nativeMidway.stats.travel.arrivalAt, 'in-flight travel must retain its exact arrival deadline');

const sellStarted = GoalExecutor.beginMarketTravel({ ...state, activity: 'hunting', stats: {} }, {
    type: 'sell_inventory',
    plan: { expectedBenefit: 'market_sale_inventory' }
}, Date.now());
assert.strictEqual(sellStarted.stats.travel.reason, 'market_sale_inventory');

const midway = BackgroundResolver.resolveSolo({ state: started, spot: null, elapsedMs: 30000 });
assert.strictEqual(midway.patch.activity, 'traveling');
assert.strictEqual(midway.materialize.exp, 0);

const legacyTravel = {
    ...started,
    stats: { ...started.stats, travel: { ...started.stats.travel, method: undefined, arrivalAt: Date.now() + 600000 } }
};
const migrated = BackgroundResolver.resolveSolo({ state: legacyTravel, spot: null });
assert.strictEqual(migrated.patch.activity, 'shopping', 'old long Giran market travel must complete through the fast route');

const arrivedState = { ...started, stats: { ...started.stats, travel: { ...started.stats.travel, arrivalAt: Date.now() - 1, startedAt: Date.now() - 1000 } } };
const arrived = BackgroundResolver.resolveSolo({ state: arrivedState, spot: null });
assert.strictEqual(arrived.patch.activity, 'shopping');
assert.strictEqual(arrived.events[0].type, 'arrived_town');
assert(arrived.nextResolveAt <= Date.now(), 'arrival must make the shopping event due without another polling delay');

const unfinishedShoppingState = {
    ...arrivedState,
    activity: 'shopping',
    currentRegion: 'Giran',
    loc: { ...started.stats.travel.to },
    stats: { ...started.stats, travel: null }
};
// ARCH-NOTE: C2a preserves the native town steps. Arrival alone does not
// supply ColdMarketService's completed-visit input for the return boundary.
assert.strictEqual(GoalExecutor.finishMarketVisit(unfinishedShoppingState, Date.now()), null,
    'an arrived but unfinished visit must not start its return trip');
const shoppingState = {
    ...unfinishedShoppingState,
    stats: {
        ...unfinishedShoppingState.stats,
        townVisit: { ...unfinishedShoppingState.stats.townVisit, completed: true }
    }
};
// A solo visit's end hands the bot back to the worker: it rests in town on no spot, due
// now, and the worker's next step routes it (BotRoute); main starts no trip of its own.
const handedBack = GoalExecutor.finishMarketVisit(shoppingState, 1000);
assert.strictEqual(handedBack.activity, 'resting');
assert.strictEqual(handedBack.stats.travel ?? null, null, 'main starts no return trip for a solo bot');
assert.strictEqual(handedBack.spotId, null);
assert.strictEqual(handedBack.timing.nextResolveAt, 1000, 'the worker\'s next step is due now');
{
    // Regression: a solo bot in Giran with marketReturn === null and a completed townVisit
    // must still exit shopping to resting without needing recoverMissingReturn, while an
    // unfinished visit or a party member without recoverMissingReturn still returns null.
    const strandedGiran = {
        ...shoppingState,
        currentRegion: 'Giran',
        spotId: null,
        stats: { ...shoppingState.stats, marketReturn: null, townVisit: { town: 'Giran', reason: 'buy_craft_material', completed: true } }
    };
    const exited = GoalExecutor.finishMarketVisit(strandedGiran, 2000);
    assert(exited, 'solo bot in Giran with null marketReturn must exit shopping');
    assert.strictEqual(exited.activity, 'resting');
    assert.strictEqual(exited.spotId, null);
    assert.strictEqual(exited.timing.nextResolveAt, 2000);
    assert.strictEqual(GoalExecutor.finishMarketVisit({
        ...strandedGiran,
        stats: { ...strandedGiran.stats, townVisit: { town: 'Giran', reason: 'buy_craft_material', completed: false } }
    }, 2000), null, 'negative control: unfinished Giran townVisit must remain in shopping');
    assert.strictEqual(GoalExecutor.finishMarketVisit({
        ...strandedGiran,
        party: { partyId: 'cold-travel-party' }
    }, 2000), null, 'negative control: party member with null marketReturn still requires recoverMissingReturn');
    const partyRecovered = GoalExecutor.finishMarketVisit({
        ...strandedGiran,
        party: { partyId: 'cold-travel-party' }
    }, 2000, { recoverMissingReturn: true });
    assert(partyRecovered && partyRecovered.activity === 'resting',
        'party member with null marketReturn recovers when recoverMissingReturn is true');
    // Negative controls: companion supplyErrand, static service merchant/stationTrader, solo tradeMeeting,
    // and non-visit activities (crafting, dead, resting) must never be exited by finishMarketVisit.
    const ServiceIdentity = invoke('GameServer/Bot/AI/BotServiceIdentity');
    const configuredMerchant = ServiceIdentity.configuredMerchantNames()[0];
    assert(configuredMerchant, 'fixture requires a configured static merchant name');
    assert.strictEqual(GoalExecutor.finishMarketVisit({
        ...strandedGiran,
        stats: { ...strandedGiran.stats, supplyErrand: { playerId: 1, itemId: 1835, amount: 10 } }
    }, 2000), null, 'negative control: companion supplyErrand must not exit shopping');
    assert.strictEqual(GoalExecutor.finishMarketVisit({
        ...strandedGiran,
        activity: 'merchant',
        name: configuredMerchant
    }, 2000), null, 'negative control: static configured merchant must not exit merchant');
    assert.strictEqual(GoalExecutor.finishMarketVisit({
        ...strandedGiran,
        activity: 'merchant',
        stats: { ...strandedGiran.stats, stationTrader: true }
    }, 2000), null, 'negative control: static stationTrader must not exit merchant');
    assert.strictEqual(GoalExecutor.finishMarketVisit({
        ...strandedGiran,
        stats: { ...strandedGiran.stats, tradeMeeting: { id: 99, town: 'Giran' } }
    }, 2000), null, 'negative control: solo active tradeMeeting must not exit shopping');
    for (const nonVisit of ['crafting', 'dead', 'resting']) {
        assert.strictEqual(GoalExecutor.finishMarketVisit({
            ...strandedGiran,
            activity: nonVisit
        }, 2000), null, `negative control: ${nonVisit} activity must not be touched by finishMarketVisit`);
    }
}
{
    const Situations = invoke('GameServer/Bot/Situations');
    const nullEarningExit = GoalExecutor.finishMarketVisit({
        ...shoppingState,
        stats: { ...shoppingState.stats, woken: 0, waiting: 0, wishSections: {}, earning: { spotId: null, at: 1 } }
    }, 1000);
    assert.strictEqual(Situations.woken(nullEarningExit.stats, 'earning_spot'), true,
        'finishing a solo town visit with earning.spotId=null must wake earning_spot');
    const validEarningExit = GoalExecutor.finishMarketVisit({
        ...shoppingState,
        stats: { ...shoppingState.stats, woken: 0, waiting: 0, wishSections: {}, earning: { spotId: '9_2', at: 1 } }
    }, 1000);
    assert.strictEqual(validEarningExit.stats.woken, 0,
        'control: finishing a solo town visit with a valid earning.spotId leaves woken unchanged');
    assert.strictEqual(Situations.woken(validEarningExit.stats, 'earning_spot'), false);
    const wakeVisitExit = GoalExecutor.finishMarketVisit({
        ...shoppingState,
        stats: { ...shoppingState.stats, woken: 0, waiting: 0, wishSections: {}, earning: { spotId: '9_2', at: 1 } }
    }, 1000, { wakeVisit: true });
    assert.strictEqual(Situations.woken(wakeVisitExit.stats, 'build'), true,
        'finishing a solo town visit after a same-turn purchase/improvement wakes build via goal_done:visit');
    assert.strictEqual(Situations.woken(wakeVisitExit.stats, 'earning_spot'), false,
        'control: wakeVisit with valid earning.spotId wakes build only, not earning_spot');
}
const ignoringRemoteLead = GoalExecutor.finishMarketVisit({
    ...shoppingState,
    stats: { ...shoppingState.stats, marketLead: { town: 'Oren', itemId: 354 } }
}, Date.now());
assert.strictEqual(ignoringRemoteLead.activity, 'resting', 'a remote lead does not hold the visit\'s end');
// A party member goes back to its party's ground (its saved return).
const member = { ...shoppingState, party: { partyId: 'cold-travel-party' } };
const returning = GoalExecutor.finishMarketVisit(member, Date.now());
assert.strictEqual(returning.activity, 'traveling');
assert.strictEqual(returning.stats.travel.reason, 'return_after_market');
assert.strictEqual(returning.stats.travel.arrivalActivity, 'hunting');
assert.strictEqual(returning.stats.travel.method, 'gatekeeper_spot', 'returning from Giran must use the destination gatekeeper instead of walking across the world');
assert.strictEqual(returning.timing.nextResolveAt, returning.stats.travel.arrivalAt, 'return travel must sleep until its arrival event');

const returnedState = {
    ...returning,
    stats: {
        ...returning.stats,
        travel: { ...returning.stats.travel, arrivalAt: Date.now() - 1, startedAt: Date.now() - 1000 }
    }
};
const returned = BackgroundResolver.resolveSolo({ state: returnedState, spot: null });
assert.strictEqual(returned.patch.activity, 'hunting');
assert.strictEqual(returned.patch.currentRegion, 'Dion');
assert.strictEqual(returned.patch.stats.marketReturn, null);
assert.strictEqual(returned.events[0].type, 'returned_to_spot');

const originalFindById = SpotService.findById;
const originalArrivalPointForState = SpotService.arrivalPointForState;
const legacyMineSpot = {
    id: '29_-30',
    name: 'Mithril Mines',
    center: { locX: 176673, locY: -177656, locZ: 801 }
};
try {
    SpotService.findById = (id) => id === legacyMineSpot.id ? legacyMineSpot : null;
    SpotService.arrivalPointForState = (bot, spot) => ({
        locX: spot.center.locX + 137,
        locY: spot.center.locY - 91,
        locZ: spot.center.locZ
    });
    const rejoining = GoalExecutor.finishMarketVisit({
        ...member,
        stats: {
            ...member.stats,
            marketReturn: {
                spotId: legacyMineSpot.id,
                regionName: 'Akaste Bone Soldier fields',
                loc: { ...legacyMineSpot.center }
            }
        }
    }, Date.now());
    assert.strictEqual(rejoining.stats.travel.spotId, legacyMineSpot.id, 'a party member goes back to the spot it left');
    assert.strictEqual(rejoining.stats.travel.regionName, legacyMineSpot.name);
    assert.deepStrictEqual(rejoining.stats.travel.to, {
        locX: legacyMineSpot.center.locX + 137,
        locY: legacyMineSpot.center.locY - 91,
        locZ: legacyMineSpot.center.locZ
    }, 'market returns must use a distributed spawn-aware arrival point');
} finally {
    SpotService.findById = originalFindById;
    SpotService.arrivalPointForState = originalArrivalPointForState;
}

const boundaryArrival = SpotService.arrivalPointForState({ characterId: 2 }, {
    id: '0_0',
    center: { locX: 1, locY: 1, locZ: 0 },
    arrivalPoints: [{ locX: 1, locY: 1, locZ: 0 }]
});
assert(boundaryArrival.locX >= 0 && boundaryArrival.locX < 6000,
    'spawn-aware arrival offsets must remain inside the destination X grid');
assert(boundaryArrival.locY >= 0 && boundaryArrival.locY < 6000,
    'spawn-aware arrival offsets must remain inside the destination Y grid');
const anonymousSpot = {
    id: '1_1',
    center: { locX: 9000, locY: 9000, locZ: 0 },
    arrivalPoints: [{ locX: 8500, locY: 8500, locZ: 0 }, { locX: 9500, locY: 9500, locZ: 0 }]
};
const anonymousA = {};
const anonymousB = {};
const anonymousArrivalA = SpotService.arrivalPointForState(anonymousA, anonymousSpot);
assert.deepStrictEqual(SpotService.arrivalPointForState(anonymousA, anonymousSpot), anonymousArrivalA,
    'an anonymous state object must retain a deterministic arrival point during the process lifetime');
assert.notDeepStrictEqual(SpotService.arrivalPointForState(anonymousB, anonymousSpot), anonymousArrivalA,
    'distinct anonymous state objects must not collapse onto one shared arrival point');

console.log('Bot cold travel checks passed');

const Geo = invoke('GameServer/Geodata/GeodataEngine');
const originalHeight = Geo.getHeight;
try {
    const anchor = { locX: 145224, locY: 120001, locZ: -4500 };
    const lair = { id: '24_20:antharas_lair', center: anchor, arrivalPoints: [anchor] };
    Geo.getHeight = () => 160; // A nearby geodata cell resolves to the surface.
    for (let characterId = 1; characterId <= 100; characterId++) {
        const arrival = SpotService.arrivalPointForState({ characterId }, lair);
        assert(SpotService.containsLocation(lair, arrival), 'arrival must stay on the dungeon layer as well as in its grid');
        assert.strictEqual(arrival.locZ, -4500, 'known spawn height survives an incompatible surface result');
    }
    const field = { id: '24_20', center: { ...anchor, locZ: 160 } };
    Geo.getHeight = () => -4500;
    assert(SpotService.containsLocation(field, SpotService.arrivalPointForState({ characterId: 7 }, field)),
        'surface hunters must not be placed in the dungeon below them');
    const invalid = { ...lair, center: field.center, arrivalPoints: [field.center] };
    Geo.getHeight = () => 160;
    assert.strictEqual(SpotService.arrivalPointForState({ characterId: 7 }, invalid), null,
        'a profile without any valid arrival must fail closed');
} finally { Geo.getHeight = originalHeight; }

(async () => {
    const Population = invoke('GameServer/Bot/Population/PopulationService');
    const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
    const ColdMarket = invoke('GameServer/Bot/Economy/ColdMarketService');
    const AfkMarket = invoke('GameServer/Bot/Economy/BotAfkMarketService');
    const Needs = invoke('GameServer/Bot/Goals/NeedsEvaluator');
    const Improvements = invoke('GameServer/Bot/Economy/BotImprovementService');
    const originals = {
        upsert: LifeState.upsertState,
        hotRow: LifeState.hotRow,
        cachedState: LifeState.cachedState,
        finishTownErrands: ColdMarket.finishTownErrands,
        reconcile: AfkMarket.reconcile,
        needs: Needs.needs,
        reviewCrystal: Improvements.reviewColdCrystalVisit,
        acqTravel: Improvements.acquisitionTravel
    };
    const upserts = [];
    LifeState.hotRow = () => null;
    LifeState.cachedState = () => null;
    LifeState.upsertState = async (nextState, reason) => { upserts.push({ state: nextState, reason }); return nextState; };
    ColdMarket.finishTownErrands = async s => s;
    AfkMarket.reconcile = async s => ({ state: s, changed: false });
    Needs.needs = () => [];
    Improvements.reviewColdCrystalVisit = async s => s;
    Improvements.acquisitionTravel = () => null;
    try {
        // Positive control: finishColdMarketStep with improved=true outside shopping preserves current activity
        // even when marketReturn.loc is still set on stats.
        const huntingBase = { ...shoppingState, activity: 'hunting', currentRegion: 'Giran', spotId: null,
            stats: { ...shoppingState.stats, marketReturn: null, townVisit: null } };
        const keptHunting = await Population.finishColdMarketStep(huntingBase, null, false,
            { state: huntingBase, closed: true }, { state: huntingBase, improved: true }, null);
        assert.strictEqual(keptHunting.activity, 'hunting',
            'in-field or non-visit improvement/purchase without marketReturn must not force activity to shopping');
        assert.strictEqual(upserts.at(-1)?.reason, 'market_batch_continue');

        const huntingWithReturn = { ...shoppingState, activity: 'hunting', currentRegion: 'Giran', spotId: '9_2',
            stats: { ...shoppingState.stats, marketReturn: { loc: { locX: 100, locY: 200, locZ: -3000 }, spotId: '9_2' }, townVisit: null } };
        const keptHuntingWithReturn = await Population.finishColdMarketStep(huntingWithReturn, null, false,
            { state: huntingWithReturn, closed: true }, { state: huntingWithReturn, improved: true }, null);
        assert.strictEqual(keptHuntingWithReturn.activity, 'hunting',
            'hunting with improved=true and marketReturn.loc set must preserve hunting activity');

        // Regression: traveling with improved=true and marketReturn.loc returns directly without overwriting activity or nextResolveAt.
        const arrivalAt = Date.now() + 90000;
        const travelingWithReturn = {
            ...shoppingState, activity: 'traveling', currentRegion: 'Giran',
            timing: { activityStartedAt: Date.now() - 1000, nextResolveAt: arrivalAt },
            stats: {
                ...shoppingState.stats,
                marketReturn: { loc: { locX: 100, locY: 200, locZ: -3000 }, spotId: '9_2' },
                travel: { reason: 'return_after_market', arrivalActivity: 'hunting', arrivalAt }
            }
        };
        const upsertsBeforeTravel = upserts.length;
        const keptTraveling = await Population.finishColdMarketStep(travelingWithReturn, null, false,
            { state: travelingWithReturn, closed: true }, { state: travelingWithReturn, improved: true }, null);
        assert.strictEqual(keptTraveling, travelingWithReturn,
            'traveling with improved=true must return directly without rewriting activity or timing');
        assert.strictEqual(keptTraveling.activity, 'traveling');
        assert.strictEqual(keptTraveling.timing.nextResolveAt, arrivalAt);
        assert.strictEqual(upserts.length, upsertsBeforeTravel, 'traveling state must not trigger market_batch_continue upsert');

        // Positive control: active shopping visit still stays in shopping for batch follow-up.
        const activeShop = { ...shoppingState, activity: 'shopping', currentRegion: 'Giran' };
        const stayedShopping = await Population.finishColdMarketStep(activeShop, null, false,
            { state: activeShop, closed: true }, { state: activeShop, purchased: true }, null);
        assert.strictEqual(stayedShopping.activity, 'shopping',
            'active shopping visit stays in shopping for follow-up batch pass');

        // Positive control: stranded Giran shopper with marketReturn=null exits to resting at visit end.
        const strandedShop = { ...shoppingState, activity: 'shopping', currentRegion: 'Giran', spotId: null,
            stats: { ...shoppingState.stats, marketReturn: null, townVisit: { town: 'Giran', reason: 'buy_craft_material', completed: true } } };
        const finished = await Population.finishColdMarketStep(strandedShop, null, false,
            { state: strandedShop, closed: true }, { state: strandedShop, purchased: false }, null);
        assert.strictEqual(finished.activity, 'resting',
            'finishColdMarketStep must exit stranded Giran shopper with null marketReturn to resting');
        assert.strictEqual(upserts.at(-1)?.reason, 'market_visit_complete');
    } finally {
        LifeState.upsertState = originals.upsert;
        LifeState.hotRow = originals.hotRow;
        LifeState.cachedState = originals.cachedState;
        ColdMarket.finishTownErrands = originals.finishTownErrands;
        AfkMarket.reconcile = originals.reconcile;
        Needs.needs = originals.needs;
        Improvements.reviewColdCrystalVisit = originals.reviewCrystal;
        Improvements.acquisitionTravel = originals.acqTravel;
    }
})().catch(error => { console.error(error); process.exitCode = 1; });
