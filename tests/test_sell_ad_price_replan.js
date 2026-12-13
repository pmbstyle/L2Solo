'use strict';
const assert = require('node:assert/strict');
require('./helpers/databaseIsolation');
const { createWorld, Database } = require('./helpers/c4QuestHarness');
const Life = invoke('GameServer/Bot/Population/BotLifeState');
const Afk = invoke('GameServer/AfkTrade/AfkTradeService');
const Market = invoke('GameServer/Bot/Economy/ColdMarketService');
const Opportunity = invoke('GameServer/Bot/Economy/MarketOpportunity');
const Coordinator = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
// A refused or missed purchase raises its failure on the row (DecisionEvents.raiseOn).
const Events = invoke('GameServer/Bot/AI/DecisionEvents');
const Refusals = require('../src/GameServer/Bot/Economy/MeetingPriceRefusals');
const Errands = require('../src/GameServer/Bot/Population/CombinedErrandPolicy');
const ids = [744601, 744602, 744603, 744604, 744605, 744606, 744607],
    [buyer, errandBuyer, seller, raceBuyer, remoteSeller, partialSeller, partialBuyer] = ids;
const humanBuyer = 744608;
const itemId = 1867, point = { locX: 83396, locY: 147904, locZ: -3400 };
const dion = { locX: 17000, locY: 145000, locZ: -3000 };

(async () => {
    const world = await createWorld([...ids, humanBuyer].map(id => ({ id, level: 50 })), 'sell-price-replan');
    const previous = { bestOffer: Opportunity.bestOffer, decided: Coordinator.economyDecisions.decided,
        refresh: Events.raiseOn, offerOf: Afk.offerOf };
    try {
        await Database.createAccount('bot_price_replan', 'fixture');
        await Database.execute(['UPDATE characters SET username=? WHERE id IN (?,?,?,?,?,?,?)', ['bot_price_replan', ...ids]]);
        await Life.init();
        for (const id of ids) {
            await Database.setItem(id, { selfId: 57, amount: 1000000, slot: 0 });
            if ([seller, remoteSeller, partialSeller].includes(id)) await Database.setItem(id, { selfId: itemId, amount: 10, slot: 0 });
            await Life.upsertState({ characterId: id, accountName: 'bot_price_replan', name: `Buyer${id}`,
                phase: 'cold', activity: 'shopping', level: 50, adena: 1000000,
                currentRegion: id === remoteSeller ? 'Dion' : 'Giran', loc: id === remoteSeller ? dion : point,
                vitals: { hp: 1000, maxHp: 1000, mp: 1000, maxMp: 1000 }, timing: {},
                inventory: Life.inventorySummaryFromItems(await Database.fetchItems(id)),
                stats: { classId: 0, money: [1000, .001, 0, 0], ...(id === buyer ? {
                    equipmentPlan: { status: 'active', strategy: 'market', target: { selfId: itemId, slot: 7 } }
                } : {}) } }, 'price_replan_fixture');
        }
        await Database.replaceBoardRecords(seller, 'sell_ad', [{ storeType: 1, town: 'Giran', title: 'Expensive', ...point,
            lines: [{ selfId: itemId, count: 10, price: 100, stackable: true }] }], { expected: {} });
        await Afk.init();
        const ad = Afk.ownerRecords(seller).find(row => row.kind === 'sell_ad');
        const remoteItem = (await Database.fetchItems(remoteSeller)).find(row => row.selfId === itemId);
        const remote = await Afk.publishBot(remoteSeller, { kind: 'shop', storeType: 1, town: 'Dion', title: 'Cheaper', ...dion,
            lines: [{ objectId: remoteItem.id, selfId: itemId, name: 'Animal Skin', count: 10, price: 90, stackable: true }] });
        const line = () => Afk.boardIndex().records.get(ad.id)[0];
        const remember = state => Refusals.remember(state, Afk.boardIndex(), { actorA: state.characterId, actorB: seller,
            lines: [{ payer: 0, adId: ad.id, adRevision: ad.revision, selfId: itemId, count: 1, price: 100 }] },
        { selfId: itemId, enchant: 0, units: 1, cost: 100 }, () => true, { fundingDominance: true });

        const goal = { type: 'upgrade_gear', target: { itemId, amount: 1, adena: 100 },
            plan: { expectedBenefit: 'market_search_for_gear', marketTown: 'Giran', valueRate: .01 } };
        const buyerState = Life.cachedState(buyer);
        const offer = Afk.offerOf(line());
        Opportunity.bestOffer = () => offer;
        Coordinator.economyDecisions.decided = () => null;
        const refreshed = [];
        Events.raiseOn = async id => { refreshed.push(id); return Life.cachedState(id); };
        remember(buyerState);
        const gear = await Market.tryPurchase(buyerState, goal);
        assert.equal(gear.purchased, false);
        assert.equal(gear.state.stats.equipmentPlan?.target?.selfId, itemId, 'the equipment plan survives');
        assert(refreshed.includes(buyer), 'the buyer requests a new economic decision');
        assert.equal((await Database.fetchItems(buyer)).some(row => row.selfId === itemId), false);
        Opportunity.bestOffer = previous.bestOffer;
        const gearAgain = await Market.tryPurchase(Life.cachedState(buyer), goal);
        assert.equal(gearAgain.reason, 'trade_meeting_purchase_price_changed',
            'the real offer search also skips the refused quote without completing the goal');

        const errand = { selfId: itemId, amount: 1, town: 'Giran', money: 1000000, maxPrice: 100,
            purpose: 'craft_input', tag: [-5], r: .01, at: Date.now() };
        const arrived = await Life.upsertState(Errands.withPending(Life.cachedState(errandBuyer), [errand]), 'price_errand');
        remember(arrived);
        const local = Market.planPurchase(arrived, itemId, 1, { towns: ['Giran'], money: 1000000, npc: false, cost: () => 0 });
        assert.equal(local, null, 'an exact refused quote is excluded during local planning');
        const otherQty = Market.planPurchase(arrived, itemId, 2, { towns: ['Giran'], money: 1000000, npc: false, cost: () => 0 });
        assert.equal(otherQty?.units, 2, 'a refusal for one unit does not reject a different fill');
        Afk.boardIndex().put({ id: 999304, ownerId: 999305, storeType: 1, kind: 'shop', custodyPolicy: 0,
            town: 'Giran', revision: 1, lines: [{ lineId: 999306, selfId: itemId, count: 1, price: 90 }] });
        const mixed = Market.planPurchase(arrived, itemId, 2, { towns: ['Giran'], money: 1000000, npc: false, cost: () => 0 });
        assert.equal(mixed?.units, 1, 'after one cheaper unit, the exact refused one-unit remainder is skipped');
        assert.equal(mixed.lines[0].line.recordId, 999304);
        Afk.boardIndex().remove(999304);
        const alternate = Market.planPurchase(arrived, itemId, 1, { towns: ['Giran', 'Dion'], money: 1000000, npc: false, cost: () => 0 });
        assert.equal(alternate?.town, 'Dion', 'the cheaper available source in another city remains selectable');
        const result = await Market.tryPurchase(arrived, { type: 'market_errand', status: 'active' });
        assert.equal(result.purchased, false);
        assert.equal(Errands.pending(result.state).length, 0, 'the obsolete town-bound errand returns to its originating job');
        assert.equal((await Database.fetchItems(errandBuyer)).some(row => row.selfId === itemId), false);
        assert(refreshed.includes(errandBuyer), 'a refused errand also asks the worker to replan');
        const afterReplan = Market.planPurchase(result.state, itemId, 1,
            { towns: ['Giran', 'Dion'], money: 1000000, npc: false, cost: () => 0 });
        assert.equal(afterReplan?.lines[0].line.recordId, remote.id, 'the released job can pick the real alternative');
        const newErrand = { ...errand, town: 'Dion', at: Date.now() };
        const atAlternative = await Life.upsertState({ ...Errands.withPending(result.state, [newErrand]),
            currentRegion: 'Dion', loc: dion, activity: 'shopping' }, 'price_alternative_arrival');
        const purchased = await Market.tryPurchase(atAlternative, { type: 'market_errand', status: 'active' });
        assert.equal(purchased.units, 1, 'the replanned job can complete the actual backed purchase');
        assert.equal((await Database.fetchItems(errandBuyer)).find(row => row.selfId === itemId)?.amount, 1);

        const race = await Life.upsertState(Errands.withPending(Life.cachedState(raceBuyer), [errand]), 'price_errand_race');
        let injected = false;
        Afk.offerOf = function (row, ...args) {
            if (!injected && row.recordId === ad.id) { injected = true; remember(Life.cachedState(raceBuyer)); }
            return previous.offerOf.call(this, row, ...args);
        };
        const raced = await Market.tryPurchase(race, { type: 'market_errand', status: 'active' });
        assert(injected, 'the refusal arrives after the errand plan was selected');
        assert.equal(raced.purchased, false);
        assert.equal(Errands.pending(raced.state).length, 0, 'a late refusal also releases the stale errand');
        assert(refreshed.includes(raceBuyer), 'the late refusal triggers a fresh decision');


        // One backed line succeeds before the second line's late refusal.
        // Preserve the real delivery and any unrelated pending errand.
        Afk.offerOf = previous.offerOf;
        const partialStock = (await Database.fetchItems(partialSeller)).find(row => row.selfId === itemId);
        await Afk.publishBot(partialSeller, { kind: 'shop', storeType: 1, town: 'Giran', title: 'Partial', ...point,
            lines: [{ objectId: partialStock.id, selfId: itemId, name: 'Animal Skin', count: 1, price: 90, stackable: true }] });
        const otherErrand = { ...errand, selfId: 1868, amount: 3, town: 'Dion', at: Date.now() };
        const partialState = await Life.upsertState(Errands.withPending(Life.cachedState(partialBuyer),
            [{ ...errand, amount: 2 }, otherErrand]), 'price_partial_race');
        let partialInjected = false;
        Afk.offerOf = function (row, ...args) {
            if (!partialInjected && row.recordId === ad.id) { partialInjected = true; remember(Life.cachedState(partialBuyer)); }
            return previous.offerOf.call(this, row, ...args);
        };
        const partial = await Market.tryPurchase(partialState, { type: 'market_errand', status: 'active' });
        assert(partialInjected, 'the refused second line arrives after the partial physical purchase');
        assert.equal(partial.units, 1);
        assert.equal((await Database.fetchItems(partialBuyer)).find(row => row.selfId === itemId)?.amount, 1);
        assert.equal((await Database.fetchItems(partialBuyer)).find(row => row.selfId === 57)?.amount, 1000000 - 90);
        assert.deepEqual(Errands.pending(partial.state).map(row => row.selfId), [1868], 'only the refused errand is removed');
        assert(refreshed.includes(partialBuyer));

        // Refusal memory & goal_failed for trade_meeting_funding and trade_meeting_need_changed
        // on conditional sell_ad preparations, plus un-freed ownEscrow funding guard.
        const Meetings = invoke('GameServer/AfkTrade/TradeMeetingService');
        const GearMarks = require('../src/GameServer/Bot/AI/GearMarks');
        assert.equal(GearMarks.quoteRefused('trade_meeting_funding'), true, 'trade_meeting_funding is a quote funding refusal');
        assert.equal(GearMarks.buyRefusal(Error('trade_meeting_funding')), 'funding');
        const prevPrepare = Coordinator.requestMeetingPreparation;
        const settle = () => new Promise(resolve => setTimeout(resolve, 40));
        try {
            // Un-freed ownEscrow must not let upgrade_gear stage an underfunded conditional sell_ad.
            const BotMarket = invoke('GameServer/Bot/Economy/BotAfkMarketService');
            const prevEscrow = BotMarket.buyOrderEscrow;
            const stageCalls = [];
            Coordinator.requestMeetingPreparation = () => { stageCalls.push(1); return new Promise(() => {}); };
            BotMarket.buyOrderEscrow = () => 500000;
            try {
                const underfundedState = { ...Life.cachedState(buyer), adena: 50,
                    stats: { ...Life.cachedState(buyer).stats, money: [1000, .001, 0, 0] } };
                const shortGoal = { type: 'upgrade_gear', target: { itemId, amount: 1, adena: 100 },
                    plan: { expectedBenefit: 'market_search_for_gear', marketTown: 'Giran', valueRate: .01 } };
                const shortRes = await Market.tryPurchase(underfundedState, shortGoal);
                assert.equal(shortRes.purchased, false);
                assert.equal(shortRes.reason, 'funding_short', 'un-freed ownEscrow never stages an underfunded meeting');
                assert.equal(stageCalls.length, 0, 'zero meetings staged when physical wallet is short');
            } finally { BotMarket.buyOrderEscrow = prevEscrow; }

            // Conditional sell_ad rejected with trade_meeting_funding raises goal_failed, retires stale
            // errand, and records a per-bot/per-record refusal so Pass 2 skips it while allowing another shop.
            Refusals.clear();
            const testNeedOrFunding = async (errorCode) => {
                Refusals.clear();
                let stagedCount = 0;
                const rejects = new Map();
                Coordinator.requestMeetingPreparation = id => {
                    stagedCount++;
                    return new Promise((_resolve, reject) => rejects.set(Number(id), reject));
                };
                const err = { selfId: itemId, amount: 1, town: 'Giran', money: 1000000, maxPrice: 100,
                    purpose: 'craft_input', tag: [-5], r: .01, at: Date.now() };
                const startState = await Life.upsertState({
                    ...Errands.withPending(Life.cachedState(buyer), [err]),
                    activity: 'shopping', currentRegion: 'Giran', adena: 1000000
                }, `refusal_${errorCode}`);
                refreshed.length = 0;
                const stagedRes = await Market.tryPurchase(startState, { type: 'market_errand', status: 'active' });
                assert.equal(stagedRes.pending, true, `${errorCode}: pass 1 stages the conditional sell_ad`);
                assert.equal(stagedCount, 2, `${errorCode}: both bots enter meeting preparation`);
                assert.equal(typeof rejects.get(buyer), 'function', `${errorCode}: buyer entered preparation`);
                rejects.get(buyer)(Error(errorCode));
                for (let i = 0; i < 20 && (Meetings.hasPreparation(buyer) || !refreshed.includes(buyer)); i++) await settle();
                assert.equal(Meetings.hasPreparation(buyer), false, `${errorCode}: failed preparation is discarded`);
                assert(refreshed.includes(buyer), `${errorCode}: raises goal_failed on buyer`);
                assert.equal(Errands.pending(Life.cachedState(buyer)).length, 0, `${errorCode}: retires stale town errand`);
                // Pass 2: same refused conditional sell_ad is skipped (no re-staging loop!).
                const beforePass2 = stagedCount;
                const pass2 = await Market.tryPurchase(Life.cachedState(buyer),
                    { type: 'upgrade_gear', target: { itemId, amount: 1, adena: 100 },
                        plan: { expectedBenefit: 'market_search_for_gear', marketTown: 'Giran', valueRate: .01 } });
                assert.equal(stagedCount, beforePass2, `${errorCode}: pass 2 does not re-stage the refused sell_ad`);
                assert.equal(pass2.pending, undefined);
                // Positive control: a dearer backed shop (price 101 > refused sell_ad price 100) in
                // the same town is still bought on Pass 2 while the cheaper refused sell_ad stays skipped.
                const backedItem = (await Database.fetchItems(partialSeller)).find(row => row.selfId === itemId);
                const backedShop = await Afk.publishBot(partialSeller, { kind: 'shop', storeType: 1, town: 'Giran',
                    title: 'BackedFallback', ...point,
                    lines: [{ objectId: backedItem.id, selfId: itemId, name: 'Animal Skin', count: 1, price: 101, stackable: true }] });
                try {
                    const boughtAlt = await Market.tryPurchase(Life.cachedState(buyer),
                        { type: 'upgrade_gear', target: { itemId, amount: 1, adena: 105 },
                            plan: { expectedBenefit: 'market_search_for_gear', marketTown: 'Giran', valueRate: .01 } });
                    assert.equal(boughtAlt.purchased, true, `${errorCode}: positive control buys unrefused backed shop`);
                    assert.equal(boughtAlt.spent, 101, `${errorCode}: bought the dearer backed shop, skipping the refused cheaper sell_ad`);
                    assert.equal(stagedCount, beforePass2, `${errorCode}: backed shop needs no meeting`);
                } finally {
                    await Afk.stop(partialSeller).catch(() => {});
                    Afk.boardIndex().remove(backedShop.id);
                    await Database.setItem(partialSeller, { selfId: itemId, amount: 10, slot: 0 });
                }
            };
            // Remove partialSeller's earlier Giran shop before running the two refusal cases.
            await Afk.stop(partialSeller).catch(() => {});
            await Database.setItem(partialSeller, { selfId: itemId, amount: 10, slot: 0 });
            await testNeedOrFunding('trade_meeting_funding');
            await testNeedOrFunding('trade_meeting_need_changed');

            // Seller-attributed trade_meeting_funding records refusal to skip the broke seller
            // without retiring the cold buyer's valid errand or raising goal_failed.
            Refusals.clear();
            let sellerStageCount = 0;
            const sellerRejects = new Map();
            Coordinator.requestMeetingPreparation = id => {
                sellerStageCount++;
                return new Promise((_resolve, reject) => sellerRejects.set(Number(id), reject));
            };
            const keptErrand = { selfId: itemId, amount: 1, town: 'Giran', money: 1000000, maxPrice: 100,
                purpose: 'craft_input', tag: [-5], r: .01, at: Date.now() };
            const sellerFailStart = await Life.upsertState({
                ...Errands.withPending(Life.cachedState(buyer), [keptErrand]),
                activity: 'shopping', currentRegion: 'Giran', adena: 1000000
            }, 'refusal_seller_funding');
            refreshed.length = 0;
            const sellerStaged = await Market.tryPurchase(sellerFailStart, { type: 'market_errand', status: 'active' });
            assert.equal(sellerStaged.pending, true, 'seller funding case: pass 1 stages conditional sell_ad');
            assert.equal(typeof sellerRejects.get(seller), 'function', 'seller entered meeting preparation');
            sellerRejects.get(seller)(Error('trade_meeting_funding'));
            for (let i = 0; i < 20 && Meetings.hasPreparation(buyer); i++) await settle();
            await settle();
            assert.equal(Meetings.hasPreparation(buyer), false, 'seller funding failure discards staged preparation');
            assert.equal(refreshed.includes(buyer), false, 'seller funding failure does not raise goal_failed on buyer');
            assert.equal(Errands.pending(Life.cachedState(buyer)).length, 1, 'seller funding failure preserves buyer errand');
            const beforeSellerPass2 = sellerStageCount;
            const sellerPass2 = await Market.tryPurchase(Life.cachedState(buyer),
                { type: 'upgrade_gear', target: { itemId, amount: 1, adena: 100 },
                    plan: { expectedBenefit: 'market_search_for_gear', marketTown: 'Giran', valueRate: .01 } });
            assert.equal(sellerStageCount, beforeSellerPass2, 'buyer skips the broke seller ad on pass 2');
            assert.equal(sellerPass2.pending, undefined);

            // Human-player buyer (phase !== 'cold') never triggers bot refusal memory or purchaseNeedChanged.
            const World = invoke('GameServer/World/World');
            const prevRegistered = World.registeredActorById;
            await Database.execute(['UPDATE characters SET username=? WHERE id=?', ['bot_price_replan', humanBuyer]]);
            await Database.setItem(humanBuyer, { selfId: 57, amount: 1000000, slot: 0 });
            const prevRemember = Refusals.rememberRefusal, prevRetire = Life.retireMarketErrand;
            let humanRememberCalls = 0, humanRetireCalls = 0;
            World.registeredActorById = id => Number(id) === humanBuyer
                ? { session: { actor: { fetchLocX: () => point.locX, fetchLocY: () => point.locY,
                    fetchLocZ: () => point.locZ, isDead: () => false } } }
                : prevRegistered.call(World, id);
            Refusals.rememberRefusal = (...args) => { humanRememberCalls++; return prevRemember.apply(Refusals, args); };
            Life.retireMarketErrand = (...args) => { humanRetireCalls++; return prevRetire.apply(Life, args); };
            try {
                refreshed.length = 0;
                Coordinator.requestMeetingPreparation = () => {
                    const err = Error('trade_meeting_funding');
                    err.actorId = humanBuyer;
                    return Promise.reject(err);
                };
                await Meetings.prepareTrade(humanBuyer, { shopId: ad.id }, itemId, 1);
                for (let i = 0; i < 20 && Meetings.hasPreparation(humanBuyer); i++) await settle();
                await settle();
                assert.equal(Meetings.hasPreparation(humanBuyer), false, 'human meeting preparation discarded on funding failure');
                assert.equal(humanRememberCalls, 0, 'human buyer does not record bot meeting refusals');
                assert.equal(humanRetireCalls, 0, 'human buyer never calls retireMarketErrand');
                assert.equal(refreshed.includes(humanBuyer), false, 'human buyer never raises goal_failed');
            } finally {
                World.registeredActorById = prevRegistered;
                Refusals.rememberRefusal = prevRemember;
                Life.retireMarketErrand = prevRetire;
            }

            // Regression: buyer-attributed trade_meeting_funding on conditional buy_ad (storeType === 3)
            // withdraws the unfunded buy_ad, whereas seller-attributed trade_meeting_funding keeps it.
            {
                const created = await Database.replaceBoardRecords(buyer, 'buy_ad', [{
                    storeType: 3, town: 'Giran', title: 'UnfundedWtb', ...point,
                    lines: [{ selfId: itemId, name: 'Animal Skin', count: 1, price: 100, stackable: true,
                        intent: { itemId, amount: 1, price: 100, key: `resale:${itemId}`, recipeId: 0, valueHours: 1, valueRate: 1 },
                        pricing: { price: 100, worth: 100, rival: 0, seenCounter: 0, seenItem: 0, seenFills: 0 } }]
                }], { expected: {} });
                const wtb = created.opened[0];
                for (const row of Object.values(created.coldLifeRows || {})) Life.acceptLifecycleRow(row);
                await Life.reloadRow(buyer);
                await Life.reloadRow(seller);
                Afk.refreshRecord(wtb);
                // Negative control: seller-attributed trade_meeting_funding keeps the buy_ad active.
                Coordinator.requestMeetingPreparation = id => {
                    if (Number(id) === seller) {
                        const err = Error('trade_meeting_funding');
                        err.actorId = seller;
                        return Promise.reject(err);
                    }
                    return new Promise(() => {});
                };
                await Meetings.prepareTrade(seller, { shopId: wtb.id }, itemId, 1);
                for (let i = 0; i < 20 && Meetings.hasPreparation(buyer); i++) await settle();
                await settle();
                assert(Afk.boardIndex().records.get(wtb.id)?.length > 0,
                    'negative control: seller-attributed trade_meeting_funding must NOT withdraw buyer buy_ad');

                // Positive control: buyer-attributed trade_meeting_funding withdraws the unfunded buy_ad.
                Coordinator.requestMeetingPreparation = id => {
                    if (Number(id) === buyer) {
                        const err = Error('trade_meeting_funding');
                        err.actorId = buyer;
                        return Promise.reject(err);
                    }
                    return new Promise(() => {});
                };
                await Meetings.prepareTrade(seller, { shopId: wtb.id }, itemId, 1);
                for (let i = 0; i < 25 && (Meetings.hasPreparation(buyer) || (Afk.boardIndex().records.get(wtb.id)?.length || 0) > 0); i++) await settle();
                assert.equal(Afk.boardIndex().records.get(wtb.id)?.length || 0, 0,
                    'buyer-attributed trade_meeting_funding withdraws the unfunded conditional buy_ad');
            }

            // Regression: rememberPriceRefusal preserves fundingDominance proof across updatedAt and
            // same-route cold revision ticks, while rejecting a refusal after the buyer changed towns.
            {
                Refusals.clear();
                await Life.reloadRow(buyer);
                await Life.reloadRow(seller);
                const EconomyCommit = require('../src/GameServer/Bot/Economy/EconomyCommit');
                const buyerBefore = Life.cachedState(buyer);
                const route = Refusals.routeFingerprint(buyerBefore);
                const auth = EconomyCommit.authority(buyerBefore);
                const remoteLine = Afk.boardIndex().records.get(remote.id)[0];
                const evidence = {
                    purchase: { selfId: itemId, enchant: 0, units: 1, cost: 100 },
                    authority: auth,
                    route,
                    scopes: [],
                    offers: [[remote.id, remoteLine.lineId, remoteLine.revision, 1, 90]],
                    npcAllowed: true,
                    fundingDominance: true
                };
                const err = Error('trade_meeting_purchase_price_changed');
                err.actorId = buyer;
                err.priceEvidence = evidence;
                // Advance buyer's updatedAt AND cold revision while keeping same route in Giran before rejection arrives.
                let rejectBuyer = null;
                Coordinator.requestMeetingPreparation = id => Number(id) === buyer
                    ? new Promise((_res, rej) => { rejectBuyer = rej; })
                    : new Promise(() => {});
                await Meetings.prepareTrade(buyer, { shopId: ad.id }, itemId, 1);
                await Life.upsertState({ ...Life.cachedState(buyer), updatedAt: Date.now() + 5000 }, 'tick_same_route');
                rejectBuyer(err);
                for (let i = 0; i < 20 && Meetings.hasPreparation(buyer); i++) await settle();
                await settle();
                assert.equal(Refusals.rejects(line(), 1, Life.cachedState(buyer)), true,
                    'fundingDominance price refusal survives updatedAt and same-route revision bump');
                // Negative control: moving the buyer to Dion invalidates the stale route evidence.
                Refusals.clear();
                await Life.upsertState({ ...Life.cachedState(buyer), currentRegion: 'Giran', loc: point }, 'back_to_giran');
                const freshBefore = Life.cachedState(buyer);
                const movedEvidence = { ...evidence,
                    authority: EconomyCommit.authority(freshBefore),
                    route: Refusals.routeFingerprint(freshBefore) };
                const errMoved = Error('trade_meeting_purchase_price_changed');
                errMoved.actorId = buyer;
                errMoved.priceEvidence = movedEvidence;
                rejectBuyer = null;
                await Meetings.prepareTrade(buyer, { shopId: ad.id }, itemId, 1);
                await Life.upsertState({ ...Life.cachedState(buyer), currentRegion: 'Dion', loc: dion }, 'moved_town');
                rejectBuyer(errMoved);
                for (let i = 0; i < 20 && Meetings.hasPreparation(buyer); i++) await settle();
                await settle();
                assert.equal(Refusals.rejects(line(), 1, Life.cachedState(buyer)), false,
                    'negative control: changed route town does not record stale price refusal');
                await Life.upsertState({ ...Life.cachedState(buyer), currentRegion: 'Giran', loc: point }, 'restore_giran');
                Refusals.clear();
            }

            // Regression: ColdMarketService.acquire prefers a cheaper cross-town backed shop over a
            // local conditional sell_ad for non-craft buys, and skips doomed local conditional sell_ads
            // for craft buys, while keeping local conditional sell_ad when it beats cross-town backed cost.
            {
                const giranBuyer = Life.cachedState(buyer);
                const cheapDionItem = await Database.setItem(remoteSeller, { selfId: 1458, name: 'Crystal: D-Grade', amount: 300, slot: 0 });
                const cheapDionShop = await Afk.publishBot(remoteSeller, { kind: 'shop', storeType: 1, town: 'Dion', title: 'CheapDionCrys', ...dion,
                    lines: [{ objectId: Number(cheapDionItem.insertId), selfId: 1458, name: 'Crystal: D-Grade', count: 300, price: 500, stackable: true }] });
                await Database.setItem(seller, { selfId: 1458, name: 'Crystal: D-Grade', amount: 300, slot: 0 });
                const giranCrysAd = (await Database.replaceBoardRecords(seller, 'sell_ad', [
                    { storeType: 1, town: 'Giran', title: 'Expensive', ...point, lines: [{ selfId: itemId, count: 10, price: 100, stackable: true }] },
                    { storeType: 1, town: 'Giran', title: 'ExpensiveCrys', ...point, lines: [{ selfId: 1458, count: 300, price: 700, stackable: true }] }
                ], { expected: { [ad.id]: ad.revision } })).opened.find(row => row.lines.some(l => l.selfId === 1458));
                Afk.refreshRecord(giranCrysAd);
                try {
                    const nonCraft = await Market.acquire(giranBuyer, 1458, 280, {
                        npc: false, money: 500000, r: 0.01, persist: false, purpose: 'supply',
                        cost: town => town === 'Giran' ? 0 : 1000
                    });
                    assert.equal(nonCraft.plan?.town, 'Dion',
                        'non-craft acquire picks cheaper cross-town backed shop over local conditional sell_ad');
                    const craft = await Market.acquire(giranBuyer, 1458, 280, {
                        npc: false, money: 500000, r: 0.01, persist: false, purpose: 'craft_input',
                        cost: town => town === 'Giran' ? 0 : 1000
                    });
                    assert.equal(craft.plan, null,
                        'craft acquire refuses doomed local conditional sell_ad dominated by cheaper cross-town backed shop');
                    // Positive control: when trip cost makes cross-town backed shop dearer than local conditional sell_ad,
                    // acquire keeps the local Giran conditional sell_ad.
                    const keepLocal = await Market.acquire(giranBuyer, 1458, 280, {
                        npc: false, money: 500000, r: 0.01, persist: false, purpose: 'craft_input',
                        cost: town => town === 'Giran' ? 0 : 100000
                    });
                    assert.equal(keepLocal.plan?.town, 'Giran',
                        'positive control: local conditional sell_ad stays selected when cross-town backed trip is dearer');
                } finally {
                    await Afk.stop(remoteSeller).catch(() => {});
                    Afk.boardIndex().remove(cheapDionShop.id);
                    Afk.boardIndex().remove(giranCrysAd.id);
                }
            }
        } finally { Coordinator.requestMeetingPreparation = prevPrepare; }
        console.log('PASS rejected seller ad preserves an equipment goal and releases the obsolete market errand');
    } finally {
        Opportunity.bestOffer = previous.bestOffer; Coordinator.economyDecisions.decided = previous.decided;
        Events.raiseOn = previous.refresh; Afk.offerOf = previous.offerOf;
        Refusals.clear(); Afk._resetForTests(); await world.close();
    }
})().catch(error => { console.error(error.stack); process.exitCode = 1; });
