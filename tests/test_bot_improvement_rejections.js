'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
require('./helpers/databaseIsolation');
const fixture = require('./helpers/isolatedSocialDatabase')('bot-improvement-rejections');
require('../src/Global');
fixture.assertConfigured(options.default);

const Data = invoke('GameServer/DataCache');
Data.init();

const DB = invoke('Database');
const Life = invoke('GameServer/Bot/Population/BotLifeState');
const Improvements = invoke('GameServer/Bot/Economy/BotImprovementService');
const Luxury = invoke('GameServer/Bot/Economy/BotLuxuryExchange');
const DecisionEvents = invoke('GameServer/Bot/AI/DecisionEvents');
const Situations = invoke('GameServer/Bot/Situations');
const Gear = invoke('GameServer/Bot/AI/BotGear');
const World = invoke('GameServer/World/World');
const FailureLog = require('../src/FailureLog');
const Native = require('./helpers/nativeMarketFixture');

const GIRAN = { locX: 83396, locY: 147904, locZ: -3400 };
const tpl = (selfId) => Data.items.find((row) => row.selfId === selfId);

async function seedColdBot(id, { classId = 54, race = 4, level = 33, extraItems = [], skipDefaultWeapon = false } = {}) {
    const account = `bot_imp_rej_${id}`;
    const name = `ImpRej${id}`;
    await Native.character(DB, id, name, account, GIRAN);
    await DB.execute(['UPDATE characters SET level = ?, classId = ?, race = ?, exp = ? WHERE id = ?',
        [level, classId, race, Data.experience[level - 1], id]]);
    await DB.setItem(id, { selfId: 57, name: 'Adena', amount: 30000000 });
    for (const row of Gear.planFor({ classId, level: 20 }).items) {
        if (skipDefaultWeapon && [7, 14].includes(row.slot)) continue;
        await DB.setItem(id, {
            ...row,
            amount: 1,
            equipped: true,
            enchant: 0,
            name: tpl(row.selfId).template.name
        });
    }
    for (const item of extraItems) {
        await DB.setItem(id, {
            amount: 1,
            equipped: false,
            enchant: 0,
            slot: 0,
            ...item,
            name: item.name || tpl(item.selfId).template.name
        });
    }
    return Life.upsertState({
        characterId: id,
        accountName: account,
        name,
        phase: 'cold',
        activity: 'shopping',
        level,
        exp: Data.experience[level - 1],
        adena: 30000000,
        currentRegion: 'Giran',
        loc: GIRAN,
        inventory: Life.inventorySummaryFromItems(await DB.fetchItems(id)),
        timing: {},
        vitals: { hp: 1000, maxHp: 1000, mp: 1000, maxMp: 1000 },
        stats: {
            classId,
            money: [0, 0, 0, 0],
            decisionSeq: 7,
            activityLeaf: 12345,
            wishDirty: 0,
            woken: 0,
            wishSections: { at: 1 }
        }
    }, 'bot_improvement_rejections_fixture');
}

function decisionFor(improvement) {
    return () => ({
        riskWeight: 1,
        activity: { activity: 'improving', improvement }
    });
}

function hotFixture(state, improvement) {
    const actor = {
        fetchId: () => state.characterId,
        fetchLocX: () => GIRAN.locX,
        fetchLocY: () => GIRAN.locY,
        fetchLocZ: () => GIRAN.locZ,
        isDead: () => false,
        fetchIsOnline: () => true
    };
    const statsPacket = { ...state.stats };
    const session = {
        actor,
        accountId: state.accountName,
        coldLifeState: state,
        heldEconomy: {
            state,
            statsPacket,
            network: { activity: { activity: 'improving', improvement } }
        }
    };
    const npc = {
        fetchId: () => 500000 + Number(improvement.npcId || 7097),
        fetchSelfId: () => Number(improvement.npcId || 7097),
        fetchTitle: () => '',
        fetchLocX: () => GIRAN.locX + 10,
        fetchLocY: () => GIRAN.locY,
        fetchLocZ: () => GIRAN.locZ
    };
    return { session, record: { session }, npc };
}

async function run() {
    try {
        await DB.init();
        await Life.init();

        const axeRecipe = Luxury.recipes().get(162);
        const shieldRecipe = Luxury.recipes().get(103);
        assert(axeRecipe, 'War Axe luxury exchange recipe exists');
        assert(shieldRecipe, 'Tower Shield luxury exchange recipe exists');

        for (const code of ['already_owned', 'incompatible_loadout', 'arrow_stock_limit']) {
            assert.equal(DB.refused(Error(code)), true, `Database.refused classifies ${code} as a named refusal`);
        }

        // 1. Real SQLite reproduction: luxury_exchange when bot already owns the target item -> 'already_owned'.
        const ownedState = await seedColdBot(98101, {
            extraItems: [
                { selfId: 1458, amount: 6000 },
                { selfId: 162, amount: 1, equipped: false, slot: 7 }
            ]
        });
        assert.equal(Luxury.eligible(ownedState, axeRecipe), true, 'bot passes luxury eligibility before purchase blocker');
        const ownedBagBefore = await DB.fetchItems(ownedState.characterId);
        const ownedCountBefore = DecisionEvents.rejections()['improvement:luxury_exchange:already_owned'] || 0;
        const ownedResult = await Improvements.reviewCold(ownedState, {
            decide: decisionFor({ kind: 'luxury_exchange', ...axeRecipe })
        });
        assert.equal(ownedResult.changed, false, 'already_owned resolves cleanly without changing state');
        assert.equal(ownedResult.reason, 'already_owned');
        assert.equal(ownedResult.state.stats.activityLeaf, 0, 'already_owned invalidates the held activityLeaf');
        assert.equal(Situations.woken(ownedResult.state.stats, 'build'), true, 'already_owned wakes build to re-decide');
        assert.equal(DecisionEvents.rejections()['improvement:luxury_exchange:already_owned'], ownedCountBefore + 1);
        assert.deepEqual(await DB.fetchItems(ownedState.characterId), ownedBagBefore, 'already_owned leaves physical items untouched');

        // 2. Real SQLite reproduction: luxury_exchange for a shield while wearing a 2H weapon -> 'incompatible_loadout'.
        const incompatibleState = await seedColdBot(98102, {
            level: 40,
            skipDefaultWeapon: true,
            extraItems: [
                { selfId: 93, amount: 1, equipped: true, slot: 14 },
                { selfId: 1458, amount: 1000 }
            ]
        });
        assert.equal(Luxury.eligible(incompatibleState, shieldRecipe, true), true);
        assert.equal(Life.marketPurchaseBlocker(incompatibleState, { selfId: shieldRecipe.itemId }, shieldRecipe.amount), 'incompatible_loadout');
        const incompatibleBagBefore = await DB.fetchItems(incompatibleState.characterId);
        const incompatibleCountBefore = DecisionEvents.rejections()['improvement:luxury_exchange:incompatible_loadout'] || 0;
        const incompatibleResult = await Improvements.reviewCold(incompatibleState, {
            decide: decisionFor({ kind: 'luxury_exchange', ...shieldRecipe, forCrystals: true })
        });
        assert.equal(incompatibleResult.changed, false, 'incompatible_loadout resolves cleanly without throwing a worker fault');
        assert.equal(incompatibleResult.reason, 'incompatible_loadout');
        assert.equal(incompatibleResult.state.stats.activityLeaf, 0, 'incompatible_loadout invalidates the held activityLeaf');
        assert.equal(Situations.woken(incompatibleResult.state.stats, 'build'), true, 'incompatible_loadout wakes build');
        assert.equal(DecisionEvents.rejections()['improvement:luxury_exchange:incompatible_loadout'], incompatibleCountBefore + 1);
        assert.deepEqual(await DB.fetchItems(incompatibleState.characterId), incompatibleBagBefore);

        // 3. Real SQLite reproduction: self crystallization without skill 248 -> 'invalid_bot_crystallization'.
        const crystalState = await seedColdBot(98103, {
            extraItems: [{ selfId: 626, amount: 1, equipped: false }]
        });
        const crystalBagBefore = await DB.fetchItems(crystalState.characterId);
        const crystalCountBefore = DecisionEvents.rejections()['improvement:crystallize:invalid_bot_crystallization'] || 0;
        const crystalResult = await Improvements.reviewCold(crystalState, {
            decide: decisionFor({ kind: 'crystallize', mode: 'self', sourceSelfId: 626, amount: 1 })
        });
        assert.equal(crystalResult.changed, false, 'invalid_bot_crystallization resolves cleanly without throwing a worker fault');
        assert.equal(crystalResult.reason, 'invalid_bot_crystallization');
        assert.equal(crystalResult.state.stats.activityLeaf, 0, 'invalid_bot_crystallization invalidates the held activityLeaf');
        assert.equal(Situations.woken(crystalResult.state.stats, 'build'), true, 'invalid_bot_crystallization wakes build');
        assert.equal(DecisionEvents.rejections()['improvement:crystallize:invalid_bot_crystallization'], crystalCountBefore + 1);
        assert.deepEqual(await DB.fetchItems(crystalState.characterId), crystalBagBefore);

        // 4. reviewCold handles all blocker codes cleanly (including arrow_stock_limit) and still rethrows non-refusal faults.
        const originalApply = DB.applyBotImprovement;
        try {
            const arrowState = await seedColdBot(98104);
            const arrowCountBefore = DecisionEvents.rejections()['improvement:luxury_exchange:arrow_stock_limit'] || 0;
            DB.applyBotImprovement = () => Promise.reject(Error('arrow_stock_limit'));
            const arrowResult = await Improvements.reviewCold(arrowState, {
                decide: decisionFor({ kind: 'luxury_exchange', ...axeRecipe })
            });
            assert.equal(arrowResult.changed, false);
            assert.equal(arrowResult.reason, 'arrow_stock_limit');
            assert.equal(arrowResult.state.stats.activityLeaf, 0);
            assert.equal(Situations.woken(arrowResult.state.stats, 'build'), true);
            assert.equal(DecisionEvents.rejections()['improvement:luxury_exchange:arrow_stock_limit'], arrowCountBefore + 1);

            const unexpectedErrors = [
                ['SQLITE_BUSY', Error('SQLITE_BUSY: database is locked')],
                ['TypeError', new TypeError('unexpected type failure')],
                ['economy_state_changed', Error('economy_state_changed')],
                ['invalid_bot_improvement', Error('invalid_bot_improvement')]
            ];
            for (const [index, [label, err]] of unexpectedErrors.entries()) {
                const faultState = await seedColdBot(98110 + index);
                DB.applyBotImprovement = () => Promise.reject(err);
                await assert.rejects(
                    Improvements.reviewCold(faultState, {
                        decide: decisionFor({ kind: 'luxury_exchange', ...axeRecipe })
                    }),
                    (caught) => caught === err,
                    `reviewCold must still rethrow non-refusal error (${label})`
                );
                const cached = Life.cachedState(faultState.characterId);
                assert.equal(cached.stats.activityLeaf, 12345, `rethrow (${label}) must not clear activityLeaf`);
                assert.equal(Situations.woken(cached.stats, 'build'), false, `rethrow (${label}) must not raise goal_failed`);
            }
        } finally {
            DB.applyBotImprovement = originalApply;
        }

        // 5. Real SQLite reviewHot reproduction for already_owned + all blocker/invalid codes + non-refusal negative check.
        const originalRegistered = World.registeredActorById;
        const originalFetchNpcs = World.fetchNpcsInRadius;
        const originalNotifyNearFacts = Life.notifyNearFacts;
        const notified = [];
        try {
            Life.notifyNearFacts = (session, reason) => {
                notified.push({ characterId: session.actor.fetchId(), reason });
            };
            const hotOwnedCold = await seedColdBot(98120, {
                extraItems: [
                    { selfId: 1458, amount: 6000 },
                    { selfId: 162, amount: 1, equipped: false, slot: 7 }
                ]
            });
            const hotOwned = await Life.upsertState({ ...hotOwnedCold, phase: 'hot' }, 'bot_improvement_hot_owned');
            const hotOwnedFix = hotFixture(hotOwned, { kind: 'luxury_exchange', ...axeRecipe });
            World.registeredActorById = (id) => (Number(id) === hotOwned.characterId ? hotOwnedFix.record : originalRegistered.call(World, id));
            World.fetchNpcsInRadius = () => [hotOwnedFix.npc];
            const hotOwnedBefore = DecisionEvents.rejections()['improvement:luxury_exchange:already_owned'] || 0;
            const hotOwnedBagBefore = await DB.fetchItems(hotOwned.characterId);
            await assert.rejects(
                Improvements.reviewHot(hotOwnedFix.session),
                /already_owned/,
                'real SQLite reviewHot propagates already_owned after recording session rejection'
            );
            assert.equal(DecisionEvents.rejections()['improvement:luxury_exchange:already_owned'], hotOwnedBefore + 1);
            assert.equal(hotOwnedFix.session.nearRaise?.impossible, true);
            assert(hotOwnedFix.session.nearRaise.names.some((entry) => entry.name === 'goal_failed'));
            assert.deepEqual(notified.at(-1), { characterId: hotOwned.characterId, reason: 'goal_failed' });
            assert.deepEqual(await DB.fetchItems(hotOwned.characterId), hotOwnedBagBefore);

            const hotCases = [
                { id: 98121, code: 'already_owned', improvement: { kind: 'luxury_exchange', ...axeRecipe } },
                { id: 98122, code: 'incompatible_loadout', improvement: { kind: 'luxury_exchange', ...shieldRecipe } },
                { id: 98123, code: 'arrow_stock_limit', improvement: { kind: 'luxury_exchange', ...axeRecipe } },
                { id: 98124, code: 'invalid_bot_crystallization', improvement: { kind: 'crystallize', mode: 'self', sourceSelfId: 626, amount: 1 } }
            ];
            for (const testCase of hotCases) {
                const cold = await seedColdBot(testCase.id);
                const hot = await Life.upsertState({ ...cold, phase: 'hot' }, 'bot_improvement_hot_fixture');
                const { session, record, npc } = hotFixture(hot, testCase.improvement);
                World.registeredActorById = (id) => (Number(id) === hot.characterId ? record : originalRegistered.call(World, id));
                World.fetchNpcsInRadius = () => [npc];
                const why = `improvement:${testCase.improvement.kind}:${testCase.code}`;
                const before = DecisionEvents.rejections()[why] || 0;
                DB.applyBotImprovement = () => Promise.reject(Error(testCase.code));
                await assert.rejects(
                    Improvements.reviewHot(session),
                    (caught) => caught?.message === testCase.code,
                    `reviewHot propagates ${testCase.code} after marking rejection`
                );
                assert.equal(DecisionEvents.rejections()[why], before + 1, `reviewHot records ${why} via DecisionEvents.rejectSession`);
                assert.equal(session.nearRaise?.impossible, true, `reviewHot marks session.nearRaise.impossible for ${testCase.code}`);
                assert(session.nearRaise.names.some((entry) => entry.name === 'goal_failed'),
                    `reviewHot raises goal_failed for ${testCase.code}`);
                assert.deepEqual(notified.at(-1), { characterId: hot.characterId, reason: 'goal_failed' });
            }

            const hotFaultBase = await seedColdBot(98125);
            const hotFaultState = await Life.upsertState({ ...hotFaultBase, phase: 'hot' }, 'bot_improvement_hot_fault');
            const { session: faultSession, record: faultRecord, npc: faultNpc } = hotFixture(
                hotFaultState,
                { kind: 'luxury_exchange', ...axeRecipe }
            );
            World.registeredActorById = (id) => (Number(id) === hotFaultState.characterId ? faultRecord : originalRegistered.call(World, id));
            World.fetchNpcsInRadius = () => [faultNpc];
            const notifiedCountBeforeFault = notified.length;
            const busyError = Error('SQLITE_BUSY: database is locked');
            DB.applyBotImprovement = () => Promise.reject(busyError);
            await assert.rejects(
                Improvements.reviewHot(faultSession),
                (caught) => caught === busyError,
                'reviewHot rethrows unexpected DB fault'
            );
            assert.equal(faultSession.nearRaise, undefined, 'reviewHot must not call rejectSession on unexpected DB fault');
            assert.equal(notified.length, notifiedCountBeforeFault, 'reviewHot must not notify near facts on unexpected DB fault');
            assert.equal(FailureLog.snapshot(), null, 'no swallowed failures during rejection tests');
        } finally {
            DB.applyBotImprovement = originalApply;
            World.registeredActorById = originalRegistered;
            World.fetchNpcsInRadius = originalFetchNpcs;
            Life.notifyNearFacts = originalNotifyNearFacts;
        }

        console.log('PASS BotImprovementService rejects luxury purchase blockers and invalid crystallization cleanly in cold and hot paths');
    } finally {
        await DB.close();
        fs.rmSync(fixture.directory, { recursive: true, force: true });
    }
}

run().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
