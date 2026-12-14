'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
process.env.L2NODE_PROGRESSION_RATE = 'x50';
const isolated = require('./helpers/isolatedSocialDatabase')('clan-equipment-routes');
require('../src/Global');
isolated.assertConfigured(options.default);
try {
    const Data = invoke('GameServer/DataCache');
    Data.init();
    const Gear = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
    const Life = invoke('GameServer/Bot/Population/BotLifeState');
    const Kits = invoke('GameServer/Bot/AI/BotGear');
    const Catalog = invoke('GameServer/RaidBoss/RaidBossSourceCatalog');
    const { planForMember } = require('../src/GameServer/Clan/ClanEquipmentPlanner');
    const inventory = Life.inventorySummaryFromItems(Kits.planFor({ classId: 36, level: 40 }).items);
    const member = { characterId: 7000001, classId: 36, level: 55, phase: 'cold', adena: 0,
        inventory, stats: { classId: 36 } };
    const raid = { ...Catalog.findById('raid:10050'), raidRosterSize: 9,
        raidEstimate: { fightSeconds: 120, preparationSeconds: 90, recoverySeconds: 60, successChance: 0.9 } };
    const raidSource = { npcId: 10050, npcLevel: 51, spotId: raid.id, expectedYield: 1,
        sourceKind: 'raid', raidBoss: true, raidRosterSize: 9, raidEstimate: raid.raidEstimate };
    const ordinary = { npcId: 1245, npcLevel: 50, spotId: 'ordinary', expectedYield: 0.0001 };
    assert(Gear.soloSafeForSource(member, ordinary));
    assert(Gear.sourceEffort(raidSource, member) < Gear.sourceEffort(ordinary, member));
    assert.equal(Gear.bestSourceForState([raidSource, ordinary], member), ordinary,
        'personal planning retains the safe solo preference');
    assert.equal(Gear.bestSourceForState([raidSource, ordinary], member, { clanCrafting: true }), raidSource,
        'a clan compares the admitted roster cost with the solo route instead of discarding raids');

    // A low grid average cannot hide the actual dropper's level (66).
    const tooHigh = { id: 'high-farm', avgLevel: 45,
        npcEntries: [{ selfId: 707, name: 'Lord Ishka', count: 1 }] };
    const plan = planForMember(member, [tooHigh, raid], [], { craftRecipes: [], allowedRecipeIds: [],
        allowRaidSources: true, maxExpectedKills: 1500 });
    assert.equal(plan.status, 'active', JSON.stringify(plan));
    assert.equal(plan.next.raidBoss, true, JSON.stringify(plan));
    assert([2384, 2388, 2390].includes(plan.target.selfId),
        'an attainable missing armour slot competes with the inaccessible next-grade weapon');
    assert.equal(Gear.acquisitionTargetAllowed(member, plan), true);

    const PartyPolicy = require('../src/GameServer/Bot/Population/ClanEquipmentPartyPolicy');
    const robePlan = { status: 'active', strategy: 'direct_drop', grade: 'c',
        rateModelVersion: Gear.RATE_MODEL_VERSION, rateProfileSignature: Gear.rateProfileSignature(),
        target: { selfId: 440, name: 'Robe of Seal', slot: 15 },
        next: { spotId: 'lilim-test', npcId: 1175, itemId: 440, kind: 'spoil' } };
    const mage = { characterId: 7000002, classId: 27, level: 45, phase: 'cold', adena: 0,
        inventory: Life.inventorySummaryFromItems(Kits.planFor({ classId: 27, level: 40 }).items),
        stats: { classId: 27, equipmentPlan: robePlan } };
    const butcherSpot = { id: 'lilim-test', avgLevel: 48, npcEntries: [{ selfId: 1175, count: 1 }] };
    const spoilOptions = level => ({ craftRecipes: [], allowedRecipeIds: [], spoilCapable: true,
        spoilProviders: PartyPolicy.spoilProvidersFor([{ classId: 55, level, stats: { classId: 55 } }]) });
    assert.notEqual(planForMember(mage, [butcherSpot], [], spoilOptions(40)).next?.kind, 'spoil',
        'a level-40 clan spoiler cannot unlock the level-48 Lilim Butcher route');
    assert.equal(planForMember(mage, [butcherSpot], [], spoilOptions(43)).next?.kind, 'spoil',
        'the same route becomes executable when its spoiler reaches the clan source level limit');
    const Equipment = invoke('GameServer/Clan/ClanEquipmentService');
    const lowSpoiler = { characterId: 7000003, classId: 55, level: 40, phase: 'cold', stats: { classId: 55,
        coldCombat: { skillSource: 'database', skills: [{ selfId: 254, level: 5 }, { selfId: 42, level: 1 }] } } };
    assert.deepEqual(Equipment.equipmentRoster({ id: 7, members: [mage, lowSpoiler] }, mage, null, robePlan), [],
        'an unexecutable spoil roster must not reserve only the beneficiary');

    const recipe = invoke('GameServer/Items/C4RecipeItems').resolveByRecipeId(366);
    const normalSpots = Data.npcs.filter(npc => npc.template?.level >= 40 && npc.template?.level <= 60
        && Gear.isBotEligibleSourceNpcId(npc.selfId)).map(npc => ({ id: `npc:${npc.selfId}`,
        avgLevel: npc.template.level, npcEntries: [{ selfId: npc.selfId, name: npc.template.name, count: 1 }] }));
    const routeOptions = { clanCrafting: true, allowRaidSources: true, wishTargetId: 2390,
        craftRecipes: [recipe], allowedRecipeIds: new Set([recipe.recipeId]), findMarketOffer: () => null };
    const supplied = { ...member, inventory: { ...inventory, ...Object.fromEntries([4046, 1459, 2132].map(selfId => {
        const amount = recipe.materials.find(row => row.selfId === selfId).amount;
        return [selfId, { selfId, amount }];
    })) } };
    const craft = Gear.planFor(supplied, { ...routeOptions, spots: normalSpots });
    assert.equal(craft.strategy, 'craft', JSON.stringify(craft));
    assert(Number.isFinite(craft.expectedEffort) && craft.expectedEffort > 0);
    const alternate = invoke('GameServer/Items/C4RecipeItems').resolveVariantsByProductId(recipe.productId)
        .find(row => row.recipeId !== recipe.recipeId);
    assert(alternate, 'the B armour has a second native recipe variant');
    const stale = { ...supplied, stats: { ...supplied.stats, equipmentPlan: { ...craft,
        recipeId: alternate.recipeId, target: { selfId: 2390, slot: 15 } } } };
    const corrected = planForMember(stale, normalSpots, [], { throwOnError: true,
        strategicTarget: { itemId: 2390, slot: 15 }, craftRecipes: [recipe], allowedRecipeIds: [recipe.recipeId] });
    assert.equal(corrected.target?.selfId, 2390, 'an unavailable recipe variant keeps the equipment goal');
    assert.equal(corrected.recipeId, recipe.recipeId, 'the clan chooses the offered recipe variant');
    const stationFirst = planForMember(stale, normalSpots, [], { throwOnError: true,
        strategicTarget: { itemId: 2390, slot: 15 }, craftRecipes: [recipe, alternate],
        allowedRecipeIds: [recipe.recipeId, alternate.recipeId],
        craftProviders: { [alternate.recipeId]: { characterId: 7000002, known: false } } });
    assert.equal(stationFirst.recipeId, recipe.recipeId,
        'a station recipe wins over an unlearned clan recipe even when both are technically available');
    const compared = Gear.planFor(supplied, { ...routeOptions, spots: [...normalSpots, raid] });
    assert.equal(compared.strategy, 'direct_drop', JSON.stringify(compared));
    assert.equal(compared.next.raidBoss, true);
    assert(compared.expectedEffort < craft.expectedEffort,
        'finite B crafting must not hide a cheaper admitted raid');
    const costlyRaid = { ...raid, raidEstimate: { ...raid.raidEstimate, fightSeconds: 3600, successChance: 0.1 } };
    const economical = Gear.planFor(supplied, { ...routeOptions, spots: [...normalSpots, costlyRaid] });
    assert.equal(economical.strategy, 'craft', 'an expensive raid must lose the same cost comparison');

    // Wave 12A: native bestDirectSourceForItem handles empty sourceCache, honors pre-populated
    // sourceCache entries, runs natively for spoilProviders + allowRaidSources on non-raid-spoil
    // items, delegates synthetic raid-spoil entries to JS, and leaves frozen caller options untouched.
    const PlannerNative = require('../src/GameServer/Bot/AI/GearAcquisitionPlannerNative');
    const providers43 = PartyPolicy.spoilProvidersFor([{ classId: 55, level: 43, stats: { classId: 55 } }]);
    const spoilAllowed43 = Object.assign(
        src => PartyPolicy.spoilSourceAllowed(providers43, src),
        { __spoilProviders: providers43 }
    );
    const mixedSpots = [butcherSpot, raid];
    const nativeWithEmptyCache = PlannerNative.bestDirectSourceForItem(Gear, 440, mixedSpots, mage, {
        clanCrafting: true, spoilCapable: true, allowRaidSources: true,
        spoilProviders: providers43, sourceAllowed: spoilAllowed43, sourceCache: new Map()
    });
    assert.equal(nativeWithEmptyCache?.kind, 'spoil',
        'native path runs with empty sourceCache + spoilProviders + allowRaidSources when item has no raid spoil');
    const prePopulatedCache = new Map([['440:45:1:1', []]]);
    assert.strictEqual(
        PlannerNative.bestDirectSourceForItem(Gear, 440, mixedSpots, mage, {
            clanCrafting: true, spoilCapable: true, allowRaidSources: true,
            spoilProviders: providers43, sourceAllowed: spoilAllowed43, sourceCache: prePopulatedCache
        }),
        undefined,
        'pre-populated sourceCache key delegates cleanly to JS sourceForItem'
    );
    const syntheticRaidSpoilSpot = { ...butcherSpot, id: 'raid-spoil-synthetic', raidBoss: true };
    const butcherReward = Data.npcRewards.find(r => Number(r.selfId) === 1175);
    const raidSpoilEntries = new Map([[440, [{ reward: butcherReward, spot: syntheticRaidSpoilSpot, kind: 'spoil', npcLevel: 48 }]]]);
    const syntheticPlanner = { ...Gear, sourceIndexFor: () => raidSpoilEntries };
    assert.strictEqual(
        PlannerNative.bestDirectSourceForItem(syntheticPlanner, 440, [syntheticRaidSpoilSpot], mage, {
            clanCrafting: true, spoilCapable: true, allowRaidSources: true,
            spoilProviders: providers43, sourceAllowed: spoilAllowed43
        }),
        undefined,
        'synthetic spoilable raid boss delegates to JS so raidLevelAllowed stays authoritative'
    );
    const frozenOpts = Object.freeze({ ...routeOptions, spots: [...normalSpots, raid] });
    const frozenPlan = Gear.planFor(supplied, frozenOpts);
    assert.equal(frozenPlan.strategy, 'direct_drop', 'planFor with PLAN_MEMO never mutates frozen caller options');
    assert.strictEqual(PlannerNative.attachPlanMemo(frozenOpts, supplied), null,
        'attachPlanMemo returns null cleanly on non-extensible objects');

    // Raid minimum roster labor parity: undecorated & raidRosterSize: 6 raids use floor 7 (matching JS).
    const raidFloor6 = { ...Catalog.findById('raid:10050'), raidRosterSize: 6, raidEstimate: raid.raidEstimate };
    const undecoratedRaid = { ...Catalog.findById('raid:10050'), raidEstimate: raid.raidEstimate };
    delete undecoratedRaid.raidRosterSize;
    const nativeRaid6 = PlannerNative.bestDirectSourceForItem(Gear, 2390, [raidFloor6], member, {
        clanCrafting: true, allowRaidSources: true
    });
    const jsRaid6 = Gear.bestSourceForState(Gear.sourceForItem(2390, [raidFloor6], member, {
        clanCrafting: true, allowRaidSources: true
    }), member, { clanCrafting: true, allowRaidSources: true });
    assert.equal(nativeRaid6?.raidRosterSize, 7, 'native raidRosterSize enforces RAID_MIN_ROSTER_LABOR = 7');
    assert.equal(nativeRaid6?.raidRosterSize, jsRaid6?.raidRosterSize);
    const nativeUndecorated = PlannerNative.bestDirectSourceForItem(Gear, 2390, [undecoratedRaid], member, {
        clanCrafting: true, allowRaidSources: true
    });
    assert.equal(nativeUndecorated?.raidRosterSize, 7, 'undecorated raid spot enforces RAID_MIN_ROSTER_LABOR = 7');

    // PLAN_MEMO invalidates on ProgressionRates change and bypasses memoization on countHabit: true.
    const ProgressionRates = invoke('GameServer/ProgressionRates');
    const memoOpts = {
        spots: [butcherSpot], clanCrafting: true, spoilCapable: true, allowRaidSources: false,
        spoilProviders: providers43, sourceAllowed: spoilAllowed43
    };
    PlannerNative.attachPlanMemo(memoOpts, mage);
    const atX50 = PlannerNative.bestDirectSourceForItem(Gear, 440, [butcherSpot], mage, memoOpts);
    const prevRateEnv = process.env.L2NODE_PROGRESSION_RATE;
    try {
        process.env.L2NODE_PROGRESSION_RATE = 'x1';
        ProgressionRates.reset();
        const atX1 = PlannerNative.bestDirectSourceForItem(Gear, 440, [butcherSpot], mage, memoOpts);
        assert(atX1 && atX50 && atX1.expectedYield < atX50.expectedYield,
            'PLAN_MEMO invalidates cached direct pick when ProgressionRates profile changes');
    } finally {
        process.env.L2NODE_PROGRESSION_RATE = prevRateEnv;
        ProgressionRates.reset();
    }

    const Situations = invoke('GameServer/Bot/Situations');
    const habitSpotA = { ...butcherSpot, id: 'habit-spot-a' };
    const habitSpotB = { ...butcherSpot, id: 'habit-spot-b' };
    const habitSpots = [habitSpotA, habitSpotB];
    const soloSpoiler = { ...mage, classId: 55, stats: { classId: 55 } };
    let chosenCharId = null;
    for (let cid = 9001; cid < 9100; cid++) {
        if (PlannerNative.spotHabitRoll(cid, 'habit-spot-b') > PlannerNative.spotHabitRoll(cid, 'habit-spot-a')) {
            chosenCharId = cid;
            break;
        }
    }
    assert(chosenCharId !== null, 'found deterministic characterId preferring habit-spot-b');
    const habitState = { ...soloSpoiler, characterId: chosenCharId };
    const habitOpts = { spots: habitSpots, clanCrafting: false, spoilCapable: true, countHabit: true };
    PlannerNative.attachPlanMemo(habitOpts, habitState);
    const origNote = Situations.note;
    let habitNotes = 0;
    Situations.note = (tag) => { if (tag === 'spot:habit:other') habitNotes++; };
    try {
        const h1 = PlannerNative.bestDirectSourceForItem(Gear, 440, habitSpots, habitState, habitOpts);
        const h2 = PlannerNative.bestDirectSourceForItem(Gear, 440, habitSpots, habitState, habitOpts);
        assert.equal(h1?.spotId, 'habit-spot-b');
        assert.equal(h2?.spotId, 'habit-spot-b');
        assert.equal(habitNotes, 2, 'countHabit: true bypasses PLAN_MEMO so Situations.note fires on every call');
    } finally {
        Situations.note = origNote;
    }

    console.log('Clan equipment route checks passed');
} finally {
    fs.rmSync(isolated.directory, { recursive: true, force: true });
}
