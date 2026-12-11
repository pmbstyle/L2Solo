'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const nodePath = require('node:path');

const isolated = require('./helpers/isolatedSocialDatabase')('test_offer_order', nodePath.resolve(__dirname, '..'));
require('./helpers/databaseIsolation');
require('../src/Global');
isolated.assertConfigured(options.default);
process.on('exit', () => fs.rmSync(isolated.directory, { recursive: true, force: true }));

const DataCache = invoke('GameServer/DataCache');
DataCache.init();

const OfferOrder = require('../src/GameServer/Bot/Economy/OfferOrder');
const TownRespawn = require('../src/GameServer/World/TownRespawn');
const BotHuntEfficiency = invoke('GameServer/Bot/AI/BotHuntEfficiency');

const TOWNS = TownRespawn.towns;
const GIRAN = TOWNS.giran_town;
const DION = TOWNS.dion_town;
const GLUDIO = TOWNS.gludio_town;
const DWARVEN = TOWNS.dwarven_village;

function orderSign(value) {
    return value < 0 ? -1 : value > 0 ? 1 : 0;
}

function assertAntisymmetric(compareFn, left, right, extra, expectedSign, label) {
    const forward = compareFn(left, right, extra);
    const reverse = compareFn(right, left, extra);
    assert.strictEqual(orderSign(forward), expectedSign, `${label} (forward)`);
    assert.strictEqual(orderSign(reverse), expectedSign === 0 ? 0 : -expectedSign, `${label} (reverse)`);
}

function permutations(items) {
    if (items.length <= 1) return [items.slice()];
    const result = [];
    for (let i = 0; i < items.length; i++) {
        const rest = items.slice(0, i).concat(items.slice(i + 1));
        for (const tail of permutations(rest)) {
            result.push([items[i], ...tail]);
        }
    }
    return result;
}

// 1. townDistance & compareDistance
function testDistanceOrdering() {
    const giran = { town: 'Giran' };
    const dion = { town: 'Dion' };
    const gludio = { town: 'Gludio' };
    const oren = { town: 'Oren' };
    const aden = { town: 'Aden' };
    const goddard = { town: 'Goddard' };
    const unknownA = { town: 'Nowhere' };
    const unknownB = { town: 'AlsoNowhere' };
    const missingTown = {};

    // Real distances: X-sign sensitive (Giran vs Gludio) and Y-sign sensitive (Aden vs Goddard).
    const nearGiran = { locX: 83000, locY: 147000 };
    assert.strictEqual(OfferOrder.compareDistance(giran, dion, nearGiran), -1);
    assert.strictEqual(OfferOrder.compareDistance(dion, giran, nearGiran), 1);
    assert.strictEqual(OfferOrder.compareDistance(giran, gludio, nearGiran), -1);
    assert.strictEqual(OfferOrder.compareDistance(gludio, giran, nearGiran), 1);

    const nearAden = { locX: 147000, locY: 25000 };
    assert.strictEqual(OfferOrder.compareDistance(aden, goddard, nearAden), -1);
    assert.strictEqual(OfferOrder.compareDistance(goddard, aden, nearAden), 1);

    const nearGoddard = { locX: 147000, locY: -55000 };
    assert.strictEqual(OfferOrder.compareDistance(goddard, aden, nearGoddard), -1);
    assert.strictEqual(OfferOrder.compareDistance(aden, goddard, nearGoddard), 1);

    // Numeric string coordinates coerce cleanly.
    assert.strictEqual(OfferOrder.compareDistance(giran, dion, { locX: '83000', locY: '147000' }), -1);
    assert.strictEqual(OfferOrder.compareDistance(giran, dion, { locX: '0', locY: '0' }), 0);

    // Equal distances: same town and exact midpoint between Giran and Dion.
    assert.strictEqual(OfferOrder.compareDistance(giran, { town: 'Giran' }, nearGiran), 0);
    const midpoint = { locX: (GIRAN.locX + DION.locX) / 2, locY: (GIRAN.locY + DION.locY) / 2 };
    assert.strictEqual(OfferOrder.compareDistance(giran, dion, midpoint), 0);
    assert.strictEqual(OfferOrder.compareDistance(dion, giran, midpoint), 0);

    // Unknown or missing towns evaluate to Infinity and lose to known towns.
    assert.strictEqual(OfferOrder.compareDistance(giran, unknownA, nearGiran), -1);
    assert.strictEqual(OfferOrder.compareDistance(unknownA, giran, nearGiran), 1);
    assert.strictEqual(OfferOrder.compareDistance(giran, missingTown, nearGiran), -1);
    assert.strictEqual(OfferOrder.compareDistance(unknownA, unknownB, nearGiran), 0);
    assert.strictEqual(OfferOrder.compareDistance(null, giran, nearGiran), 1);
    assert.strictEqual(OfferOrder.compareDistance(giran, undefined, nearGiran), -1);
    assert.strictEqual(OfferOrder.compareDistance(null, undefined, nearGiran), 0);

    // Unknown origin (0, 0) and non-finite coordinates yield Infinity for every town.
    const invalidOrigins = [
        { locX: 0, locY: 0 },
        { locX: NaN, locY: 147000 },
        { locX: 83000, locY: NaN },
        { locX: Infinity, locY: 147000 },
        { locX: 83000, locY: -Infinity },
        { locX: 'bad', locY: 147000 },
        { locX: 83000, locY: 'bad' },
        {},
        null,
        undefined
    ];
    for (const badOrigin of invalidOrigins) {
        assert.strictEqual(OfferOrder.compareDistance(giran, dion, badOrigin), 0,
            `invalid origin ${JSON.stringify(badOrigin)} must tie known towns`);
        assert.strictEqual(OfferOrder.compareDistance(giran, unknownA, badOrigin), 0,
            `invalid origin ${JSON.stringify(badOrigin)} must tie known and unknown towns`);
    }

    // Single-zero axis (only X === 0 or only Y === 0) is a valid coordinate, not unknown (0, 0).
    const xZeroOrigin = { locX: 0, locY: 147904 };
    assert.strictEqual(OfferOrder.compareDistance(dion, giran, xZeroOrigin), -1);
    assert.strictEqual(OfferOrder.compareDistance(giran, dion, xZeroOrigin), 1);
    assert.strictEqual(OfferOrder.compareDistance(giran, unknownA, xZeroOrigin), -1);

    const yZeroOrigin = { locX: 83396, locY: 0 };
    assert.strictEqual(OfferOrder.compareDistance(oren, giran, yZeroOrigin), -1);
    assert.strictEqual(OfferOrder.compareDistance(giran, oren, yZeroOrigin), 1);
    assert.strictEqual(OfferOrder.compareDistance(giran, unknownA, yZeroOrigin), -1);
}

// 2. farmingOrigin
function testFarmingOrigin() {
    const returnCenter = { locX: 1000, locY: 2000, locZ: -100 };
    const activeCenter = { locX: 3000, locY: 4000, locZ: -200 };
    const returnLoc = { locX: 5000, locY: 6000, locZ: -300 };
    const stateLoc = { locX: 7000, locY: 8000, locZ: -400 };
    const spots = new Map([
        ['return_spot', { id: 'return_spot', center: returnCenter }],
        ['active_spot', { id: 'active_spot', center: activeCenter }],
        ['no_center', { id: 'no_center', center: null }]
    ]);
    const findSpot = (id) => spots.get(id) || null;
    const mustNotCall = () => {
        throw new Error('findSpot must not be called when no spotId is present');
    };

    // marketReturn.spotId takes precedence over state.spotId.
    assert.strictEqual(OfferOrder.farmingOrigin({
        spotId: 'active_spot',
        loc: stateLoc,
        stats: { marketReturn: { spotId: 'return_spot', loc: returnLoc } }
    }, findSpot), returnCenter);

    // Only marketReturn.spotId present.
    assert.strictEqual(OfferOrder.farmingOrigin({
        loc: stateLoc,
        stats: { marketReturn: { spotId: 'return_spot', loc: returnLoc } }
    }, findSpot), returnCenter);

    // Only state.spotId present.
    assert.strictEqual(OfferOrder.farmingOrigin({
        spotId: 'active_spot',
        loc: stateLoc,
        stats: {}
    }, findSpot), activeCenter);

    // Missing spot or missing center falls back to marketReturn.loc, then state.loc.
    assert.strictEqual(OfferOrder.farmingOrigin({
        spotId: 'active_spot',
        loc: stateLoc,
        stats: { marketReturn: { spotId: 'missing_spot', loc: returnLoc } }
    }, findSpot), returnLoc);

    assert.strictEqual(OfferOrder.farmingOrigin({
        spotId: 'no_center',
        loc: stateLoc,
        stats: { marketReturn: { loc: returnLoc } }
    }, findSpot), returnLoc);

    assert.strictEqual(OfferOrder.farmingOrigin({
        spotId: 'missing_spot',
        loc: stateLoc,
        stats: {}
    }, findSpot), stateLoc);

    // Without any spotId, findSpot is not called.
    assert.strictEqual(OfferOrder.farmingOrigin({
        loc: stateLoc,
        stats: { marketReturn: { loc: returnLoc } }
    }, mustNotCall), returnLoc);

    assert.strictEqual(OfferOrder.farmingOrigin({ loc: stateLoc }, mustNotCall), stateLoc);
    assert.strictEqual(OfferOrder.farmingOrigin({}, mustNotCall), undefined);
    assert.strictEqual(OfferOrder.farmingOrigin(null, mustNotCall), undefined);
    assert.strictEqual(OfferOrder.farmingOrigin(undefined, mustNotCall), undefined);
}

// 3. landedPrice
function testLandedPrice() {
    const trip = (town) => ({ Giran: 40, Dion: 120 }[town] ?? Infinity);

    assert.strictEqual(OfferOrder.landedPrice({ price: 250, town: 'Giran' }, null), 250);
    assert.strictEqual(OfferOrder.landedPrice({ price: '250', town: 'Giran' }), 250);
    assert.strictEqual(OfferOrder.landedPrice({ price: 0, town: 'Giran' }, trip), 40);
    assert.strictEqual(OfferOrder.landedPrice({ price: 250, town: 'Giran' }, trip), 290);
    assert.strictEqual(OfferOrder.landedPrice({ price: 250, town: 'Dion' }, trip), 370);
    assert.strictEqual(OfferOrder.landedPrice({ price: 250, town: 'Nowhere' }, trip), Infinity);
}

// 4. compareOffers (landed price, fromPlayer, NPC, recordId, lineId, town, sourceId, compareIds)
function testCompareOffers() {
    const base = (extra = {}) => ({
        price: 100,
        town: 'Giran',
        sourceType: 'afk_bot_store',
        sellerKind: 'bot',
        playerPriority: false,
        recordId: 10,
        lineId: 10,
        sourceId: 10,
        ...extra
    });

    // Tier 1: landed price (raw price + trip cost).
    const cheaperNpc = base({ price: 99, sourceType: 'npc', recordId: 999 });
    const dearerPlayer = base({ price: 100, sellerKind: 'player', playerPriority: true, recordId: 1 });
    assertAntisymmetric(OfferOrder.compareOffers, cheaperNpc, dearerPlayer, null, -1,
        'cheaper NPC beats dearer player');

    const trip = (town) => ({ Giran: 10, Dion: 50, Aden: 30 }[town] ?? Infinity);
    const giran100 = base({ price: 100, town: 'Giran' }); // landed 110
    const dion90 = base({ price: 90, town: 'Dion' }); // landed 140
    assertAntisymmetric(OfferOrder.compareOffers, giran100, dion90, trip, -1,
        'lower landed price beats lower sticker price');

    // Equal landed price via different sticker + trip falls through to Tier 2.
    const dionPlayer = base({ price: 90, town: 'Dion', sellerKind: 'player', recordId: 99 }); // landed 140
    const adenBot = base({ price: 110, town: 'Aden', sellerKind: 'bot', recordId: 1 }); // landed 140
    assertAntisymmetric(OfferOrder.compareOffers, dionPlayer, adenBot, trip, -1,
        'equal landed price falls through to player priority');

    // Reachable finite landed price beats unreachable Infinity; two Infinity prices tie and fall through.
    const unreachableBot = base({ price: 1, town: 'UnknownTown', recordId: 1 });
    const unreachablePlayer = base({ price: 999, town: 'UnknownTown', playerPriority: true, recordId: 99 });
    assertAntisymmetric(OfferOrder.compareOffers, giran100, unreachableBot, trip, -1,
        'finite landed price beats Infinity');
    assertAntisymmetric(OfferOrder.compareOffers, unreachablePlayer, unreachableBot, trip, -1,
        'equal Infinity landed prices fall through to player priority');

    // Tier 2: fromPlayer (playerPriority === true || sellerKind === 'player').
    const byPriorityFlag = base({ playerPriority: true, sellerKind: 'bot', recordId: 500 });
    const bySellerKind = base({ playerPriority: false, sellerKind: 'player', recordId: 500 });
    const bySellerKindOmittedFlag = base({ sellerKind: 'player', recordId: 500 });
    delete bySellerKindOmittedFlag.playerPriority;
    const botOffer = base({ playerPriority: false, sellerKind: 'bot', recordId: 1 });
    const fixedOffer = base({ sourceType: 'configured_store', sellerKind: 'fixed', playerPriority: false, recordId: 1 });
    const npcOffer = base({ sourceType: 'npc', sellerKind: undefined, playerPriority: false, recordId: 1 });

    for (const playerOffer of [byPriorityFlag, bySellerKind, bySellerKindOmittedFlag]) {
        for (const nonPlayer of [botOffer, fixedOffer, npcOffer]) {
            assertAntisymmetric(OfferOrder.compareOffers, playerOffer, nonPlayer, null, -1,
                'player offer beats bot/fixed/NPC at equal landed price');
        }
    }

    // Strict boolean check for playerPriority and non-empty check for sellerKind.
    const truthyNumPriority = base({ playerPriority: 1, sellerKind: 'bot', recordId: 20 });
    const truthyStrPriority = base({ playerPriority: 'true', sellerKind: 'bot', recordId: 20 });
    const emptySellerKind = base({ playerPriority: false, sellerKind: '', recordId: 20 });
    const sourceTypeOnly = base({ sourceType: 'afk_player_store', sellerKind: 'bot', playerPriority: false, recordId: 20 });
    const botEarlierId = base({ playerPriority: false, sellerKind: 'bot', recordId: 5 });
    for (const notPlayer of [truthyNumPriority, truthyStrPriority, emptySellerKind, sourceTypeOnly]) {
        assertAntisymmetric(OfferOrder.compareOffers, botEarlierId, notPlayer, null, -1,
            'non-matching player flags must not grant player priority');
    }

    // Two player offers tie on Tier 2 and fall through to recordId.
    const playerRec2 = base({ playerPriority: true, sellerKind: 'bot', recordId: 2 });
    const playerRec10 = base({ playerPriority: false, sellerKind: 'player', recordId: 10 });
    assertAntisymmetric(OfferOrder.compareOffers, playerRec2, playerRec10, null, -1,
        'two player offers tie on priority and fall through to recordId');

    // Tier 3: non-NPC beats NPC at equal landed price & equal player status.
    const botHighId = base({ sourceType: 'afk_bot_store', recordId: 999 });
    const fixedHighId = base({ sourceType: 'configured_store', sellerKind: 'fixed', recordId: 999 });
    const privateHighId = base({ sourceType: 'private_store', sellerKind: 'bot', recordId: 999 });
    const npcLowId = base({ sourceType: 'npc', sellerKind: undefined, recordId: 1 });
    for (const nonNpc of [botHighId, fixedHighId, privateHighId]) {
        assertAntisymmetric(OfferOrder.compareOffers, nonNpc, npcLowId, null, -1,
            'non-NPC beats NPC at equal price');
    }

    // Two NPC offers tie on Tier 3 and fall through to recordId/town.
    const npcRec2 = base({ sourceType: 'npc', recordId: 2, town: 'Giran' });
    const npcRec10 = base({ sourceType: 'npc', recordId: 10, town: 'Aden' });
    assertAntisymmetric(OfferOrder.compareOffers, npcRec2, npcRec10, null, -1,
        'two NPC offers fall through to recordId');

    // Tier 4: recordId (numeric order 2 < 10, not lexicographical '10' < '2'; null/undefined default to 0).
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ recordId: 2, lineId: 99, town: 'Talking Island', sourceId: 999 }),
        base({ recordId: 10, lineId: 1, town: 'Aden', sourceId: 1 }),
        null, -1, 'numeric recordId 2 beats 10');
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ recordId: '2', lineId: 99 }),
        base({ recordId: '10', lineId: 1 }),
        null, -1, 'numeric string recordId "2" beats "10"');

    // recordId ?? 0: undefined ties with 0 and falls through to lineId; -1 beats undefined.
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ recordId: 0, lineId: 5 }),
        base({ recordId: undefined, lineId: 20 }),
        null, -1, 'undefined recordId defaults to 0 and ties with 0');
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ recordId: -1, lineId: 99 }),
        base({ recordId: undefined, lineId: 1 }),
        null, -1, 'negative recordId beats undefined (0)');

    // Tier 5: lineId (numeric order 2 < 10; null/undefined default to 0).
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ lineId: 2, town: 'Talking Island', sourceId: 999 }),
        base({ lineId: 10, town: 'Aden', sourceId: 1 }),
        null, -1, 'numeric lineId 2 beats 10');
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ lineId: '2', town: 'Talking Island' }),
        base({ lineId: '10', town: 'Aden' }),
        null, -1, 'numeric string lineId "2" beats "10"');
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ lineId: 0, town: 'Aden' }),
        base({ lineId: undefined, town: 'Oren' }),
        null, -1, 'undefined lineId defaults to 0 and ties with 0');

    // Tier 6: town (lexicographical; missing/falsy town coerces to "").
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ town: 'Aden', sourceId: 999 }),
        base({ town: 'Giran', sourceId: 1 }),
        null, -1, 'town name Aden beats Giran');
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ town: undefined, sourceId: 999 }),
        base({ town: 'Aden', sourceId: 1 }),
        null, -1, 'missing town coerces to empty string before Aden');
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ town: null, sourceId: 2 }),
        base({ town: '', sourceId: 10 }),
        null, -1, 'null and empty town tie and fall through to sourceId');

    // Tier 7: sourceId (exercises compareIds directly across numeric, string, mixed, null/undefined, Infinity).
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ sourceId: 2 }), base({ sourceId: 10 }), null, -1, 'numeric sourceId 2 < 10');
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ sourceId: '2' }), base({ sourceId: '10' }), null, -1, 'numeric string sourceId "2" < "10"');
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ sourceId: -5 }), base({ sourceId: 2 }), null, -1, 'negative sourceId -5 < 2');
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ sourceId: 'alpha' }), base({ sourceId: 'beta' }), null, -1, 'non-numeric string sourceId alpha < beta');

    // Mixed numeric vs non-numeric string sourceId: non-zero and antisymmetric.
    const mixedLeft = base({ sourceId: 10 });
    const mixedRight = base({ sourceId: 'alpha' });
    const mixedFwd = OfferOrder.compareOffers(mixedLeft, mixedRight);
    const mixedRev = OfferOrder.compareOffers(mixedRight, mixedLeft);
    assert.notStrictEqual(mixedFwd, 0, 'mixed numeric and non-numeric IDs must not tie');
    assert.strictEqual(Math.sign(mixedFwd), -Math.sign(mixedRev), 'mixed ID comparison must be antisymmetric');

    // Missing / null / undefined sourceId.
    assert.strictEqual(OfferOrder.compareOffers(base({ sourceId: undefined }), base({ sourceId: undefined })), 0);
    assert.strictEqual(OfferOrder.compareOffers(base({ sourceId: null }), base({ sourceId: undefined })), 0);
    assert.strictEqual(OfferOrder.compareOffers(base({ sourceId: undefined }), base({ sourceId: null })), 0);
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ sourceId: undefined }), base({ sourceId: 5 }), null, -1, 'undefined sourceId < 5');
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ sourceId: null }), base({ sourceId: 5 }), null, -1, 'null sourceId (0) < 5');
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ sourceId: null }), base({ sourceId: 'a' }), null, -1, 'null sourceId ("") < "a"');
    assertAntisymmetric(OfferOrder.compareOffers,
        base({ sourceId: undefined }), base({ sourceId: 'a' }), null, -1, 'undefined sourceId ("") < "a"');

    // Non-finite numeric sourceId falls back to finite localeCompare rather than returning Infinity/NaN.
    const infVsNum = OfferOrder.compareOffers(base({ sourceId: Infinity }), base({ sourceId: 10 }));
    const numVsInf = OfferOrder.compareOffers(base({ sourceId: 10 }), base({ sourceId: Infinity }));
    assert(Number.isFinite(infVsNum) && infVsNum !== 0, 'Infinity sourceId falls back to finite string compare');
    assert.strictEqual(Math.sign(infVsNum), -Math.sign(numVsInf), 'Infinity sourceId compare is antisymmetric');

    // Identical offers return strictly 0.
    assert.strictEqual(OfferOrder.compareOffers(base(), base()), 0);

    // Reflexivity, antisymmetry, and transitivity across a 12-offer deck spanning all 7 tiers.
    const deck = [
        base({ price: 80, town: 'Giran', sourceType: 'npc', recordId: 50 }),
        base({ price: 90, town: 'Giran', playerPriority: true, recordId: 10 }),
        base({ price: 90, town: 'Giran', sellerKind: 'player', recordId: 2 }),
        base({ price: 90, town: 'Giran', sellerKind: 'bot', recordId: 2, lineId: 2, sourceId: 2 }),
        base({ price: 90, town: 'Giran', sellerKind: 'bot', recordId: 2, lineId: 2, sourceId: 10 }),
        base({ price: 90, town: 'Giran', sellerKind: 'bot', recordId: 2, lineId: 10, sourceId: 1 }),
        base({ price: 90, town: 'Giran', sellerKind: 'bot', recordId: 10, lineId: 1, sourceId: 1 }),
        base({ price: 90, town: 'Giran', sourceType: 'npc', recordId: 1, lineId: 1, sourceId: 1 }),
        base({ price: 70, town: 'Aden', sellerKind: 'bot', recordId: 2, lineId: 2, sourceId: 5 }), // landed 100 (same as Giran 90)
        base({ price: 50, town: 'Dion', sellerKind: 'bot', recordId: 2, lineId: 2, sourceId: 5 }), // landed 100
        base({ price: 120, town: 'Giran', playerPriority: true, recordId: 1 }),
        base({ price: 10, town: 'Nowhere', playerPriority: true, recordId: 1 })
    ];
    for (const a of deck) {
        assert.strictEqual(OfferOrder.compareOffers(a, a, trip), 0, 'compareOffers is reflexive');
        for (const b of deck) {
            const ab = OfferOrder.compareOffers(a, b, trip);
            const ba = OfferOrder.compareOffers(b, a, trip);
            assert.strictEqual(orderSign(ab) + orderSign(ba), 0, 'compareOffers is antisymmetric');
            for (const c of deck) {
                if (ab <= 0 && OfferOrder.compareOffers(b, c, trip) <= 0) {
                    assert(OfferOrder.compareOffers(a, c, trip) <= 0, 'compareOffers is transitive');
                }
            }
        }
    }
}

// 5. best
function testBest() {
    assert.strictEqual(OfferOrder.best([]), null);
    assert.strictEqual(OfferOrder.best([null, undefined]), null);

    // available === false is skipped; available === true and available === undefined are accepted.
    const unavailableCheapest = { price: 10, town: 'Giran', available: false, recordId: 1 };
    const availableTrue = { price: 100, town: 'Giran', available: true, recordId: 2 };
    const availableUndefined = { price: 90, town: 'Giran', recordId: 3 };
    assert.strictEqual(OfferOrder.best([null, unavailableCheapest, availableTrue, availableUndefined]), availableUndefined);
    assert.strictEqual(OfferOrder.best([unavailableCheapest]), null);

    // Exact budget boundary: price === budget included, price === budget + 1 excluded.
    const exactBudget = { price: 100, town: 'Giran', available: true, recordId: 1 };
    const overByOne = { price: 101, town: 'Giran', available: true, recordId: 2 };
    assert.strictEqual(OfferOrder.best([overByOne, exactBudget], { budget: 100 }), exactBudget);
    assert.strictEqual(OfferOrder.best([overByOne], { budget: 100 }), null);
    assert.strictEqual(OfferOrder.best([{ price: '100', town: 'Giran' }], { budget: 100 })?.price, '100');
    assert.strictEqual(OfferOrder.best([{ price: '101', town: 'Giran' }], { budget: 100 }), null);

    // Zero price at zero budget is included.
    const freeOffer = { price: 0, town: 'Giran', recordId: 1 };
    assert.strictEqual(OfferOrder.best([freeOffer], { budget: 0 }), freeOffer);

    // Non-numeric / NaN / undefined prices are rejected even with default Infinity budget.
    const nanPrice = { price: NaN, town: 'Giran', recordId: 1 };
    const undefPrice = { town: 'Giran', recordId: 2 };
    const strPrice = { price: 'bad', town: 'Giran', recordId: 3 };
    assert.strictEqual(OfferOrder.best([nanPrice, undefPrice, strPrice]), null);
    assert.strictEqual(OfferOrder.best([nanPrice, undefPrice, exactBudget]), exactBudget);

    // Budget caps sticker offer.price while cost ranks eligible offers by landed price.
    const trip = (town) => ({ Giran: 50, Dion: 200 }[town] ?? Infinity);
    const giranEligible = { price: 100, town: 'Giran', recordId: 2 }; // price 100 <= 100, landed 150
    const dionEligible = { price: 90, town: 'Dion', recordId: 1 }; // price 90 <= 100, landed 290
    const giranOverBudget = { price: 101, town: 'Giran', recordId: 0 }; // price 101 > 100
    assert.strictEqual(
        OfferOrder.best([dionEligible, giranOverBudget, giranEligible], { budget: 100, cost: trip }),
        giranEligible
    );

    // Equal-ranked offers preserve the first encountered instance (< 0, not <= 0).
    const firstTie = { price: 100, town: 'Giran', sourceType: 'afk_bot_store', recordId: 5, lineId: 1, sourceId: 7, tag: 'first' };
    const secondTie = { price: 100, town: 'Giran', sourceType: 'afk_bot_store', recordId: 5, lineId: 1, sourceId: 7, tag: 'second' };
    assert.strictEqual(OfferOrder.best([firstTie, secondTie]), firstTie);
    assert.strictEqual(OfferOrder.best([secondTie, firstTie]), secondTie);

    // Permutation invariance across all 24 permutations of 4 competing offers plus decoys.
    const winner = { price: 100, town: 'Giran', sellerKind: 'player', recordId: 10, lineId: 1, sourceId: 1 }; // landed 150, player
    const runnerUpBot = { price: 100, town: 'Giran', sellerKind: 'bot', recordId: 1, lineId: 1, sourceId: 1 }; // landed 150, bot
    const runnerUpNpc = { price: 100, town: 'Giran', sourceType: 'npc', recordId: 1, lineId: 1, sourceId: 1 }; // landed 150, npc
    const dearerTrip = { price: 95, town: 'Dion', sellerKind: 'player', recordId: 1, lineId: 1, sourceId: 1 }; // landed 295
    const decoys = [
        null,
        { price: 1, town: 'Giran', available: false, sellerKind: 'player' },
        { price: 105, town: 'Giran', sellerKind: 'player' }
    ];
    for (const perm of permutations([winner, runnerUpBot, runnerUpNpc, dearerTrip])) {
        assert.strictEqual(OfferOrder.best([...decoys, ...perm], { budget: 100, cost: trip }), winner);
        assert.strictEqual(OfferOrder.best([...perm, ...decoys], { budget: 100, cost: trip }), winner);
    }

    // Reversed and rotated inputs across a larger deck produce the exact same winner.
    const larger = [
        { price: 200, town: 'Giran', sourceType: 'npc', recordId: 1 },
        { price: 150, town: 'Giran', sourceType: 'npc', recordId: 2 },
        { price: 150, town: 'Giran', sourceType: 'afk_bot_store', recordId: 10 },
        { price: 150, town: 'Giran', sourceType: 'afk_bot_store', recordId: 2, lineId: 10 },
        { price: 150, town: 'Giran', sourceType: 'afk_bot_store', recordId: 2, lineId: 2, sourceId: 10 },
        { price: 150, town: 'Giran', sourceType: 'afk_bot_store', recordId: 2, lineId: 2, sourceId: 2 },
        { price: 150, town: 'Giran', sourceType: 'afk_bot_store', playerPriority: true, recordId: 50 }
    ];
    const expectedBest = larger[larger.length - 1];
    assert.strictEqual(OfferOrder.best(larger), expectedBest);
    assert.strictEqual(OfferOrder.best(larger.slice().reverse()), expectedBest);
    for (let shift = 1; shift < larger.length; shift++) {
        const rotated = larger.slice(shift).concat(larger.slice(0, shift));
        assert.strictEqual(OfferOrder.best(rotated), expectedBest);
    }
}

// 6. compareSupplyOffers
function testCompareSupplyOffers() {
    const nearGiran = { locX: 83000, locY: 147000 };
    const midpoint = { locX: (GIRAN.locX + DION.locX) / 2, locY: (GIRAN.locY + DION.locY) / 2 };

    // Cheaper price always wins, even if configured_store vs npc.
    const cheapStore = { price: 90, sourceType: 'configured_store', town: 'Dion', sourceId: 99 };
    const dearNpc = { price: 100, sourceType: 'npc', town: 'Giran', sourceId: 1 };
    assertAntisymmetric(OfferOrder.compareSupplyOffers, cheapStore, dearNpc, nearGiran, -1,
        'cheaper configured_store beats dearer NPC');

    // Numeric string prices compare numerically ('90' < '100', not lexicographical).
    assertAntisymmetric(OfferOrder.compareSupplyOffers,
        { price: '90', sourceType: 'configured_store', town: 'Giran' },
        { price: '100', sourceType: 'npc', town: 'Giran' },
        nearGiran, -1, 'numeric string price "90" < "100"');

    // Equal price: NPC beats configured_store and all other sources, even when non-NPC is nearer.
    const farNpc = { price: 100, sourceType: 'npc', town: 'Dion', sourceId: 99 };
    const nonNpcs = [
        { price: 100, sourceType: 'configured_store', town: 'Giran', sourceId: 1 },
        { price: 100, sourceType: 'afk_bot_store', town: 'Giran', sourceId: 1 },
        { price: 100, sourceType: 'private_store', town: 'Giran', sourceId: 1 },
        { price: 100, sourceType: 'afk_player_store', sellerKind: 'player', playerPriority: true, town: 'Giran', sourceId: 1 },
        { price: 100, sourceType: '', town: 'Giran', sourceId: 1 }
    ];
    for (const nonNpc of nonNpcs) {
        assertAntisymmetric(OfferOrder.compareSupplyOffers, farNpc, nonNpc, nearGiran, -1,
            `equal-price NPC beats ${nonNpc.sourceType || 'empty'} supply source`);
    }

    // Equal price & both NPC: nearest town wins.
    const giranNpc = { price: 100, sourceType: 'npc', town: 'Giran', sourceId: 99 };
    const dionNpc = { price: 100, sourceType: 'npc', town: 'Dion', sourceId: 1 };
    assertAntisymmetric(OfferOrder.compareSupplyOffers, giranNpc, dionNpc, nearGiran, -1,
        'equal-price NPCs resolve to nearest town');

    // Equal price & both non-NPC (configured_store vs afk_bot_store): tie on source, nearest town wins.
    const giranStore = { price: 100, sourceType: 'configured_store', town: 'Giran', sourceId: 99 };
    const dionBot = { price: 100, sourceType: 'afk_bot_store', town: 'Dion', sourceId: 1 };
    assertAntisymmetric(OfferOrder.compareSupplyOffers, giranStore, dionBot, nearGiran, -1,
        'equal-price non-NPC sources resolve to nearest town');

    // Equal price, same NPC-ness, equal distance (same town, midpoint, or unknown origin) returns 0.
    assert.strictEqual(OfferOrder.compareSupplyOffers(giranNpc, { ...giranNpc, sourceId: 1 }, nearGiran), 0);
    assert.strictEqual(OfferOrder.compareSupplyOffers(giranNpc, dionNpc, midpoint), 0);
    assert.strictEqual(OfferOrder.compareSupplyOffers(giranNpc, dionNpc, { locX: 0, locY: 0 }), 0);
    assert.strictEqual(OfferOrder.compareSupplyOffers(giranStore, dionBot, null), 0);

    // Reflexivity and antisymmetry across a full supply offer deck.
    const supplyDeck = [
        { price: 85, sourceType: 'configured_store', town: 'Dion' },
        { price: 100, sourceType: 'npc', town: 'Giran' },
        { price: 100, sourceType: 'npc', town: 'Dion' },
        { price: 100, sourceType: 'npc', town: 'Nowhere' },
        { price: 100, sourceType: 'configured_store', town: 'Giran' },
        { price: 100, sourceType: 'afk_bot_store', town: 'Dion' },
        { price: 120, sourceType: 'npc', town: 'Giran' }
    ];
    for (const a of supplyDeck) {
        assert.strictEqual(OfferOrder.compareSupplyOffers(a, a, nearGiran), 0);
        for (const b of supplyDeck) {
            const ab = OfferOrder.compareSupplyOffers(a, b, nearGiran);
            const ba = OfferOrder.compareSupplyOffers(b, a, nearGiran);
            assert.strictEqual(orderSign(ab) + orderSign(ba), 0);
        }
    }
}

// 7. tripCost & purchaseTrip
function testTrips() {
    // Non-object / falsy states return null from tripCost and 0-cost fallback from purchaseTrip.
    for (const invalidState of [null, undefined, 0, '', false, 'Giran', 42, true]) {
        assert.strictEqual(OfferOrder.tripCost(invalidState), null,
            `tripCost(${JSON.stringify(invalidState)}) must return null`);
        const fallback = OfferOrder.purchaseTrip(invalidState, () => null);
        assert.strictEqual(fallback('Giran'), 0,
            `purchaseTrip(${JSON.stringify(invalidState)}) must return 0 when trip is null`);
    }

    const spotNearDion = { locX: 20000, locY: 140000, locZ: -3000 };
    const makeBot = (extra = {}) => ({
        characterId: 990801,
        level: 20,
        adena: 200000,
        activity: 'hunting',
        currentRegion: 'Dion',
        loc: { ...spotNearDion },
        inventory: { 736: { selfId: 736, amount: 5 } },
        stats: { classId: 0 },
        ...extra
    });

    // Real tripCost computes finite positive cost to reachable towns and Infinity for unknown towns.
    const hunter = makeBot();
    const cost = OfferOrder.tripCost(hunter);
    assert.strictEqual(typeof cost, 'function');
    const toGiran = cost('Giran');
    const toDion = cost('Dion');
    assert(Number.isFinite(toGiran) && toGiran > 0, `expected positive Giran trip cost, got ${toGiran}`);
    assert(Number.isFinite(toDion) && toDion > 0, `expected positive Dion trip cost, got ${toDion}`);
    assert.strictEqual(cost('Nowhere'), Infinity);

    // Unknown (0, 0) location yields Infinity for every town.
    assert.strictEqual(OfferOrder.tripCost(makeBot({ loc: { locX: 0, locY: 0, locZ: 0 } }))('Giran'), Infinity);

    // Explicit origin overrides state.loc.
    const dwarvenBot = makeBot({
        loc: { locX: DWARVEN.locX, locY: DWARVEN.locY, locZ: DWARVEN.locZ },
        currentRegion: 'Dwarven Village'
    });
    const gludioCenter = { locX: GLUDIO.locX, locY: GLUDIO.locY, locZ: GLUDIO.locZ };
    const fromDwarven = OfferOrder.tripCost(dwarvenBot);
    const fromGludio = OfferOrder.tripCost(dwarvenBot, { origin: gludioCenter });
    assert(fromGludio('Gludio') < fromGludio('Dwarven Village'),
        'explicit Gludio origin makes Gludio cheaper than Dwarven Village');
    assert(fromGludio('Gludio') < fromDwarven('Gludio'),
        'explicit Gludio origin lowers Gludio trip cost relative to Dwarven Village loc');

    // Explicit timestamp is forwarded to BotHuntEfficiency.hourValue.
    const baseTime = 1_700_000_000_000;
    const sampleState = makeBot();
    const sig = BotHuntEfficiency.signature(sampleState);
    sampleState.stats.huntEfficiency = [{
        spotId: 'synthetic_spot',
        signature: sig,
        at: baseTime,
        samples: 5,
        exp: 1000,
        cycleMs: 3_600_000,
        adena: 5_000_000,
        loot: 0,
        costs: 0,
        kills: 50
    }];
    const freshCost = OfferOrder.tripCost(sampleState, { timestamp: baseTime + 1000 })('Giran');
    const expiredCost = OfferOrder.tripCost(sampleState, { timestamp: baseTime + BotHuntEfficiency.MAX_AGE_MS + 1000 })('Giran');
    assert(freshCost > expiredCost, `fresh high-income sample (${freshCost}) must exceed expired (${expiredCost})`);

    // purchaseTrip: shopping in currentRegion costs 0, other towns incur real trip cost.
    const shoppingInGiran = makeBot({
        activity: 'shopping',
        currentRegion: 'Giran',
        loc: { locX: GIRAN.locX, locY: GIRAN.locY, locZ: GIRAN.locZ }
    });
    const shopTrip = OfferOrder.purchaseTrip(shoppingInGiran, () => null);
    assert.strictEqual(shopTrip('Giran'), 0, 'shopping in Giran has 0 trip cost to Giran');
    assert(Number.isFinite(shopTrip('Dion')) && shopTrip('Dion') > 0, 'shopping in Giran pays real trip cost to Dion');
    assert.strictEqual(shopTrip('Dion'), OfferOrder.tripCost(shoppingInGiran)('Dion'));

    // Karma bot shopping in Giran proves purchaseTrip's own `town === here ? 0` short-circuit
    // (EconomicTrip closes Giran to karma and returns Infinity, while purchaseTrip returns 0 for here).
    const karmaShoppingInGiran = makeBot({
        activity: 'shopping',
        currentRegion: 'Giran',
        loc: { locX: GIRAN.locX, locY: GIRAN.locY, locZ: GIRAN.locZ },
        stats: { classId: 0, karma: 720 }
    });
    assert.strictEqual(OfferOrder.tripCost(karmaShoppingInGiran)('Giran'), Infinity,
        'EconomicTrip closes Giran to a karma bot');
    const karmaShopTrip = OfferOrder.purchaseTrip(karmaShoppingInGiran, () => null);
    assert.strictEqual(karmaShopTrip('Giran'), 0, 'purchaseTrip returns 0 for currentRegion even when karma closes other towns');
    assert.strictEqual(karmaShopTrip('Dion'), Infinity, 'karma bot cannot travel to Dion');
    const floranCost = karmaShopTrip('Floran Village');
    assert(Number.isFinite(floranCost) && floranCost > 0, `karma bot can reach Floran Village (${floranCost})`);

    // Non-shopping activities (including empty activity string) must NOT zero out currentRegion.
    for (const activity of ['hunting', '']) {
        const notShopping = makeBot({ activity, currentRegion: 'Giran', loc: { ...spotNearDion } });
        const nonShopTrip = OfferOrder.purchaseTrip(notShopping, () => null);
        assert(Number.isFinite(nonShopTrip('Giran')) && nonShopTrip('Giran') > 0,
            `activity=${JSON.stringify(activity)} must still pay trip cost to currentRegion`);
    }

    // Shopping with empty currentRegion converts '' to null, so cost('') delegates to trip('') === Infinity.
    const shoppingEmptyRegion = makeBot({ activity: 'shopping', currentRegion: '' });
    assert.strictEqual(OfferOrder.purchaseTrip(shoppingEmptyRegion, () => null)(''), Infinity);

    // purchaseTrip wires farmingOrigin (via findSpot) and timestamp into tripCost.
    const spottedBot = makeBot({
        spotId: 'gludio_spot',
        loc: { locX: DWARVEN.locX, locY: DWARVEN.locY, locZ: DWARVEN.locZ },
        currentRegion: 'Dwarven Village'
    });
    const findSpot = (id) => (id === 'gludio_spot' ? { id, center: gludioCenter } : null);
    const spottedTrip = OfferOrder.purchaseTrip(spottedBot, findSpot);
    assert.strictEqual(spottedTrip('Gludio'), OfferOrder.tripCost(spottedBot, { origin: gludioCenter })('Gludio'));
    assert(spottedTrip('Gludio') < spottedTrip('Dwarven Village'),
        'purchaseTrip computes origin from farmingOrigin spot center');

    const freshPurchase = OfferOrder.purchaseTrip(sampleState, () => null, baseTime + 1000)('Giran');
    const expiredPurchase = OfferOrder.purchaseTrip(sampleState, () => null, baseTime + BotHuntEfficiency.MAX_AGE_MS + 1000)('Giran');
    assert(freshPurchase > expiredPurchase,
        `purchaseTrip forwards timestamp (${freshPurchase} > ${expiredPurchase})`);
}

testDistanceOrdering();
testFarmingOrigin();
testLandedPrice();
testCompareOffers();
testBest();
testCompareSupplyOffers();
testTrips();

console.log('OfferOrder unit tests passed');
