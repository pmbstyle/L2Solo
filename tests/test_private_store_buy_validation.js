'use strict';

const assert = require('assert');
const fs = require('fs');
const path = require('path');
const isolated = require('./helpers/isolatedSocialDatabase')('private_store_buy_validation', path.resolve(__dirname, '..'));
require('./helpers/databaseIsolation');
require('../src/Global');
isolated.assertConfigured(options.default);

const Actor = invoke('GameServer/Actor/Actor');
const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
const DataCache = invoke('GameServer/DataCache');
const Database = invoke('Database');
const PrivateStoreBuy = invoke('GameServer/Network/Request/PrivateStoreBuy');
const ServerResponse = invoke('GameServer/Network/Response');
const World = invoke('GameServer/World/World');

const ACTION_FAILED = ServerResponse.actionFailed();
const MERCHANT_ID = 900000777;
const BUYER_ID = 2000042;
const VARNISH = 1865;
const SUEDE = 1866;

function buildBuyPacket(merchantId, rows) {
    const buffer = Buffer.alloc(9 + rows.length * 12);
    buffer.writeUInt8(0x79, 0);
    buffer.writeInt32LE(merchantId, 1);
    buffer.writeInt32LE(rows.length, 5);
    rows.forEach(([objectId, amount, price], index) => {
        const offset = 9 + index * 12;
        buffer.writeInt32LE(objectId, offset);
        buffer.writeInt32LE(amount, offset + 4);
        buffer.writeInt32LE(price, offset + 8);
    });
    return buffer;
}

function makeStore(overrides = {}) {
    return {
        afkTrade: true,
        storeType: 1,
        packageSale: false,
        items: [
            { objectId: 101, selfId: VARNISH, count: 2, price: 11, afkTradeLineId: 1 },
            { objectId: 102, selfId: SUEDE, count: 3, price: 25, afkTradeLineId: 2 }
        ],
        ...overrides
    };
}

function makeSession(store, options = {}) {
    const { merchantId = MERCHANT_ID, buyerId = BUYER_ID, adena = null, dead = false } = options;
    const sent = [];
    let isDead = dead;
    const actor = {
        fetchId: () => buyerId,
        isDead: () => isDead,
        ...(adena !== null ? { backpack: { fetchTotalAdena: () => adena } } : {})
    };
    const session = {
        actor,
        socket: { destroyed: false },
        activeMerchantTrade: {
            merchant: { fetchId: () => merchantId },
            store
        },
        dataSendToMe(packet) {
            sent.push(packet);
        }
    };
    return {
        session,
        sent,
        actor,
        setDead(value) { isDead = value; }
    };
}

function assertActionFailedOnly(sent, message) {
    assert.strictEqual(sent.length, 1, `${message}: expected exactly one packet`);
    assert(Buffer.isBuffer(sent[0]) && sent[0].equals(ACTION_FAILED), `${message}: expected ActionFailed (0x25)`);
}

async function runUnitValidationTests() {
    const origFindProjection = AfkTrade.findProjection;
    const origBuyFromShop = AfkTrade.buyFromShop;
    const origBuyPackageFromShop = AfkTrade.buyPackageFromShop;
    const singleCalls = [];
    const packageCalls = [];
    let currentProjection = null;

    const resetSpies = () => {
        singleCalls.length = 0;
        packageCalls.length = 0;
        currentProjection = null;
        AfkTrade.findProjection = () => currentProjection;
        AfkTrade.buyFromShop = async (buyerId, activeStore, selfId, amount, opts) => {
            opts?.validate?.();
            singleCalls.push({ buyerId, activeStore, selfId, amount, opts });
        };
        AfkTrade.buyPackageFromShop = async (buyerId, activeStore, lines, opts) => {
            opts?.validate?.();
            packageCalls.push({ buyerId, activeStore, lines, opts });
        };
    };
    resetSpies();

    try {
        // 1. packageSale: true with duplicate objectId rows is rejected with zero settlement calls.
        {
            const store = makeStore({ packageSale: true });
            const { session, sent } = makeSession(store);
            await PrivateStoreBuy(session, buildBuyPacket(MERCHANT_ID, [
                [101, 2, 11],
                [101, 2, 11]
            ]));
            assert.strictEqual(singleCalls.length, 0, 'packageSale duplicate objectId must not call buyFromShop');
            assert.strictEqual(packageCalls.length, 0, 'packageSale duplicate objectId must not call buyPackageFromShop');
            assertActionFailedOnly(sent, 'packageSale duplicate objectId');
        }

        // 2. packageSale: true with missing row, partial amount, wrong/negative price, unknown/zero objectId, extra row rejected.
        {
            const store = makeStore({ packageSale: true });
            const badCases = [
                ['missing lot', [[101, 2, 11]]],
                ['partial amount on first lot', [[101, 1, 11], [102, 3, 25]]],
                ['partial amount on second lot', [[101, 2, 11], [102, 2, 25]]],
                ['excess amount on second lot', [[101, 2, 11], [102, 4, 25]]],
                ['wrong price on second lot', [[101, 2, 11], [102, 3, 24]]],
                ['negative price on second lot', [[101, 2, 11], [102, 3, -1]]],
                ['unknown objectId', [[101, 2, 11], [999, 3, 25]]],
                ['zero objectId', [[101, 2, 11], [0, 3, 25]]],
                ['extra duplicate row', [[101, 2, 11], [102, 3, 25], [101, 2, 11]]]
            ];
            for (const [label, rows] of badCases) {
                const { session, sent } = makeSession(store);
                await PrivateStoreBuy(session, buildBuyPacket(MERCHANT_ID, rows));
                assert.strictEqual(singleCalls.length, 0, `packageSale (${label}) must not call buyFromShop`);
                assert.strictEqual(packageCalls.length, 0, `packageSale (${label}) must not call buyPackageFromShop`);
                assertActionFailedOnly(sent, `packageSale (${label})`);
            }
        }

        // 3. Malformed stores and falsy/coercible line prices (null, '', false, []) are rejected.
        {
            for (const [label, items, requestRows] of [
                ['missing items', null, [[101, 2, 11]]],
                ['empty items', [], [[101, 2, 11]]],
                ['duplicate store objectId', [
                    { objectId: 101, selfId: VARNISH, count: 2, price: 11, afkTradeLineId: 1 },
                    { objectId: 101, selfId: SUEDE, count: 3, price: 25, afkTradeLineId: 2 }
                ], [[101, 2, 11]]],
                ['null line price coerced to 0', [
                    { objectId: 101, selfId: VARNISH, count: 2, price: null, afkTradeLineId: 1 }
                ], [[101, 2, 0]]],
                ['empty string line price coerced to 0', [
                    { objectId: 101, selfId: VARNISH, count: 2, price: '', afkTradeLineId: 1 }
                ], [[101, 2, 0]]],
                ['boolean false line price coerced to 0', [
                    { objectId: 101, selfId: VARNISH, count: 2, price: false, afkTradeLineId: 1 }
                ], [[101, 2, 0]]],
                ['empty array line price coerced to 0', [
                    { objectId: 101, selfId: VARNISH, count: 2, price: [], afkTradeLineId: 1 }
                ], [[101, 2, 0]]]
            ]) {
                const store = makeStore({ packageSale: false, items });
                const { session, sent } = makeSession(store);
                await PrivateStoreBuy(session, buildBuyPacket(MERCHANT_ID, requestRows));
                assert.strictEqual(singleCalls.length, 0, `malformed store (${label}) must not call buyFromShop`);
                assert.strictEqual(packageCalls.length, 0, `malformed store (${label}) must not call buyPackageFromShop`);
                assertActionFailedOnly(sent, `malformed store (${label})`);
            }
        }

        // 4. packageSale: true with complete distinct rows settles atomically via one buyPackageFromShop call.
        {
            for (const [label, rows, expectedLineIds] of [
                ['in order', [[101, 2, 11], [102, 3, 25]], [1, 2]],
                ['reversed order', [[102, 3, 25], [101, 2, 11]], [2, 1]]
            ]) {
                resetSpies();
                const liveStore = makeStore({ packageSale: true });
                currentProjection = { actor: { fetchPrivateStore: () => liveStore } };
                const { session, sent } = makeSession(makeStore({ packageSale: true }), { adena: 97 });
                await PrivateStoreBuy(session, buildBuyPacket(MERCHANT_ID, rows));
                assert.deepStrictEqual(sent, [], `packageSale (${label}) should not send ActionFailed`);
                assert.strictEqual(singleCalls.length, 0, `packageSale (${label}) must not split via buyFromShop`);
                assert.strictEqual(packageCalls.length, 1, `packageSale (${label}) must invoke one atomic buyPackageFromShop`);
                assert.strictEqual(packageCalls[0].buyerId, BUYER_ID);
                assert.deepStrictEqual(packageCalls[0].lines.map((line) => line.lineId), expectedLineIds);
            }
            resetSpies();
        }

        // 5. Non-package sale with duplicate objectId rejected with zero buyFromShop calls.
        {
            const store = makeStore({
                packageSale: false,
                items: [
                    { objectId: 101, selfId: VARNISH, count: 5, price: 11, afkTradeLineId: 1 },
                    { objectId: 102, selfId: SUEDE, count: 4, price: 25, afkTradeLineId: 2 }
                ]
            });
            const { session, sent } = makeSession(store);
            await PrivateStoreBuy(session, buildBuyPacket(MERCHANT_ID, [
                [101, 1, 11],
                [101, 2, 11]
            ]));
            assert.strictEqual(singleCalls.length, 0, 'non-package duplicate objectId must not call buyFromShop');
            assertActionFailedOnly(sent, 'non-package duplicate objectId');
        }

        // 6. Non-package upfront validation rejects malformed 2nd row and cumulative total overflow before Row 1 executes.
        {
            const store = makeStore({
                packageSale: false,
                items: [
                    { objectId: 101, selfId: VARNISH, count: 5, price: 11, afkTradeLineId: 1 },
                    { objectId: 102, selfId: SUEDE, count: 4, price: 25, afkTradeLineId: 2 },
                    { objectId: 103, selfId: 1867, count: 100000000, price: 100000000, afkTradeLineId: 3 }
                ]
            });
            const badSecondRows = [
                ['zero amount', [102, 0, 25]],
                ['negative amount', [102, -1, 25]],
                ['min int32 amount', [102, -2147483648, 25]],
                ['amount above stock', [102, 5, 25]],
                ['negative price', [102, 1, -1]],
                ['wrong price', [102, 1, 24]],
                ['unknown objectId', [999, 1, 25]],
                ['zero objectId', [0, 1, 25]],
                ['negative objectId', [-5, 1, 25]],
                ['per-row cost overflow', [103, 100000000, 100000000]]
            ];
            for (const [label, secondRow] of badSecondRows) {
                const { session, sent } = makeSession(store);
                await PrivateStoreBuy(session, buildBuyPacket(MERCHANT_ID, [
                    [101, 1, 11],
                    secondRow
                ]));
                assert.strictEqual(singleCalls.length, 0, `non-package malformed 2nd row (${label}) must not execute 1st row`);
                assertActionFailedOnly(sent, `non-package malformed 2nd row (${label})`);
            }

            // Cumulative totalCost + rowCost overflow where each individual row is <= MAX_SAFE_INTEGER (5e15 + 5e15 = 1e16).
            const overflowStore = makeStore({
                packageSale: false,
                items: [
                    { objectId: 101, selfId: VARNISH, count: 100000000, price: 50000000, afkTradeLineId: 1 },
                    { objectId: 102, selfId: SUEDE, count: 100000000, price: 50000000, afkTradeLineId: 2 }
                ]
            });
            const { session, sent } = makeSession(overflowStore);
            await PrivateStoreBuy(session, buildBuyPacket(MERCHANT_ID, [
                [101, 100000000, 50000000],
                [102, 100000000, 50000000]
            ]));
            assert.strictEqual(singleCalls.length, 0, 'cumulative totalCost overflow must not execute Row 1');
            assertActionFailedOnly(sent, 'cumulative totalCost overflow');
        }

        // 7. Upfront buyer Adena check blocks partial settlement when backpack cannot afford the full request.
        {
            const pkg = makeSession(makeStore({ packageSale: true }), { adena: 22 });
            await PrivateStoreBuy(pkg.session, buildBuyPacket(MERCHANT_ID, [
                [101, 2, 11],
                [102, 3, 25]
            ]));
            assert.strictEqual(packageCalls.length, 0, 'insufficient Adena must block packageSale upfront');
            assertActionFailedOnly(pkg.sent, 'insufficient Adena packageSale');

            const regular = makeSession(makeStore({ packageSale: false }), { adena: 22 });
            await PrivateStoreBuy(regular.session, buildBuyPacket(MERCHANT_ID, [
                [101, 2, 11],
                [102, 3, 25]
            ]));
            assert.strictEqual(singleCalls.length, 0, 'insufficient Adena must block multi-row non-package upfront');
            assertActionFailedOnly(regular.sent, 'insufficient Adena non-package');
        }

        // 8. Live projection stale-trade and mode-mismatch checks upfront.
        {
            const staleStore = makeStore({ packageSale: false });
            currentProjection = {
                actor: {
                    fetchPrivateStore: () => makeStore({
                        packageSale: false,
                        items: [{ objectId: 101, selfId: VARNISH, count: 2, price: 11, afkTradeLineId: 1 }]
                    })
                }
            };
            const { session, sent } = makeSession(staleStore);
            await PrivateStoreBuy(session, buildBuyPacket(MERCHANT_ID, [
                [101, 1, 11],
                [102, 1, 25]
            ]));
            assert.strictEqual(singleCalls.length, 0, 'stale 2nd lot missing from live projection must not execute Row 1');
            assertActionFailedOnly(sent, 'stale 2nd lot missing from live projection');

            // Live projection requires packageSale even if trade snapshot did not.
            currentProjection = {
                actor: { fetchPrivateStore: () => makeStore({ packageSale: true }) }
            };
            const partial = makeSession(makeStore({ packageSale: false }));
            await PrivateStoreBuy(partial.session, buildBuyPacket(MERCHANT_ID, [[101, 2, 11]]));
            assert.strictEqual(singleCalls.length, 0);
            assert.strictEqual(packageCalls.length, 0);
            assertActionFailedOnly(partial.sent, 'live packageSale projection rejects partial buy');

            // Trade snapshot was packageSale: true, but live projection is now packageSale: false.
            currentProjection = {
                actor: { fetchPrivateStore: () => makeStore({ packageSale: false }) }
            };
            const flipped = makeSession(makeStore({ packageSale: true }));
            await PrivateStoreBuy(flipped.session, buildBuyPacket(MERCHANT_ID, [
                [101, 2, 11],
                [102, 3, 25]
            ]));
            assert.strictEqual(singleCalls.length, 0);
            assert.strictEqual(packageCalls.length, 0);
            assertActionFailedOnly(flipped.sent, 'packageSale mode mismatch rejects upfront');
            resetSpies();
        }

        // 9. Actor lifecycle guards (upfront and mid-loop) and live-projection mid-loop integrity guards.
        {
            // Upfront dead actor -> ActionFailed, 0 calls.
            const deadBefore = makeSession(makeStore({ packageSale: false }), { dead: true });
            await PrivateStoreBuy(deadBefore.session, buildBuyPacket(MERCHANT_ID, [[101, 1, 11]]));
            assert.strictEqual(singleCalls.length, 0);
            assertActionFailedOnly(deadBefore.sent, 'upfront dead actor');

            // Upfront leaving / hall / destroyed -> silent abort, 0 calls.
            for (const mutate of [
                (s) => { s.characterLeaving = true; },
                (s) => { s.characterHall = true; },
                (s) => { s.socket.destroyed = true; }
            ]) {
                const ctx = makeSession(makeStore({ packageSale: false }));
                mutate(ctx.session);
                await PrivateStoreBuy(ctx.session, buildBuyPacket(MERCHANT_ID, [[101, 1, 11]]));
                assert.strictEqual(singleCalls.length, 0);
                assert.deepStrictEqual(ctx.sent, [], 'leaving/hall/destroyed session must not receive ActionFailed');
            }

            // Mid-loop actor switch: Row 2 must not run for new actor, and new actor must not receive ActionFailed.
            {
                resetSpies();
                const ctx = makeSession(makeStore({ packageSale: false }));
                AfkTrade.buyFromShop = async (buyerId, activeStore, selfId, amount, opts) => {
                    opts?.validate?.();
                    singleCalls.push({ buyerId, selfId, amount });
                    ctx.session.actor = { fetchId: () => BUYER_ID + 1, isDead: () => false };
                };
                await PrivateStoreBuy(ctx.session, buildBuyPacket(MERCHANT_ID, [
                    [101, 1, 11],
                    [102, 1, 25]
                ]));
                assert.strictEqual(singleCalls.length, 1, 'mid-loop actor switch must stop before Row 2');
                assert.strictEqual(singleCalls[0].buyerId, BUYER_ID);
                assert.deepStrictEqual(ctx.sent, [], 'switched actor must not receive stale ActionFailed');
            }

            // Mid-loop characterLeaving / characterHall / socket.destroyed: stop before Row 2 with no ActionFailed.
            for (const [label, mutate] of [
                ['characterLeaving', (s) => { s.characterLeaving = true; }],
                ['characterHall', (s) => { s.characterHall = true; }],
                ['socket destroyed', (s) => { s.socket.destroyed = true; }]
            ]) {
                resetSpies();
                const ctx = makeSession(makeStore({ packageSale: false }));
                AfkTrade.buyFromShop = async (buyerId, activeStore, selfId, amount, opts) => {
                    opts?.validate?.();
                    singleCalls.push({ buyerId, selfId, amount });
                    mutate(ctx.session);
                };
                await PrivateStoreBuy(ctx.session, buildBuyPacket(MERCHANT_ID, [
                    [101, 1, 11],
                    [102, 1, 25]
                ]));
                assert.strictEqual(singleCalls.length, 1, `mid-loop ${label} must stop before Row 2`);
                assert.deepStrictEqual(ctx.sent, [], `mid-loop ${label} must not send ActionFailed`);
            }

            // Mid-loop actor death: stop before Row 2 and send ActionFailed to the dead actor.
            {
                resetSpies();
                const ctx = makeSession(makeStore({ packageSale: false }));
                AfkTrade.buyFromShop = async (buyerId, activeStore, selfId, amount, opts) => {
                    opts?.validate?.();
                    singleCalls.push({ buyerId, selfId, amount });
                    ctx.setDead(true);
                };
                await PrivateStoreBuy(ctx.session, buildBuyPacket(MERCHANT_ID, [
                    [101, 1, 11],
                    [102, 1, 25]
                ]));
                assert.strictEqual(singleCalls.length, 1, 'mid-loop actor death must stop before Row 2');
                assertActionFailedOnly(ctx.sent, 'mid-loop actor death');
            }

            // Live projection disappearing mid-loop must NOT fall back to stale trade.store.
            {
                resetSpies();
                const liveStore = makeStore({ packageSale: false });
                currentProjection = { actor: { fetchPrivateStore: () => liveStore } };
                const ctx = makeSession(makeStore({ packageSale: false }));
                AfkTrade.buyFromShop = async (buyerId, activeStore, selfId, amount, opts) => {
                    opts?.validate?.();
                    singleCalls.push({ buyerId, selfId, amount });
                    currentProjection = null;
                };
                await PrivateStoreBuy(ctx.session, buildBuyPacket(MERCHANT_ID, [
                    [101, 1, 11],
                    [102, 1, 25]
                ]));
                assert.strictEqual(singleCalls.length, 1, 'disappeared live projection must not fall back to stale store');
                assertActionFailedOnly(ctx.sent, 'disappeared live projection');
            }

            // Mid-loop packageSale flip (false -> true) aborts cleanly before Row 2.
            {
                resetSpies();
                const liveStore = makeStore({ packageSale: false });
                currentProjection = { actor: { fetchPrivateStore: () => liveStore } };
                const ctx = makeSession(makeStore({ packageSale: false }));
                AfkTrade.buyFromShop = async (buyerId, activeStore, selfId, amount, opts) => {
                    opts?.validate?.();
                    singleCalls.push({ buyerId, selfId, amount });
                    liveStore.packageSale = true;
                };
                await PrivateStoreBuy(ctx.session, buildBuyPacket(MERCHANT_ID, [
                    [101, 1, 11],
                    [102, 1, 25]
                ]));
                assert.strictEqual(singleCalls.length, 1, 'mid-loop packageSale flip must abort before Row 2');
                assertActionFailedOnly(ctx.sent, 'mid-loop packageSale flip');
            }

            // Mid-loop duplicate objectId corruption in activeStore.items aborts cleanly before Row 2.
            {
                resetSpies();
                const liveStore = makeStore({ packageSale: false });
                currentProjection = { actor: { fetchPrivateStore: () => liveStore } };
                const ctx = makeSession(makeStore({ packageSale: false }));
                AfkTrade.buyFromShop = async (buyerId, activeStore, selfId, amount, opts) => {
                    opts?.validate?.();
                    singleCalls.push({ buyerId, selfId, amount });
                    liveStore.items = [
                        { objectId: 102, selfId: SUEDE, count: 3, price: 25, afkTradeLineId: 2 },
                        { objectId: 102, selfId: SUEDE, count: 3, price: 25, afkTradeLineId: 3 }
                    ];
                };
                await PrivateStoreBuy(ctx.session, buildBuyPacket(MERCHANT_ID, [
                    [101, 1, 11],
                    [102, 1, 25]
                ]));
                assert.strictEqual(singleCalls.length, 1, 'mid-loop duplicate store line objectId must abort before Row 2');
                assertActionFailedOnly(ctx.sent, 'mid-loop duplicate store line objectId');
            }

            resetSpies();
        }

        // 10. Non-package sale with valid distinct rows succeeds (including partial quantities and valid 0-price sell lot).
        {
            const store = makeStore({
                packageSale: false,
                items: [
                    { objectId: 101, selfId: VARNISH, count: 5, price: 11, afkTradeLineId: 1 },
                    { objectId: 102, selfId: SUEDE, count: 4, price: 25, afkTradeLineId: 2 },
                    { objectId: 103, selfId: 1867, count: 2, price: 0, afkTradeLineId: 3 }
                ]
            });
            const { session, sent } = makeSession(store, { adena: 47 });
            await PrivateStoreBuy(session, buildBuyPacket(MERCHANT_ID, [
                [101, 2, 11],
                [102, 1, 25],
                [103, 1, 0]
            ]));
            assert.deepStrictEqual(sent, [], 'valid non-package purchase should not send ActionFailed');
            assert.strictEqual(singleCalls.length, 3, 'valid non-package purchase should execute all distinct rows');
            assert.deepStrictEqual(
                singleCalls.map((c) => [c.selfId, c.amount, c.opts.lineId, c.opts.expectedPrice]),
                [
                    [VARNISH, 2, 1, 11],
                    [SUEDE, 1, 2, 25],
                    [1867, 1, 3, 0]
                ]
            );
        }
    } finally {
        AfkTrade.findProjection = origFindProjection;
        AfkTrade.buyFromShop = origBuyFromShop;
        AfkTrade.buyPackageFromShop = origBuyPackageFromShop;
    }
}

async function createSqlitePlayer(account, name, items) {
    await Database.createAccount(account, 'pw');
    const id = Number((await Database.createCharacter(account, {
        name, race: 0, classId: 0, maxHp: 100, maxMp: 100, sex: 0, face: 0, hair: 0, hairColor: 0,
        locX: 83000, locY: 148000, locZ: -3400
    })).insertId);
    for (const item of items) {
        await Database.setItem(id, { name: `Item ${item.selfId}`, enchant: 0, equipped: false, slot: 0, ...item });
    }
    const row = (await Database.fetchCharacters(account))[0];
    const session = {
        accountId: account,
        sent: [],
        socket: { write() {}, destroyed: false },
        fetchAccountId() { return this.accountId; },
        dataSendToMe(packet) { this.sent.push(packet); },
        dataSendToOthers() {},
        dataSendToMeAndOthers() {}
    };
    const classInfo = DataCache.classTemplates.find((entry) => Number(entry.classId) === 0);
    session.actor = new Actor(session, {
        ...row,
        ...utils.crushOb(classInfo),
        items: await Database.fetchItems(id),
        paperdoll: utils.tupleAlloc(16, {})
    });
    session.actor.setIsOnline(true);
    return { id, session };
}

async function itemAmount(characterId, selfId) {
    const [row] = await Database.execute([
        'SELECT COALESCE(SUM(amount), 0) AS amount FROM items WHERE characterId = ? AND selfId = ?',
        [characterId, selfId]
    ]);
    return Number(row.amount);
}

async function runSqliteIntegrationTest() {
    Database.init();
    DataCache.init();
    World.user = { sessions: [], revision: 0 };
    await AfkTrade.init();

    const seller = await createSqlitePlayer('headless_1', 'HeadlessSeller', [
        { selfId: VARNISH, amount: 2 },
        { selfId: SUEDE, amount: 3 }
    ]);
    const seller2 = await createSqlitePlayer('headless_3', 'HeadlessSeller2', [
        { selfId: VARNISH, amount: 4 },
        { selfId: SUEDE, amount: 4 }
    ]);
    const poorBuyer = await createSqlitePlayer('headless_4', 'HeadlessPoor', [
        { selfId: 57, amount: 22 }
    ]);
    const buyer = await createSqlitePlayer('headless_2', 'HeadlessBuyer', [
        { selfId: 57, amount: 1000 }
    ]);
    const sellerItems = await Database.fetchItems(seller.id);
    const varnishStock = sellerItems.find((row) => Number(row.selfId) === VARNISH);
    const suedeStock = sellerItems.find((row) => Number(row.selfId) === SUEDE);
    const seller2Items = await Database.fetchItems(seller2.id);
    const varnishStock2 = seller2Items.find((row) => Number(row.selfId) === VARNISH);
    const suedeStock2 = seller2Items.find((row) => Number(row.selfId) === SUEDE);

    const created = await Database.createAfkTradeShop(seller.id, {
        kind: 'shop',
        storeType: AfkTrade.SELL,
        town: 'Giran',
        locX: 83000,
        locY: 148000,
        locZ: -3400,
        packageSale: true,
        lines: [
            { objectId: varnishStock.id, selfId: VARNISH, count: 2, price: 11 },
            { objectId: suedeStock.id, selfId: SUEDE, count: 3, price: 25 }
        ]
    });
    AfkTrade.refreshRecord(created.shop);
    const regular = await Database.createAfkTradeShop(seller2.id, {
        kind: 'shop',
        storeType: AfkTrade.SELL,
        town: 'Giran',
        locX: 83040,
        locY: 148040,
        locZ: -3400,
        packageSale: false,
        lines: [
            { objectId: varnishStock2.id, selfId: VARNISH, count: 4, price: 11 },
            { objectId: suedeStock2.id, selfId: SUEDE, count: 4, price: 25 }
        ]
    });
    AfkTrade.refreshRecord(regular.shop);
    World.user.sessions.push(buyer.session, poorBuyer.session);

    const projection = AfkTrade.findOwnerProjection(seller.id);
    const store = projection.actor.fetchPrivateStore();
    assert.strictEqual(store.packageSale, true);
    assert.strictEqual(store.items.length, 2);
    const [lot1, lot2] = store.items;
    const merchantId = projection.actor.fetchId();

    // 1. Duplicate objectId bypass attempt on a real SQLite packageSale shop leaves DB untouched.
    buyer.session.activeMerchantTrade = { merchant: projection.actor, store, revision: store.revision };
    buyer.session.sent = [];
    await PrivateStoreBuy(buyer.session, buildBuyPacket(merchantId, [
        [lot1.objectId, lot1.count, lot1.price],
        [lot1.objectId, lot1.count, lot1.price]
    ]));
    assertActionFailedOnly(buyer.session.sent, 'SQLite packageSale duplicate objectId');
    assert.strictEqual(await itemAmount(buyer.id, VARNISH), 0);
    assert.strictEqual(await itemAmount(buyer.id, SUEDE), 0);
    assert.strictEqual(await itemAmount(buyer.id, 57), 1000);
    assert.strictEqual((await Database.fetchAfkTradeShops(seller.id))[0].lines.length, 2);

    // 2. Direct single-line Database.buyFromAfkTradeShop cannot cherry-pick a packageSale shop.
    await assert.rejects(
        Database.buyFromAfkTradeShop(buyer.id, {
            shopId: store.shopId,
            ownerId: seller.id,
            lineId: lot1.afkTradeLineId,
            amount: lot1.count,
            expectedPrice: lot1.price
        }),
        /afk_trade_shop_changed/
    );
    assert.strictEqual(await itemAmount(buyer.id, VARNISH), 0);
    assert.strictEqual((await Database.fetchAfkTradeShops(seller.id))[0].lines.length, 2);

    // 3. Insufficient Adena for full package (22 Adena covers Lot 1 but not Lot 2):
    //    both upfront backpack guard AND SQLite atomic rollback when backpack is stale commit ZERO lots.
    poorBuyer.session.activeMerchantTrade = { merchant: projection.actor, store, revision: store.revision };
    poorBuyer.session.sent = [];
    await PrivateStoreBuy(poorBuyer.session, buildBuyPacket(merchantId, [
        [lot1.objectId, lot1.count, lot1.price],
        [lot2.objectId, lot2.count, lot2.price]
    ]));
    assertActionFailedOnly(poorBuyer.session.sent, 'SQLite packageSale upfront insufficient Adena');
    assert.strictEqual(await itemAmount(poorBuyer.id, VARNISH), 0);
    assert.strictEqual(await itemAmount(poorBuyer.id, SUEDE), 0);
    assert.strictEqual(await itemAmount(poorBuyer.id, 57), 22);

    const origFetchAdena = poorBuyer.session.actor.backpack.fetchTotalAdena;
    poorBuyer.session.actor.backpack.fetchTotalAdena = () => 1000;
    try {
        poorBuyer.session.sent = [];
        await PrivateStoreBuy(poorBuyer.session, buildBuyPacket(merchantId, [
            [lot1.objectId, lot1.count, lot1.price],
            [lot2.objectId, lot2.count, lot2.price]
        ]));
        assertActionFailedOnly(poorBuyer.session.sent, 'SQLite packageSale DB rollback on insufficient Adena');
    } finally {
        poorBuyer.session.actor.backpack.fetchTotalAdena = origFetchAdena;
    }
    assert.strictEqual(await itemAmount(poorBuyer.id, VARNISH), 0, 'SQLite rollback must not commit Lot 1');
    assert.strictEqual(await itemAmount(poorBuyer.id, SUEDE), 0, 'SQLite rollback must not commit Lot 2');
    assert.strictEqual(await itemAmount(poorBuyer.id, 57), 22, 'SQLite rollback must preserve buyer Adena');
    assert.strictEqual((await Database.fetchAfkTradeShops(seller.id))[0].lines.length, 2, 'package shop remains intact');

    // 4. DB refusal on Lot 2 (price changed in SQLite behind stale projection) rolls back completely so Lot 1 is not committed.
    await Database.execute(['UPDATE afk_trade_lines SET price = ? WHERE id = ?', [30, lot2.afkTradeLineId]]);
    buyer.session.sent = [];
    await PrivateStoreBuy(buyer.session, buildBuyPacket(merchantId, [
        [lot1.objectId, lot1.count, lot1.price],
        [lot2.objectId, lot2.count, lot2.price]
    ]));
    assertActionFailedOnly(buyer.session.sent, 'SQLite packageSale Lot 2 price mismatch rollback');
    assert.strictEqual(await itemAmount(buyer.id, VARNISH), 0, 'Lot 2 refusal must not commit Lot 1');
    assert.strictEqual(await itemAmount(buyer.id, SUEDE), 0);
    assert.strictEqual(await itemAmount(buyer.id, 57), 1000);
    assert.strictEqual((await Database.fetchAfkTradeShops(seller.id))[0].lines.find((line) => line.id === lot1.afkTradeLineId).count, 2);

    // Restore Lot 2 price and verify complete distinct package purchase commits both lots atomically.
    await Database.execute(['UPDATE afk_trade_lines SET price = ? WHERE id = ?', [25, lot2.afkTradeLineId]]);
    buyer.session.sent = [];
    await PrivateStoreBuy(buyer.session, buildBuyPacket(merchantId, [
        [lot1.objectId, lot1.count, lot1.price],
        [lot2.objectId, lot2.count, lot2.price]
    ]));
    assert.strictEqual(await itemAmount(buyer.id, VARNISH), 2, 'buyer received full Varnish lot');
    assert.strictEqual(await itemAmount(buyer.id, SUEDE), 3, 'buyer received full Suede lot');
    assert.strictEqual(await itemAmount(buyer.id, 57), 1000 - (2 * 11 + 3 * 25), 'buyer paid exact package total');
    assert.strictEqual(await itemAmount(seller.id, 57), 2 * 11 + 3 * 25, 'seller received exact package total');
    assert.strictEqual((await Database.fetchAfkTradeShops(seller.id)).length, 0, 'package shop closed once all lots bought');

    // 5. Non-package SQLite shop: duplicate objectId and malformed 2nd row leave DB untouched; valid distinct rows settle.
    const projection2 = AfkTrade.findOwnerProjection(seller2.id);
    const store2 = projection2.actor.fetchPrivateStore();
    const [regLot1, regLot2] = store2.items;
    const merchantId2 = projection2.actor.fetchId();
    const adenaBeforeRegular = await itemAmount(buyer.id, 57);

    buyer.session.activeMerchantTrade = { merchant: projection2.actor, store: store2, revision: store2.revision };
    buyer.session.sent = [];
    await PrivateStoreBuy(buyer.session, buildBuyPacket(merchantId2, [
        [regLot1.objectId, 1, regLot1.price],
        [regLot1.objectId, 1, regLot1.price]
    ]));
    assertActionFailedOnly(buyer.session.sent, 'SQLite non-package duplicate objectId');
    assert.strictEqual(await itemAmount(buyer.id, VARNISH), 2);
    assert.strictEqual(await itemAmount(buyer.id, 57), adenaBeforeRegular);

    buyer.session.sent = [];
    await PrivateStoreBuy(buyer.session, buildBuyPacket(merchantId2, [
        [regLot1.objectId, 1, regLot1.price],
        [regLot2.objectId, 0, regLot2.price]
    ]));
    assertActionFailedOnly(buyer.session.sent, 'SQLite non-package malformed 2nd row');
    assert.strictEqual(await itemAmount(buyer.id, VARNISH), 2);
    assert.strictEqual(await itemAmount(buyer.id, 57), adenaBeforeRegular);

    buyer.session.sent = [];
    await PrivateStoreBuy(buyer.session, buildBuyPacket(merchantId2, [
        [regLot1.objectId, 1, regLot1.price],
        [regLot2.objectId, 2, regLot2.price]
    ]));
    assert.strictEqual(await itemAmount(buyer.id, VARNISH), 3);
    assert.strictEqual(await itemAmount(buyer.id, SUEDE), 5);
    assert.strictEqual(await itemAmount(buyer.id, 57), adenaBeforeRegular - (1 * 11 + 2 * 25));
    const remainingLines = (await Database.fetchAfkTradeShops(seller2.id))[0].lines;
    assert.strictEqual(remainingLines.find((line) => Number(line.selfId) === VARNISH).count, 3);
    assert.strictEqual(remainingLines.find((line) => Number(line.selfId) === SUEDE).count, 2);
}

async function runPrivateStoreRangeTests() {
    const Select = invoke('GameServer/Actor/Generics/Select');
    const Unselect = invoke('GameServer/Actor/Generics/Unselect');
    const Automation = invoke('GameServer/Automation');
    const EffectStore = invoke('GameServer/Effects/EffectStore');
    const TradeService = invoke('GameServer/Bot/TradeService');
    const BotManager = invoke('GameServer/Bot/BotManager');
    const BotAI = invoke('GameServer/Bot/BotAI');
    const State = invoke('GameServer/Model/State');
    const Item = invoke('GameServer/Item/Item');
    DataCache.init();

    const saved = {
        botSessions: BotManager.sessions,
        promote: BotAI.promoteForPlayerInteraction,
        fetchNpc: World.fetchNpc,
        fetchItem: World.fetchItem,
        fetchUser: World.fetchUser,
        findProjection: AfkTrade.findProjection,
        refreshStorePrices: TradeService.refreshStorePrices
    };

    try {
        BotAI.promoteForPlayerInteraction = () => {};
        World.fetchNpc = () => Promise.reject(new Error('not_npc'));
        World.fetchItem = () => Promise.reject(new Error('not_item'));
        TradeService.refreshStorePrices = () => {};

        const potionTpl = DataCache.items.find((i) => i.selfId === 1061);
        const saleItem = new Item(9900371, { ...utils.crushOb(potionTpl), amount: 10 });
        const store = {
            storeType: 1,
            nativePlayerStore: true,
            revision: 1,
            items: [{ item: saleItem, id: saleItem.fetchId(), selfId: 1061, amount: 10, price: 100 }]
        };
        const makeMerchant = (storeType = 1, x = 800) => ({
            storeType,
            x,
            online: true,
            dead: false,
            state: new State(),
            fetchId: () => 2000038,
            fetchName: () => 'headless-merchant-37',
            fetchLocX() { return this.x; }, fetchLocY: () => 0, fetchLocZ: () => 0,
            fetchPrivateStoreType() { return this.storeType; },
            fetchTitle: () => 'Shop',
            fetchPrivateStoreTitle: () => 'Shop',
            fetchPrivateStore: () => store,
            fetchPrivateStoreSellList: () => store.items,
            fetchPrivateStoreItems: () => store.items,
            fetchAdena: () => 10000,
            fetchMp: () => 500,
            fetchMaxMp: () => 500,
            fetchKarma: () => 0,
            fetchPvpFlag: () => 0,
            fetchClanId: () => 0,
            fetchIsOnline() { return this.online; },
            isDead() { return this.dead; },
            backpack: { fetchItems: () => [saleItem], fetchItemRaw: () => saleItem, fetchTotalAdena: () => 10000 }
        });

        const runSecondClick = async (mode, playerX, opts = {}) => {
            const packets = [];
            let scheduledApproach = 0;
            let scheduledOptions = null;
            let approachCallback = null;
            let cancelInteractCalls = 0;
            const merchantActor = makeMerchant(opts.merchantStoreType ?? (mode === 'player-craft' ? 5 : 1), opts.merchantX ?? 800);
            const botSession = { actor: merchantActor, plan: 'shopping', accountId: 'bot_headless_37' };
            BotManager.sessions = mode === 'bot' ? [botSession] : [];
            AfkTrade.findProjection = (id) => (mode === 'afk' && Number(id) === merchantActor.fetchId() ? { actor: merchantActor } : null);
            World.fetchUser = async () => merchantActor;

            const playerActor = {
                x: playerX,
                destId: opts.initialDestId !== undefined ? opts.initialDestId : merchantActor.fetchId(),
                moveRequestGeneration: 1,
                selectionGeneration: 1,
                dead: false,
                privateStoreType: opts.playerStoreType ?? 0,
                effects: {},
                state: new State(),
                fetchId: () => 2000037,
                fetchName: () => 'headless-char-37',
                fetchLocX() { return this.x; }, fetchLocY: () => 0, fetchLocZ: () => 0,
                setLocXYZ(coords) { this.x = coords.locX; },
                fetchCollectiveRunSpd: () => 120,
                fetchDestId() { return this.destId; },
                setDestId(id) { this.destId = id; },
                clearDestId() { this.destId = null; },
                fetchPrivateStoreType() { return this.privateStoreType; },
                fetchKarma: () => 0,
                fetchPvpFlag: () => 0,
                fetchClanId: () => 0,
                fetchAdena: () => 50000,
                backpack: { fetchItems: () => [], fetchTotalAdena: () => 50000 },
                isDead() { return this.dead; },
                automation: opts.useRealAutomation ? new Automation() : {
                    scheduleAction: (_s, _src, _dst, _range, cb, scheduleOpts) => {
                        scheduledApproach += 1;
                        scheduledOptions = scheduleOpts;
                        approachCallback = cb;
                        return true;
                    },
                    cancelPlayerInteractApproach: () => { cancelInteractCalls += 1; return true; },
                    abortAll() {}
                }
            };
            if (opts.seated) playerActor.state.setSeated(true);
            if (opts.rooted) EffectStore.apply(playerActor, { key: 'root', id: 1201, type: 'debuff', durationMs: 30000 });
            if (opts.stunned) EffectStore.apply(playerActor, { key: 'stun', id: 100, type: 'debuff', durationMs: 30000 });
            const playerSession = {
                actor: playerActor,
                accountId: 'headless_1',
                dataSendToMe: (p) => packets.push(p),
                dataSendToMeAndOthers: (p) => packets.push(p)
            };
            playerActor.session = playerSession;
            Select(playerSession, playerActor, { id: merchantActor.fetchId() });
            await new Promise((resolve) => setImmediate(resolve));
            await new Promise((resolve) => setImmediate(resolve));
            const hasStorePacket = () => packets.some((p) => p[0] === 0x9b || p[0] === 0xb8 || p[0] === 0x11 || p[0] === 0xd9);
            const hasActionFailed = () => packets.some((p) => p[0] === 0x25);
            return {
                storeWindowOpened: hasStorePacket(),
                hasStorePacket,
                hasActionFailed,
                scheduledApproach,
                scheduledOptions,
                approachCallback,
                getCancelInteractCalls: () => cancelInteractCalls,
                playerActor,
                playerSession,
                merchantActor,
                botSession,
                packets
            };
        };

        // Positive control: within interaction range (50u from x=800), second click opens store window immediately.
        const near = await runSecondClick('bot', 750);
        assert.strictEqual(near.storeWindowOpened, true, 'nearby second click opens Private Store window immediately');
        assert.strictEqual(near.scheduledApproach, 0, 'nearby second click does not schedule approach');

        // First click on distant store only selects target; second click triggers approach.
        const firstClick = await runSecondClick('bot', 0, { initialDestId: null });
        assert.strictEqual(firstClick.storeWindowOpened, false, 'first click on distant store must not open window');
        assert.strictEqual(firstClick.scheduledApproach, 0, 'first click on distant store must not schedule approach');
        assert.strictEqual(firstClick.playerActor.fetchDestId(), firstClick.merchantActor.fetchId(), 'first click selects merchant');

        // Out of range (800u away): bot, AFK projection, and player private stores schedule interact approach,
        // reject arrival while still out of range, and open once within <= 150u.
        for (const mode of ['bot', 'afk', 'player', 'player-craft']) {
            const far = await runSecondClick(mode, 0);
            assert.strictEqual(
                far.storeWindowOpened,
                false,
                `${mode}: second click on Private Store 800u away must not open store window before approaching`
            );
            assert.strictEqual(far.scheduledApproach, 1, `${mode}: distant second click schedules approach`);
            assert.strictEqual(far.scheduledOptions?.action, 'interact', `${mode}: approach uses action='interact'`);
            assert.strictEqual(typeof far.approachCallback, 'function');

            // Arrival invoked while still at x=0 (800u) MUST be rejected with ActionFailed.
            far.packets.length = 0;
            far.approachCallback();
            assert.strictEqual(far.hasStorePacket(), false, `${mode}: out-of-range arrival must not open store window`);
            assert.strictEqual(far.hasActionFailed(), true, `${mode}: out-of-range arrival must send ActionFailed`);

            // Moving within <= 150u and invoking arrival opens the store window.
            far.packets.length = 0;
            far.playerActor.x = 700;
            far.approachCallback();
            assert.strictEqual(far.hasStorePacket(), true, `${mode}: in-range arrival callback opens store window`);
        }

        // Player state guards: seated (out of range), own private store open, disabled/stunned, and rooted (real Automation).
        const seatedFar = await runSecondClick('bot', 0, { seated: true });
        assert.strictEqual(seatedFar.scheduledApproach, 0, 'seated player out of range must not schedule store approach');
        assert.strictEqual(seatedFar.hasStorePacket(), false, 'seated player out of range must not open store');
        assert.strictEqual(seatedFar.hasActionFailed(), true, 'seated player out of range receives ActionFailed');

        const ownStoreNear = await runSecondClick('bot', 750, { playerStoreType: 1 });
        assert.strictEqual(ownStoreNear.hasStorePacket(), false, 'player in own private store must not open another store');
        assert.strictEqual(ownStoreNear.hasActionFailed(), true, 'player in own private store receives ActionFailed');

        const stunnedNear = await runSecondClick('bot', 750, { stunned: true });
        assert.strictEqual(stunnedNear.hasStorePacket(), false, 'stunned player must not open store');
        assert.strictEqual(stunnedNear.hasActionFailed(), true, 'stunned player receives ActionFailed');

        const rootedFar = await runSecondClick('bot', 0, { rooted: true, useRealAutomation: true });
        assert.strictEqual(rootedFar.hasStorePacket(), false, 'rooted player out of range must not open store');
        assert.strictEqual(rootedFar.hasActionFailed(), true, 'rooted player out of range receives ActionFailed');
        rootedFar.playerActor.automation.abortAll(rootedFar.playerActor);

        // Non-open manage store types (2/4/6) reject with ActionFailed before walking.
        for (const manageType of [2, 4, 6]) {
            const managing = await runSecondClick('bot', 0, { merchantStoreType: manageType });
            assert.strictEqual(managing.scheduledApproach, 0, `manage storeType ${manageType} must not schedule approach`);
            assert.strictEqual(managing.hasStorePacket(), false, `manage storeType ${manageType} must not open window`);
            assert.strictEqual(managing.hasActionFailed(), true, `manage storeType ${manageType} must send ActionFailed`);
        }

        // Merchant invalidated before arrival (bot removed or dead, player offline or dead) rejects cleanly.
        const botGone = await runSecondClick('bot', 0);
        botGone.playerActor.x = 700;
        BotManager.sessions = [];
        botGone.packets.length = 0;
        botGone.approachCallback();
        assert.strictEqual(botGone.hasStorePacket(), false, 'removed bot session must not open store on arrival');
        assert.strictEqual(botGone.hasActionFailed(), true, 'removed bot session sends ActionFailed on arrival');

        const playerDead = await runSecondClick('player', 0);
        playerDead.playerActor.x = 700;
        playerDead.merchantActor.dead = true;
        playerDead.packets.length = 0;
        playerDead.approachCallback();
        assert.strictEqual(playerDead.hasStorePacket(), false, 'dead merchant must not open store on arrival');
        assert.strictEqual(playerDead.hasActionFailed(), true, 'dead merchant sends ActionFailed on arrival');

        // Approach cancels cleanly on move, death, Unselect (ESC), or target switch (even if re-selected via single click).
        for (const [label, cancel] of [
            ['move', (ctx) => { ctx.playerActor.moveRequestGeneration += 1; }],
            ['death', (ctx) => { ctx.playerActor.dead = true; ctx.playerActor.state.setDead(true); }],
            ['unselect', (ctx) => { Unselect(ctx.playerSession, ctx.playerActor); }],
            ['target switch and re-select', (ctx) => {
                Select(ctx.playerSession, ctx.playerActor, { id: ctx.playerActor.fetchId() });
                Select(ctx.playerSession, ctx.playerActor, { id: ctx.merchantActor.fetchId() });
            }]
        ]) {
            const ctx = await runSecondClick('bot', 0);
            assert.strictEqual(ctx.scheduledApproach, 1);
            cancel(ctx);
            ctx.playerActor.x = 700;
            ctx.packets.length = 0;
            ctx.approachCallback();
            assert.strictEqual(
                ctx.hasStorePacket(),
                false,
                `distant Private Store approach must not open window after ${label}`
            );
            if (label === 'unselect' || label === 'target switch and re-select') {
                assert.ok(ctx.getCancelInteractCalls() >= 1, `${label} cancels pending interact approach`);
            }
        }
    } finally {
        BotManager.sessions = saved.botSessions;
        BotAI.promoteForPlayerInteraction = saved.promote;
        World.fetchNpc = saved.fetchNpc;
        World.fetchItem = saved.fetchItem;
        World.fetchUser = saved.fetchUser;
        AfkTrade.findProjection = saved.findProjection;
        TradeService.refreshStorePrices = saved.refreshStorePrices;
    }
}

async function main() {
    try {
        await runUnitValidationTests();
        await runPrivateStoreRangeTests();
        await runSqliteIntegrationTest();
    } finally {
        AfkTrade._resetForTests();
        try { await Database.close(); } catch { /* cleanup only */ }
        fs.rmSync(isolated.directory, { recursive: true, force: true });
    }
    console.log('PrivateStoreBuy validation and atomic packageSale checks passed');
}

main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
