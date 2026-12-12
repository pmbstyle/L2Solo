'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const nodePath = require('node:path');

const isolated = require('./helpers/isolatedSocialDatabase')('test_raid_supply_policy', nodePath.resolve(__dirname, '..'));
require('./helpers/databaseIsolation');
require('../src/Global');
isolated.assertConfigured(options.default);
process.on('exit', () => fs.rmSync(isolated.directory, { recursive: true, force: true }));

const DataCache = invoke('GameServer/DataCache');
DataCache.init({ validate: false });

const { BoardIndex } = require('../src/GameServer/AfkTrade/BoardIndex');
const OfferQuery = require('../src/GameServer/Bot/Economy/OfferQuery');
const Supply = require('../src/GameServer/Bot/Population/RaidSupplyPolicy');
const { RaidSupplyPreparation } = require('../src/GameServer/Bot/Population/RaidSupplyPreparation');
const ClanSupply = require('../src/GameServer/Clan/ClanRaidSupply');

function testTopPrice() {
    assert.strictEqual(OfferQuery.topPrice(null), 0);
    assert.strictEqual(OfferQuery.topPrice(undefined), 0);
    assert.strictEqual(OfferQuery.topPrice({}), 0);

    // Normal NPC and line combinations.
    assert.strictEqual(OfferQuery.topPrice({ npc: 2, npcPrice: 30, lines: [{ price: 10 }, { price: 20 }] }), 30);
    assert.strictEqual(OfferQuery.topPrice({ npc: 0, npcPrice: 30, lines: [{ price: 10 }, { price: 20 }] }), 20);
    assert.strictEqual(OfferQuery.topPrice({ npc: 2, npcPrice: 12, lines: [{ price: 10 }, { price: 25 }] }), 25);
    assert.strictEqual(OfferQuery.topPrice({ lines: [{ price: '22' }] }), 22);

    // Non-finite, negative, and malformed entries are ignored rather than poisoning the cap.
    assert.strictEqual(OfferQuery.topPrice({ npc: 2, npcPrice: -10, lines: [] }), 0);
    assert.strictEqual(OfferQuery.topPrice({ npc: 2, npcPrice: NaN, lines: [{ price: 15 }] }), 15);
    assert.strictEqual(OfferQuery.topPrice({ npc: 2, npcPrice: Infinity, lines: [{ price: 15 }] }), 15);
    assert.strictEqual(OfferQuery.topPrice({ npc: 2, npcPrice: -Infinity, lines: [{ price: 15 }] }), 15);
    assert.strictEqual(OfferQuery.topPrice({ npc: NaN, npcPrice: 30, lines: [] }), 0);
    assert.strictEqual(OfferQuery.topPrice({ npc: -2, npcPrice: 30, lines: [] }), 0);
    assert.strictEqual(OfferQuery.topPrice({
        lines: [{ price: NaN }, { price: Infinity }, { price: -Infinity }, { price: -5 }, null, undefined, {}, { price: 15 }]
    }), 15);
    assert.strictEqual(OfferQuery.topPrice({ lines: [{ price: NaN }, { price: Infinity }] }), 0);
}

function testQuoteBudgetNormalAndOmittedTrip() {
    // Regression for omitted trip/landed and null/undefined purchase (NaN hazard).
    assert.deepStrictEqual(
        Supply.quoteBudget({ cost: 1000, npcPrice: 10, lines: [] }, 50),
        { priceCap: 10, cashNeeded: 1000 }
    );
    assert.deepStrictEqual(Supply.quoteBudget(null, 50), { priceCap: 0, cashNeeded: 0 });
    assert.deepStrictEqual(Supply.quoteBudget(undefined, 50), { priceCap: 0, cashNeeded: 0 });
    assert.deepStrictEqual(Supply.quoteBudget({}, 50), { priceCap: 0, cashNeeded: 0 });

    // Normal full quote: cheap public lines backed by dearer NPC reserve + explicit/embedded trip.
    assert.deepStrictEqual(
        Supply.quoteBudget({ cost: 200, landed: 225, trip: 25, npcPrice: 10, npc: 0, lines: [{ price: 4 }] }, 50),
        { priceCap: 10, cashNeeded: 525 }
    );

    // Mixed public lines without NPC reserve: priceCap tracks dearest line, cashNeeded is cost + trip.
    assert.deepStrictEqual(
        Supply.quoteBudget({ cost: 500, landed: 530, trip: 30, npcPrice: 0, npc: 0, lines: [{ price: 5 }, { price: 15 }] }, 50),
        { priceCap: 15, cashNeeded: 530 }
    );

    // Omitted trip derives from landed - cost (sourcePlan quotes omit trip).
    assert.deepStrictEqual(
        Supply.quoteBudget({ cost: 1000, landed: 1040, npcPrice: 10, lines: [{ price: 12 }] }, 50),
        { priceCap: 12, cashNeeded: 1040 }
    );

    // Omitted trip with landed < cost clamps derived trip to 0.
    assert.deepStrictEqual(
        Supply.quoteBudget({ cost: 1000, landed: 950, npcPrice: 10, lines: [] }, 50),
        { priceCap: 10, cashNeeded: 1000 }
    );

    // Omitted trip and omitted cost (only landed present) does not produce NaN.
    assert.deepStrictEqual(
        Supply.quoteBudget({ landed: 1050, npcPrice: 10, lines: [] }, 50),
        { priceCap: 10, cashNeeded: 500 }
    );

    // Explicit trip argument overrides purchase.trip and landed - cost (including 0 and null).
    const full = { cost: 1000, landed: 1050, trip: 50, npcPrice: 10, lines: [] };
    assert.deepStrictEqual(Supply.quoteBudget(full, 50, 0), { priceCap: 10, cashNeeded: 1000 });
    assert.deepStrictEqual(Supply.quoteBudget(full, 50, 75), { priceCap: 10, cashNeeded: 1075 });
    assert.deepStrictEqual(Supply.quoteBudget(full, 50, null), { priceCap: 10, cashNeeded: 1000 });

    // Negative trip clamps to 0.
    assert.deepStrictEqual(Supply.quoteBudget({ cost: 1000, trip: -40, npcPrice: 10, lines: [] }, 50), { priceCap: 10, cashNeeded: 1000 });
    assert.deepStrictEqual(Supply.quoteBudget(full, 50, -40), { priceCap: 10, cashNeeded: 1000 });

    // Numeric strings coerce cleanly.
    assert.deepStrictEqual(
        Supply.quoteBudget({ cost: '1000', landed: '1025', npcPrice: '10', lines: [{ price: '12' }] }, '50'),
        { priceCap: 12, cashNeeded: 1025 }
    );
}

function testQuoteBudgetNonFiniteAndNegativeHazards() {
    const base = { cost: 1000, npcPrice: 10, trip: 20, lines: [{ price: 10 }] };

    // Non-finite trip: NaN, -Infinity, and non-numeric strings clamp to 0;
    // +Infinity preserves unreachable-town semantics (cashNeeded: Infinity) so callers reject it.
    assert.deepStrictEqual(Supply.quoteBudget(base, 50, NaN), { priceCap: 10, cashNeeded: 1000 });
    assert.deepStrictEqual(Supply.quoteBudget(base, 50, -Infinity), { priceCap: 10, cashNeeded: 1000 });
    assert.deepStrictEqual(Supply.quoteBudget(base, 50, 'bad'), { priceCap: 10, cashNeeded: 1000 });
    assert.deepStrictEqual(Supply.quoteBudget({ ...base, trip: NaN }, 50), { priceCap: 10, cashNeeded: 1000 });
    assert.deepStrictEqual(Supply.quoteBudget({ ...base, trip: -Infinity }, 50), { priceCap: 10, cashNeeded: 1000 });

    assert.deepStrictEqual(Supply.quoteBudget(base, 50, Infinity), { priceCap: 10, cashNeeded: Infinity });
    assert.deepStrictEqual(Supply.quoteBudget({ ...base, trip: Infinity }, 50), { priceCap: 10, cashNeeded: Infinity });
    assert.deepStrictEqual(
        Supply.quoteBudget({ cost: 1000, landed: Infinity, npcPrice: 10, lines: [{ price: 10 }] }, 50),
        { priceCap: 10, cashNeeded: Infinity }
    );
    assert.deepStrictEqual(
        Supply.quoteBudget({ cost: 1000, trip: NaN, landed: Infinity, npcPrice: 10, lines: [{ price: 10 }] }, 50),
        { priceCap: 10, cashNeeded: Infinity }
    );
    assert.deepStrictEqual(
        Supply.quoteBudget({ cost: 1000, trip: NaN, landed: 1040, npcPrice: 10, lines: [{ price: 10 }] }, 50),
        { priceCap: 10, cashNeeded: 1040 }
    );
    assert.deepStrictEqual(
        Supply.quoteBudget({ cost: 1000, trip: '   ', landed: Infinity, npcPrice: 10, lines: [{ price: 10 }] }, 50),
        { priceCap: 10, cashNeeded: Infinity }
    );
    assert.deepStrictEqual(
        Supply.quoteBudget({ landed: Infinity, npcPrice: 10, lines: [] }, 50),
        { priceCap: 10, cashNeeded: Infinity }
    );

    // Non-finite / negative cost.
    assert.deepStrictEqual(Supply.quoteBudget({ cost: NaN, npcPrice: 10, trip: 20, lines: [] }, 50), { priceCap: 10, cashNeeded: 520 });
    assert.deepStrictEqual(Supply.quoteBudget({ cost: -500, npcPrice: 10, trip: 0, lines: [] }, -10), { priceCap: 10, cashNeeded: 0 });
    assert.deepStrictEqual(Supply.quoteBudget({ cost: -Infinity, npcPrice: 0, trip: 0, lines: [] }, 0), { priceCap: 0, cashNeeded: 0 });
    assert.deepStrictEqual(Supply.quoteBudget({ cost: -100, landed: 120, npcPrice: 0, lines: [] }, 0), { priceCap: 0, cashNeeded: 120 });
    assert.deepStrictEqual(
        Supply.quoteBudget({ cost: Infinity, npcPrice: 10, trip: 0, lines: [{ price: 10 }] }, 50),
        { priceCap: 10, cashNeeded: Infinity }
    );
    assert.deepStrictEqual(
        Supply.quoteBudget({ cost: Infinity, landed: Infinity, npcPrice: 10, lines: [{ price: 10 }] }, 50),
        { priceCap: 10, cashNeeded: Infinity }
    );

    // Non-finite / negative npcPrice (including 0 * Infinity hazard).
    assert.deepStrictEqual(Supply.quoteBudget({ cost: 1000, npcPrice: Infinity, trip: 20, lines: [{ price: 12 }] }, 50), { priceCap: 12, cashNeeded: 1020 });
    assert.deepStrictEqual(Supply.quoteBudget({ cost: 1000, npcPrice: Infinity, trip: 20, lines: [] }, 0), { priceCap: 0, cashNeeded: 1020 });
    assert.deepStrictEqual(Supply.quoteBudget({ cost: 1000, npcPrice: -Infinity, trip: 20, lines: [] }, 50), { priceCap: 0, cashNeeded: 1020 });
    assert.deepStrictEqual(Supply.quoteBudget({ cost: 1000, npcPrice: NaN, trip: 20, lines: [] }, 50), { priceCap: 0, cashNeeded: 1020 });
    assert.deepStrictEqual(Supply.quoteBudget({ cost: 1000, npcPrice: -15, trip: 20, lines: [] }, 50), { priceCap: 0, cashNeeded: 1020 });

    // Non-finite / negative amount (including Infinity * 0 hazard).
    assert.deepStrictEqual(Supply.quoteBudget(base, NaN), { priceCap: 10, cashNeeded: 1020 });
    assert.deepStrictEqual(Supply.quoteBudget(base, undefined), { priceCap: 10, cashNeeded: 1020 });
    assert.deepStrictEqual(Supply.quoteBudget(base, -50), { priceCap: 10, cashNeeded: 1020 });
    assert.deepStrictEqual(Supply.quoteBudget(base, -Infinity), { priceCap: 10, cashNeeded: 1020 });
    assert.deepStrictEqual(Supply.quoteBudget(base, Infinity), { priceCap: 10, cashNeeded: Infinity });
    assert.deepStrictEqual(Supply.quoteBudget({ cost: 1000, npcPrice: 0, trip: 20, lines: [{ price: 10 }] }, Infinity), { priceCap: 10, cashNeeded: 1020 });

    // Non-finite line prices cannot poison priceCap.
    assert.deepStrictEqual(
        Supply.quoteBudget({ cost: 100, npcPrice: 10, trip: 5, lines: [{ price: NaN }, { price: Infinity }, { price: -5 }, { price: 18 }] }, 5),
        { priceCap: 18, cashNeeded: 105 }
    );

    // Exhaustive adversarial matrix: priceCap is always finite >= 0; cashNeeded is never NaN and always >= 0.
    const edgeValues = [undefined, null, 0, -1, 10, NaN, Infinity, -Infinity, 'bad'];
    for (const cost of edgeValues) {
        for (const npcPrice of edgeValues) {
            for (const trip of edgeValues) {
                for (const amount of edgeValues) {
                    const result = Supply.quoteBudget({ cost, npcPrice, trip, lines: [{ price: npcPrice }] }, amount);
                    assert(Number.isFinite(result.priceCap) && result.priceCap >= 0,
                        `invalid priceCap ${result.priceCap} for cost=${cost} npcPrice=${npcPrice} trip=${trip} amount=${amount}`);
                    assert(!Number.isNaN(result.cashNeeded) && result.cashNeeded >= 0,
                        `invalid cashNeeded ${result.cashNeeded} for cost=${cost} npcPrice=${npcPrice} trip=${trip} amount=${amount}`);
                }
            }
        }
    }
}

function testClanSupplyReserveEdgeCases() {
    const state = {
        characterId: 7001,
        adena: 5000,
        inventory: {},
        stats: { money: [5000, 0, 0, 0] }
    };
    const objective = {
        clanId: 42,
        clanGoalKey: 'raid:test',
        fullRoster: { generation: 'gen-1', memberIds: [7001] }
    };
    const target = { id: 7001, selfId: 1835, target: 100 };

    // Quote omitting trip & landed now reserves cleanly instead of producing cashNeeded: NaN.
    const partialMarket = {
        planPurchase: () => ({
            units: 100,
            cost: 1000,
            npcPrice: 10,
            town: 'Dion',
            lines: [{ count: 100, price: 10, line: { recordId: 1, lineId: 1 } }]
        })
    };
    const ok = ClanSupply.reserve(state, objective, target, partialMarket, new Map(), 10000);
    assert.strictEqual(ok.ok, true);
    assert.strictEqual(ok.marker.supply.priceCap, 10);
    assert.strictEqual(ok.marker.supply.cashNeeded, 1000);

    // Unreachable trip (Infinity) and infinite cost fail closed.
    for (const badQuote of [
        { units: 100, cost: 1000, trip: Infinity, npcPrice: 10, town: 'Dion', lines: [{ count: 100, price: 10, line: { recordId: 1, lineId: 1 } }] },
        { units: 100, cost: Infinity, trip: 0, npcPrice: 0, town: 'Dion', lines: [{ count: 100, price: 10, line: { recordId: 1, lineId: 1 } }] }
    ]) {
        const rejected = ClanSupply.reserve(state, objective, target, { planPurchase: () => badQuote }, new Map(), 10000);
        assert.strictEqual(rejected.ok, false);
        assert.strictEqual(rejected.code, 'raid_consumables_funds');
    }
}

function testExpiryAndPurchaseBudgetHazards() {
    const now = 50_000;
    const baseState = {
        characterId: 8001,
        adena: 5000,
        activity: 'hunting',
        vitals: { hp: 500, maxHp: 500 },
        inventory: { 1835: { selfId: 1835, amount: 20 } },
        stats: {
            money: [5000, 0.001, 1000, 0],
            raidSupplyPreparation: {
                id: 'prep-1',
                owner: 'solo',
                expiresAt: now + 10_000,
                supply: { selfId: 1835, target: 100, priceCap: 15 }
            },
            siegeSupplyPreparation: {
                id: 'siege-1',
                expiresAt: now + 10_000
            }
        }
    };

    // Normal expiry checks and siege priority.
    assert.strictEqual(Supply.held(baseState, now)?.id, 'prep-1');
    assert.strictEqual(Supply.held(baseState, now + 10_000), null);
    assert.strictEqual(Supply.siege(baseState, now)?.id, 'siege-1');
    assert.strictEqual(Supply.siege(baseState, now + 10_000), null);
    assert.strictEqual(Supply.occupation(baseState, now)?.id, 'siege-1');
    assert.strictEqual(Supply.waitForSiegeSupplies(baseState, now)?.nextResolveAt, now + 10_000);

    // Numeric string expiresAt still activates and yields numeric nextResolveAt.
    const stringExpiryState = {
        ...baseState,
        stats: {
            ...baseState.stats,
            raidSupplyPreparation: { ...baseState.stats.raidSupplyPreparation, expiresAt: String(now + 10_000) },
            siegeSupplyPreparation: { id: 'siege-1', expiresAt: String(now + 10_000) }
        }
    };
    assert.strictEqual(Supply.held(stringExpiryState, now)?.id, 'prep-1');
    assert.strictEqual(Supply.waitForSiegeSupplies(stringExpiryState, now)?.nextResolveAt, now + 10_000);

    // Non-finite, empty, whitespace, boolean, or non-scalar expiresAt / now never activate markers.
    for (const badExpiry of [undefined, null, '', '   ', true, false, [], NaN, Infinity, -Infinity]) {
        const s = {
            ...baseState,
            stats: {
                ...baseState.stats,
                raidSupplyPreparation: { ...baseState.stats.raidSupplyPreparation, expiresAt: badExpiry },
                siegeSupplyPreparation: { id: 'siege-1', expiresAt: badExpiry }
            }
        };
        assert.strictEqual(Supply.held(s, now), null, `held must reject expiresAt=${String(badExpiry)}`);
        assert.strictEqual(Supply.siege(s, now), null, `siege must reject expiresAt=${String(badExpiry)}`);
        assert.strictEqual(Supply.waitForSiegeSupplies(s, now), null, `waitForSiegeSupplies must reject expiresAt=${String(badExpiry)}`);
        assert.strictEqual(Supply.held(s, -5), null, `held must reject expiresAt=${String(badExpiry)} even for negative now`);
        assert.strictEqual(Supply.siege(s, -5), null, `siege must reject expiresAt=${String(badExpiry)} even for negative now`);
    }
    for (const badNow of [NaN, Infinity, -Infinity, null, false, true, '', '   ', String(now)]) {
        assert.strictEqual(Supply.held(baseState, badNow), null);
        assert.strictEqual(Supply.siege(baseState, badNow), null);
    }

    // waitForSiegeSupplies rejects invalid hp and busy activities.
    assert.strictEqual(Supply.waitForSiegeSupplies({ ...baseState, vitals: { hp: NaN } }, now), null);
    assert.strictEqual(Supply.waitForSiegeSupplies({ ...baseState, vitals: { hp: 0 } }, now), null);
    assert.strictEqual(Supply.waitForSiegeSupplies({ ...baseState, activity: 'traveling' }, now), null);
    assert.strictEqual(Supply.waitForSiegeSupplies({ ...baseState, activity: 'dead' }, now), null);

    // Normal purchaseBudget: min(5000 - 1000, (100 - 20) * 15) = 1200.
    const terms = { itemId: 1835, raidPreparationId: 'prep-1' };
    assert.strictEqual(Supply.purchaseBudget(baseState, {}, now), null);
    assert.strictEqual(Supply.purchaseBudget(null, terms, now), 0);
    assert.strictEqual(Supply.purchaseBudget(baseState, terms, now), 1200);

    // Non-finite / negative supply.target and supply.priceCap never produce NaN or unbounded budgets.
    for (const badTarget of [undefined, NaN, -10, Infinity, -Infinity]) {
        const s = {
            ...baseState,
            stats: {
                ...baseState.stats,
                raidSupplyPreparation: {
                    ...baseState.stats.raidSupplyPreparation,
                    supply: { selfId: 1835, target: badTarget, priceCap: 15 }
                }
            }
        };
        assert.strictEqual(Supply.purchaseBudget(s, terms, now), 0, `bad target=${badTarget} must yield 0`);
    }
    for (const badCap of [undefined, NaN, -10, Infinity, -Infinity]) {
        for (const heldAmount of [20, 100]) {
            const s = {
                ...baseState,
                inventory: { 1835: { selfId: 1835, amount: heldAmount } },
                stats: {
                    ...baseState.stats,
                    raidSupplyPreparation: {
                        ...baseState.stats.raidSupplyPreparation,
                        supply: { selfId: 1835, target: 100, priceCap: badCap }
                    }
                }
            };
            assert.strictEqual(Supply.purchaseBudget(s, terms, now), 0, `bad priceCap=${badCap} held=${heldAmount} must yield 0`);
        }
    }

    // Corrupted inventory amount cannot produce NaN or over-authorize beyond target.
    assert.strictEqual(
        Supply.purchaseBudget({ ...baseState, inventory: { 1835: { selfId: 1835, amount: 'bad' } } }, terms, now),
        1500
    );
    assert.strictEqual(
        Supply.purchaseBudget({ ...baseState, inventory: { 1835: { selfId: 1835, amount: -50 } } }, terms, now),
        1500
    );
    assert.strictEqual(
        Supply.purchaseBudget({ ...baseState, inventory: { 1835: { selfId: 1835, amount: Infinity } } }, terms, now),
        0
    );
}

function testQuoteAndSupplies() {
    const board = new BoardIndex();
    board.put({
        id: 1,
        ownerId: 9001,
        storeType: 1,
        kind: 'shop',
        town: 'Dion',
        revision: 1,
        lines: [{ lineId: 1, selfId: 1835, count: 60, price: 8 }]
    });
    const sources = {
        board,
        npcOffersFor: (id) => (id === 1835 ? [{ town: 'Dion', price: 12 }] : []),
        tripFrom: () => (town) => (town === 'Dion' ? 25 : Infinity)
    };
    const buyer = {
        characterId: 8101,
        level: 20,
        classId: 0,
        adena: 20_000,
        inventory: {},
        stats: { classId: 0, money: [20_000, 0, 0, 0] }
    };
    const peer = { ...buyer, characterId: 8102 };

    // quote handles NaN money without propagating NaN and prices normal quotes accurately.
    assert.strictEqual(Supply.quote(buyer, 1835, 100, { money: NaN, sources }), null);
    const quoted = Supply.quote(buyer, 1835, 100, { money: 20_000, sources });
    assert(quoted);
    assert.strictEqual(quoted.units, 100);
    assert.strictEqual(quoted.cost, 60 * 8 + 40 * 12);
    assert.strictEqual(quoted.trip, 25);
    assert.strictEqual(quoted.landed, quoted.cost + 25);
    assert.deepStrictEqual(Supply.quoteBudget(quoted, 100), { priceCap: 12, cashNeeded: 100 * 12 + 25 });

    // supplies handles valid plans, NaN inputs, fail-closed required=Infinity, and overflowing landed=Infinity.
    const third = { ...buyer, characterId: 8103 };
    Supply.useMarket(() => sources);
    try {
        const rows = Supply.supplies([buyer, peer, third], [
            { id: 8101, selfId: 1835, required: 100, stock: 0 },
            { id: 8102, selfId: 1835, required: NaN, stock: NaN },
            { id: 8103, selfId: 1835, required: Infinity, stock: 25 }
        ], 50_000);
        assert.strictEqual(rows.length, 3);
        assert.strictEqual(rows[0].missing, 100);
        assert.strictEqual(rows[0].available, 100);
        assert.strictEqual(rows[0].price, 12);
        assert.strictEqual(rows[0].cost, 60 * 8 + 40 * 12 + 25);
        assert.strictEqual(rows[0].reserveCost, 100 * 12 + 25);
        assert.strictEqual(rows[1].target, 0);
        assert.strictEqual(rows[1].missing, 0);
        assert.strictEqual(rows[1].cost, 0);
        assert.strictEqual(rows[1].reserveCost, 0);
        assert.strictEqual(rows[2].target, Infinity);
        assert.strictEqual(rows[2].missing, Infinity);
        assert.strictEqual(rows[2].available, 0);
        assert.strictEqual(rows[2].cost, 0);
        assert.strictEqual(rows[2].reserveCost, 0);

        const overflowBoard = new BoardIndex();
        overflowBoard.put({
            id: 2,
            ownerId: 9002,
            storeType: 1,
            kind: 'shop',
            town: 'Dion',
            revision: 1,
            lines: [{ lineId: 2, selfId: 1835, count: 10, price: 1e308 }]
        });
        Supply.useMarket(() => ({
            board: overflowBoard,
            npcOffersFor: () => [],
            tripFrom: () => () => 0
        }));
        const overflowRows = Supply.supplies([buyer], [{ id: 8101, selfId: 1835, required: 10, stock: 0 }], 50_000);
        assert.strictEqual(overflowRows[0].available, 10);
        assert.strictEqual(overflowRows[0].cost, Infinity);
        assert.strictEqual(overflowRows[0].reserveCost, Infinity);
    } finally {
        Supply.useMarket(null);
    }
}

async function testRaidSupplyPreparationUnreachableTrip() {
    const member = {
        characterId: 7101,
        adena: 50_000,
        inventory: {},
        stats: { money: [50_000, 0, 0, 0] }
    };
    const prep = new RaidSupplyPreparation({
        coordinator: {
            fenceBot: async () => {
                throw new Error('unreachable town quote must be rejected before fencing');
            }
        },
        market: {
            planPurchase: () => ({
                units: 50,
                cost: 500,
                npcPrice: 10,
                town: 'Dion',
                lines: [{ count: 50, price: 10, line: { recordId: 1, lineId: 1, count: 50 } }]
            }),
            tripFrom: () => () => Infinity
        }
    });
    const result = await prep.reserve([member], {
        expiresAt: 100_000,
        assessment: { supplies: [{ id: 7101, selfId: 1835, target: 50, missing: 50 }] }
    }, 50_000);
    assert.strictEqual(result, null, 'unreachable town (trip=Infinity) must fail closed in RaidSupplyPreparation.reserve');
}

async function main() {
    testTopPrice();
    testQuoteBudgetNormalAndOmittedTrip();
    testQuoteBudgetNonFiniteAndNegativeHazards();
    testClanSupplyReserveEdgeCases();
    testExpiryAndPurchaseBudgetHazards();
    testQuoteAndSupplies();
    await testRaidSupplyPreparationUnreachableTrip();
    console.log('RaidSupplyPolicy unit tests passed');
}

main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
