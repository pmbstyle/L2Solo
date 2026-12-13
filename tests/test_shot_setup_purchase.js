'use strict';
const assert = require('node:assert/strict');
require('./helpers/databaseIsolation');
process.env.L2NODE_CONFIG_FILE = 'config/default.ini';
process.env.L2NODE_PROGRESSION_RATE = 'x50';
delete process.env.L2NODE_SHARED_CONFIG_FILE;
require('../src/Global');
invoke('GameServer/DataCache').init();
const Recipes = invoke('GameServer/Items/C4RecipeItems');
const Market = invoke('GameServer/Bot/Economy/MarketCounters');
const Codec = require('../src/GameServer/Bot/Economy/RecipeBookCodec');
const Intent = require('../src/GameServer/Bot/Economy/TradeIntent');
const native = require('./helpers/workerEconomyDecision');
(async () => {
    const recipe = Recipes.resolveByRecipeId(21), timestamp = Date.now(), batches = 11;
    const state = { characterId: 910811, accountName: 'bot_shot_setup', name: 'ShotSetup',
        phase: 'cold', activity: 'shopping', currentRegion: 'Giran', homeRegion: 'Giran', level: 62,
        adena: 100000000, vitals: { hp: 1000, maxHp: 1000, mp: 1000, maxMp: 1000 },
        inventory: { 4: { selfId: 4, name: 'Club', amount: 1, equipped: true, equippedSlots: [7], slot: 7 },
            ...Object.fromEntries(recipe.materials.map(row => [row.selfId,
                { selfId: row.selfId, amount: row.amount * 16, stackable: true }])) },
        updatedAt: timestamp, timing: {}, simulation: { revision: 1 },
        loc: { locX: 83396, locY: 147904, locZ: -3400 }, stats: { classId: 57,
            exp: invoke('GameServer/DataCache').experience[61],
            shotRecipeDemand: { itemId: recipe.recipeItemId, recipeId: 21, batches, amount: 1, at: timestamp },
            wishFocus: [`resale:${recipe.productId}`, 0, 0], money: [1000, .001, 0, 0] } };
    state.persona = invoke('GameServer/Bot/AI/BotPersona').generate(state);
    const Hunt = invoke('GameServer/Bot/AI/BotHuntEfficiency');
    for (let i = 0; i < 3; i++) state.stats.huntEfficiency = Hunt.record(state,
        { spotId: 'native_setup_hunt', cycleMs: 3600000, adena: 77000, exp: 100000,
            kills: 1, timestamp });
    Market.reset();
    Market.supplyDeal(recipe.productId, 10000, 'Giran', timestamp - 600000);
    Market.supplyDeal(recipe.productId, 10000, 'Giran', timestamp - 300000);
    let rows; Market.publish({ register: (_name, source) => rows = source.allRows(), changed: () => {} });
    const boardRows = [[8001, [8001, 'sell_ad', 1, 910812, 'Giran', 1,
        [[9001, recipe.recipeItemId, 0, 3, 8000, null, 0]], 1, 1, 0]]];
    const input = { timestamp, nativeRoutes: true, recipes: { recipeBook: Codec.pack([20]), knownShotRecipes: [20] },
        tablePages: [{ tables: [
            { name: 'board', from: null, to: 0, full: true, rows: boardRows, removed: [], last: true },
            { name: 'market', from: null, to: 0, full: true, rows: rows.map(row => [row[0], row]), removed: [], last: true }
        ] }] };
    const capture = await native(state, input);
    const root = capture.queue.find(row => row.key === `resale:${recipe.productId}`);
    assert(root, 'the public fixed-store flow supports the native production goal');
    assert.equal(root.object.amount, recipe.productCount * batches, 'the shared graph plans the chosen whole production lot');
    const funded = { ...state, stats: { ...state.stats, ...capture.statsPacket } };
    const point = invoke('GameServer/World/TownRespawn').towns.giran_town;
    const request = { token: 'production-recipe-purchase', actorA: state.characterId, actorB: 910812, seqA: 1, seqB: 1,
        town: 'Giran', point: { locX: point.locX, locY: point.locY, locZ: point.locZ },
        parties: [0, 1].map(() => ({ phase: 'cold', hotAt: 0, revision: 1, sequence: 1,
            route: { fee: 0, scroll: false, method: 'walk', durationMs: 0 } })),
        lines: [{ payer: 0, itemId: 99999991, selfId: recipe.recipeItemId, count: 1, price: 8000,
            enchant: 0, adId: 8001, adRevision: 1, certificate: null }] };
    const prepared = await native(funded, { ...input, meetingRequest: request });
    assert.equal(Intent.decode(prepared.request.lines[0].certificate).itemId, recipe.recipeItemId);
    assert.equal(state.inventory[recipe.recipeItemId], undefined, 'preparation grants no recipe');
    // The want lives until its clear event (learned, or the plan drops it), not a clock.
    const aged = await native({ ...state, stats: { ...state.stats,
        shotRecipeDemand: { ...state.stats.shotRecipeDemand, at: timestamp - 3 * 3600000 } } }, input);
    assert.equal(aged.queue.find(row => row.key === `resale:${recipe.productId}`)?.object.amount, recipe.productCount * batches,
        'a recipe want three hours old still plans its production lot');
    const expired = { ...state, stats: { ...state.stats, shotRecipeDemand: null } };
    const fresh = await native(expired, input);
    const expiredRoot = fresh.queue.find(row => row.key === `resale:${recipe.productId}`);
    assert(!expiredRoot || expiredRoot.object.amount <= recipe.productCount,
        'a completed or obsolete setup does not permanently inflate future production quantity');
    const inputState = { ...funded, inventory: { ...funded.inventory,
        1459: { selfId: 1459, amount: 25, stackable: true } }, stats: { ...funded.stats,
        shotRecipeDemand: null, shotCraft: { preparing: { recipeId: 21, productId: 1464, batches, at: timestamp } },
        equipmentPlan: { status: 'deferred', strategy: 'none', reason: 'wish_focus', target: { selfId: 95, slot: 14 },
            recipeId: Recipes.resolveByProductId(95).recipeId,
            materials: [{ selfId: 1459, amount: 353 }], heldInputs: { 1459: 25 } } } };
    const crystalRows = [...boardRows, [8002, [8002, 'sell_ad', 1, 910812, 'Giran', 1,
        [[9002, 1459, 0, 100, 2000, null, 0]], 1, 1, 0]]];
    const inputKit = { ...input, recipes: { recipeBook: Codec.pack([20, 21]), knownShotRecipes: [20, 21] },
        tablePages: [{ tables: [
            { name: 'board', from: null, to: 0, full: true, rows: crystalRows, removed: [], last: true },
            { name: 'market', from: null, to: 0, full: true, rows: rows.map(row => [row[0], row]), removed: [], last: true }
        ] }] };
    const kit = await native(inputState, inputKit);
    const crystalIntent = kit.tradeIntents.find(row => row.itemId === 1459 && row.key === 'resale:1464');
    assert.equal(crystalIntent?.amount, batches, 'production purchases exclude the collected gear crystals');
    const crystalRequest = { ...request, token: 'production-crystal-purchase', lines: [{ ...request.lines[0],
        selfId: 1459, count: batches, price: 2000, adId: 8002 }] };
    const crystalConsent = await native({ ...inputState, stats: { ...inputState.stats, ...kit.statsPacket } },
        { ...inputKit, meetingRequest: crystalRequest });
    assert.equal(Intent.decode(crystalConsent.request.lines[0].certificate).amount, batches);
    const acquired = { ...inputState, inventory: { ...inputState.inventory,
        1459: { ...inputState.inventory[1459], amount: 25 + batches } } };
    const afterInputs = await native(acquired, inputKit);
    assert(!afterInputs.tradeIntents.some(row => row.itemId === 1459 && row.key === 'resale:1464'),
        'newly acquired production crystals satisfy the batch without buying them again');

    // Fallback worker consent for stats.shotRecipeDemand (e.g., Recipe: Soulshot: B-Grade)
    // when TradeIntent.meetingPurchase has no resale intent while ShotCraftPolicy.recipeShotPlan
    // and ShotProductionFunding freshly verify profitability and affordability.
    const recipeB = Recipes.resolveByRecipeId(22);
    const bState = {
        ...state,
        characterId: 910821,
        adena: 20000000,
        inventory: {
            4: { selfId: 4, name: 'Club', amount: 1, equipped: true, equippedSlots: [7], slot: 7 },
            ...Object.fromEntries(recipeB.materials.map(row => [row.selfId,
                { selfId: row.selfId, amount: row.amount * 8, stackable: true }]))
        },
        stats: {
            ...state.stats,
            // Low wallet relative to gear upgrades leaves resale:1465 unfunded in the wish graph,
            // forcing the worker's fresh shotRecipeDemand production fallback to execute.
            shotRecipeDemand: { itemId: recipeB.recipeItemId, recipeId: 22, batches: 8, amount: 1,
                maxSpend: 500000, inputCash: 0, at: timestamp },
            wishFocus: null,
            money: [1000, 1e-7, 0, 0]
        }
    };
    const bBoardRows = [
        [8101, [8101, 'sell_ad', 1, 910822, 'Giran', 1, [[9101, recipeB.recipeItemId, 0, 1, 8000, null, 0]], 1, 1, 0]],
        [8102, [8102, 'shop', 3, 910823, 'Giran', 1, [[9102, recipeB.productId, 0, 5000, 300, null, 0]], 1, 0, 1500000]]
    ];
    // Verify the shotRecipeDemand fallback certifies the scroll under production:22
    // without relying on wish-graph resale:1465.
    const bInput = {
        timestamp, nativeRoutes: true,
        recipes: { recipeBook: Codec.pack([20]), knownShotRecipes: [20] },
        tablePages: [{ tables: [
            { name: 'board', from: null, to: 0, full: true, rows: bBoardRows, removed: [], last: true },
            { name: 'market', from: null, to: 0, full: true, rows: [], removed: [], last: true }
        ] }]
    };
    const bReq = (over = {}) => ({
        token: 'shot-recipe-b-grade', actorA: bState.characterId, actorB: 910822, seqA: 1, seqB: 1,
        town: 'Giran', point: { locX: point.locX, locY: point.locY, locZ: point.locZ },
        parties: [0, 1].map(() => ({ phase: 'cold', hotAt: 0, revision: 1, sequence: 1,
            route: { fee: 0, scroll: false, method: 'walk', durationMs: 0 } })),
        lines: [{ payer: 0, itemId: 99999992, selfId: recipeB.recipeItemId, count: 1, price: 8000,
            enchant: 0, adId: 8101, adRevision: 1, certificate: null, ...over }]
    });
    const bPrepared = await native({ ...bState, adena: 200000 }, { ...bInput, meetingRequest: bReq() });
    const bCert = Intent.decode(bPrepared.request.lines[0].certificate);
    assert.equal(bCert.itemId, recipeB.recipeItemId, 'worker consents to B-grade shot recipe conditional sell_ad');
    assert.equal(bCert.amount, 1);
    assert.equal(bCert.key, 'production:22', 'fallback certifies B-grade shot recipe under production:22');
    assert(bPrepared.request.dependencies.length <= 40, 'shot recipe fallback stays within the 40-dependency budget');
    assert.deepEqual(bPrepared.forbiddenLoaded, []);

    // Scrap-craft material dependency registration: when the shot plan sources B crystals
    // by crafting a known B-grade scrap recipe (374, Avadon Circlet) whose materials are
    // purchased on the board, every purchased ingredient is registered in dependencies (<= 40).
    const scrapRecipe = Recipes.resolveByRecipeId(374);
    const scrapInventory = {
        4: { selfId: 4, name: 'Club', amount: 1, equipped: true, equippedSlots: [7], slot: 7 },
        1785: { selfId: 1785, amount: 500, stackable: true }
    };
    const scrapBoardRows = [
        bBoardRows[0],
        [8102, [8102, 'shop', 3, 910823, 'Giran', 1, [[9102, recipeB.productId, 0, 25000, 1000, null, 0]], 1, 0, 25000000]],
        ...scrapRecipe.materials.map((row, idx) => [8103 + idx, [8103 + idx, 'shop', 1, 910830 + idx, 'Giran', 1,
            [[9103 + idx, row.selfId, 0, row.amount, 10, null, 0]], 1, 0, 0]])
    ];
    const scrapPrepared = await native({ ...bState, adena: 200000, inventory: scrapInventory }, {
        ...bInput,
        recipes: { recipeBook: Codec.pack([20, 374]), knownShotRecipes: [20] },
        tablePages: [{ tables: [
            { name: 'board', from: null, to: 0, full: true, rows: scrapBoardRows, removed: [], last: true },
            { name: 'market', from: null, to: 0, full: true, rows: [], removed: [], last: true }
        ] }],
        meetingRequest: { ...bReq(), token: 'shot-recipe-b-scrap' }
    });
    const scrapCert = Intent.decode(scrapPrepared.request.lines[0].certificate);
    assert.equal(scrapCert.key, 'production:22', 'scrap-crafted B crystal route certifies B-grade shot recipe');
    const scrapDepScopes = new Set(scrapPrepared.request.dependencies.map(row => Market.counterOf(row[0])));
    assert(scrapDepScopes.has(Market.counterOf(scrapRecipe.productId)),
        'scrap-crafted gear scope is registered in meeting dependencies');
    for (const row of scrapRecipe.materials) {
        assert(scrapDepScopes.has(Market.counterOf(row.selfId)),
            `scrap-craft purchased material ${row.selfId} scope is registered in meeting dependencies`);
    }
    assert(scrapPrepared.request.dependencies.length <= 40,
        'scrap-craft shot recipe fallback stays within the 40-dependency budget');
    assert.deepEqual(scrapPrepared.forbiddenLoaded, []);
    // Negative control: removing the scrap-craft materials from the board removes the B-crystal
    // source, proving the scrap-craft route above genuinely relied on those board materials.
    await assert.rejects(native({ ...bState, adena: 200000, inventory: scrapInventory }, {
        ...bInput,
        recipes: { recipeBook: Codec.pack([20, 374]), knownShotRecipes: [20] },
        tablePages: [{ tables: [
            { name: 'board', from: null, to: 0, full: true, rows: scrapBoardRows.slice(0, 2), removed: [], last: true },
            { name: 'market', from: null, to: 0, full: true, rows: [], removed: [], last: true }
        ] }],
        meetingRequest: { ...bReq(), token: 'shot-recipe-b-scrap-missing' }
    }), /trade_meeting_need_changed/, 'without scrap-craft materials on the board, shotRecipeDemand rejects');
    // Negative controls for shotRecipeDemand fallback:
    await assert.rejects(native({ ...bState, adena: 200000 }, { ...bInput, meetingRequest: bReq({ count: 2 }) }),
        /trade_meeting_need_changed/, 'shotRecipeDemand fallback rejects count !== 1');
    await assert.rejects(native({ ...bState, adena: 200000 }, { ...bInput, meetingRequest: bReq({ enchant: 1 }) }),
        /trade_meeting_need_changed/, 'shotRecipeDemand fallback rejects enchant !== 0');
    await assert.rejects(native({ ...bState, adena: 200000 }, { ...bInput, meetingRequest: bReq({ price: 5000000 }) }),
        /trade_meeting_need_changed|trade_meeting_funding/, 'shotRecipeDemand fallback rejects price above profitable purchaseCap');
    await assert.rejects(native({ ...bState, adena: 200000, inventory: { ...bState.inventory,
        [recipeB.recipeItemId]: { selfId: recipeB.recipeItemId, amount: 1 } } }, { ...bInput, meetingRequest: bReq() }),
        /trade_meeting_need_changed/, 'shotRecipeDemand fallback rejects when scroll is already owned');
    await assert.rejects(native({ ...bState, adena: 200000 }, { ...bInput, recipes: null, meetingRequest: bReq() }),
        /trade_meeting_preparation_pending/, 'shotRecipeDemand fallback defers when recipe book is unknown');
    console.log('PASS native C shot setup quantity, unknown recipe meeting consent, B-grade shot recipe fallback and expired setup');
    Market.reset();
})().catch(error => { console.error(error.stack, error.meetingTrace); process.exitCode = 1; });
