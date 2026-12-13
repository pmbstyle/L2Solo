// Native providers/network with controlled gear/recipe facts and an actual board.
// Source evidence is the same shared reader as production, no live DB.
const fs = require('fs'), path = require('path'), assert = require('assert/strict');
const Packet = require('../src/GameServer/Bot/Economy/StatsPacket');
require('../src/Global');
const { BoardIndex } = require('../src/GameServer/AfkTrade/BoardIndex');
const root = path.resolve(__dirname, '../src/GameServer/Bot/Economy');
function load(file, requireAdapter, invokeAdapter = () => { throw Error('unexpected invoke'); }) {
    const module = { exports: {} };
    new Function('require', 'invoke', 'module', 'exports', fs.readFileSync(path.join(root, file), 'utf8'))(
        requireAdapter, invokeAdapter, module, module.exports);
    return module.exports;
}
const item = { selfId: 101, etc: { slot: 7 }, template: { price: 100, kind: 'Armor.Chest' } };
// The material (9202) and the recipe scroll (9401) are ids no configured store
// sells: the real store table answers the fixed offers here, and its city
// reserve sells gear pieces (202, 401 among them) to any bot.
const recipe = { recipeId: 301, productId: 101, productCount: 1, recipeItemId: 9401,
    mpCost: 1, successRate: 100, materials: [{ selfId: 9202, amount: 10 }] };
const state = { characterId: 1, level: 40, inventory: {}, stats: { recipes: [301] },
    activity: 'shopping', currentRegion: 'Giran', loc: { locX: 81100, locY: 148000, locZ: -3466 } };
const board = new BoardIndex();
const persona = { primaryDrive: 'progression', understanding: 1,
    traits: { commitment: 0, caution: 0, ambition: 0 } };
let allowCraft = false, ownCraft = true, spotReads = 0, recipeVariants = [recipe];
const adapters = {
    'GameServer/DataCache': { items: [item] },
    'GameServer/Progression/ProgressionCap': { effectiveLevelCap: () => 40 },
    'GameServer/Bot/AI/KnowledgeLearning': { stages: () => [{ grade: 'c', maxLevel: 51 }], gradeOfLevel: () => 'c' },
    'GameServer/Bot/AI/BotGear': { wishKitsFor: require('../src/GameServer/Bot/AI/BotGear').wishKitsFor },
    'GameServer/Bot/AI/GearGradeRule': require('../src/GameServer/Bot/AI/GearGradeRule'),
    'GameServer/Bot/AI/GearAcquisitionPlanner': { combatReadiness: () => ({ hasWeapon: true }), sourceGround: () => null, sourceRouteReader: () => () => true, roleFor: () => 'melee', gradeForLevel: () => 'c',
        suitable: () => true, considerable: () => true, itemScore: () => 1, withReadiness: fn => fn(),
        equipmentCandidate: () => true, equipmentItemBetter: (item, current) => !current },
    'GameServer/Bot/Population/ColdCombatProfile': { skillsFor: () => [], candidateProfiles: () => ({
        before: { pAtk: 100, pDef: 100, mDef: 100 }, after: () => ({ pAtk: 200, pDef: 100, mDef: 100 }) }) },
    'GameServer/Bot/Economy/BotImprovementPolicy': { opportunities: () => [], crystalPath: () => null },
    'GameServer/Items/C4RecipeItems': { resolveVariantsByProductId: id => allowCraft && id === 101 ? recipeVariants : [],
        resolveByRecipeId: id => recipeVariants.find(row => row.recipeId === Number(id)) || null },
    'GameServer/Items/C4DualSwordCombinations': { resolveByProductId: () => null, resolveByRecipeId: () => null },
    'GameServer/Items/SoulCrystalProgression': require('../src/GameServer/Items/SoulCrystalProgression'),
    'GameServer/Bot/Economy/CraftShopService': { canCraft: () => ownCraft, isServiceCrafter: () => false },
    'GameServer/Skills/SkillBookCatalog': { missingBooks: () => [] },
    'GameServer/Bot/Economy/MarketCounters': { moveOf: () => 0, counterOf: () => 'armor c' },
    // No sellable inventory: the liquidation money path stays out of these routes.
    'GameServer/Bot/Economy/ItemDisposition': { saleCandidates: () => [] },
    'GameServer/Inventory/ShotStock': { keptAmounts: () => ({}) },
    'GameServer/Bot/AI/HealingPotionStock': { keptAmounts: () => ({}) },
    'GameServer/Bot/Travel/ScrollStock': { keptAmounts: () => ({}) }
};
// Liquidation funding reads the shared sale and kept-stock readers (f75b6525); this
// fixture sells nothing, so no inventory row is a sale candidate.
Object.assign(adapters, { 'GameServer/Bot/Economy/PersonalWarehouseIndex': { saleState: state => state },
    'GameServer/Bot/Economy/ItemDisposition': { saleCandidates: () => [], reservedEquipmentAmounts: () => ({}) },
    'GameServer/Inventory/ShotStock': { keptAmounts: () => ({}) },
    'GameServer/Bot/AI/HealingPotionStock': { keptAmounts: () => ({}) },
    'GameServer/Bot/Travel/ScrollStock': { keptAmounts: () => ({}) } });
// Task 2 readers: MP per hour, exit value, combat profile and spoil
// eligibility come from their own modules (one reader each).
Object.assign(adapters, {
    'GameServer/Bot/Population/ColdOccupationSources': {
        craftLabour: state => ({ executor: state.phase === 'hot' ? 'hot' : 'cold', mpCapacity: 1000, mpPerHour: 120000 }),
        exitValue: function* () { yield* []; return 0; } },
    'GameServer/Bot/Population/ColdKillRewards': { spoilerFor: () => false } });
adapters['GameServer/Bot/Population/ColdCombatProfile'].profileFor = () => ({ maxMp: 1000 });
// The farm path reads Planner.sourceFacts (its hunt rules are pinned in
// test_source_facts.js); this stand-in maps the fixture's index rows by
// the same reasons: raid, spoil skill, solo safety. As the planner does
// with options.readyOnly, a refusal is only counted (options.counts), not returned.
adapters['GameServer/Bot/AI/GearAcquisitionPlanner'].sourceFacts = function* (state, itemId, units, options) {
    yield* [];
    const planner = adapters['GameServer/Bot/AI/GearAcquisitionPlanner'];
    const rows = planner.sourceIndexFor?.(options.spots)?.get(Number(itemId)) || [];
    const counted = fact => { options.counts?.set(fact.reason || 'ready', (options.counts.get(fact.reason || 'ready') || 0) + 1); return fact; };
    return rows.map(entry => counted((() => {
        const reason = entry.spot.raidBoss ? 'raid' : entry.kind === 'spoil' && !options.spoiler ? 'spoil_skill'
            : !planner.soloSafeForSource() ? 'party_needed' : null;
        const perHour = Number(options.spotValue(entry.spot)?.kills || 0) * planner.sourceYieldReaderFor()().expectedYield;
        return { kind: entry.kind, spotId: entry.spot.id, npcId: entry.reward?.selfId, itemId: Number(itemId), units,
            status: reason ? 'ineligible' : 'ready', reason, perHour, hours: units / perHour, netHourCost: 1 };
    })())).filter(fact => !(options.readyOnly || options.counts) || fact.status === 'ready');
};
const invokeAdapter = name => { assert(name in adapters, name); return adapters[name]; };
const valuation = load('EconomicValuation.js', name => require(path.resolve(root, name)), invokeAdapter);
const tendency = { MIN: 0.02, roll: () => 0.5 };
const network = load('WishNetwork.js', name => {
    // WishNetwork reads the thread kind (c3a6771d); this fixture is the main thread.
    if (name === 'node:worker_threads') return require('node:worker_threads');
    if (name === './EconomyDiagnostics') return { active: () => false };
    if (name === '../DecisionTrace') return require('../src/GameServer/Bot/DecisionTrace');
    if (name === './PurchaseFunding') return require('../src/GameServer/Bot/Economy/PurchaseFunding');
    if (name === './WishNetworkNative') return require('../src/GameServer/Bot/Economy/WishNetworkNative');
    if (name === './CompactBytes') return require('../src/GameServer/Bot/Economy/CompactBytes');
    if (name === '../../../FailureLog') return require('../src/FailureLog');
    if (name === './EconomicValuation') return valuation;
    if (name.endsWith('TendencyRoll')) return tendency;
    if (name.endsWith('Fnv1a')) return { fnv1a32: () => 1 };
    throw Error(name);
});
const provider = load('WishProviders.js', name => {
    if (name === '../../Items/SoulCrystalProgression') return adapters['GameServer/Items/SoulCrystalProgression'];
    if (name === '../../Items/C4DualSwordCombinations') return adapters['GameServer/Items/C4DualSwordCombinations'];
    if (name === './PurchaseFunding') return require('../src/GameServer/Bot/Economy/PurchaseFunding');
    // This isolated routing fixture supplies admitted synthetic origins.
    if (name.endsWith('ItemAcquisitionCatalog')) return { revision: () => 1, hasSource: () => true, hasNonRaidSource: () => true, allowsRecipe: () => true };
    if (name === './CraftProfitPolicy') return require('../src/GameServer/Bot/Economy/CraftProfitPolicy');
    if (name === './EconomyDiagnostics') return { active: () => false, laps: () => null };
    if (name === '../DecisionTrace') return require('../src/GameServer/Bot/DecisionTrace');
    if (name === './EconomicValuation') return valuation;
    if (name === './WishNetwork') return network;
    if (name === '../AI/PersonalGearProgression') return { assess: () => ({ required: false, gaps: new Map() }), gapFor: () => null, preparation: () => null, priority: () => 0, personal: () => false, allowsCGradeAcquisition: () => false, acquisitionRankFor: () => 'c',
        isCGradeHelmet: require('../src/GameServer/Bot/AI/PersonalGearProgression').isCGradeHelmet };
    if (name === '../AI/BotEquipmentCompatibility') return require('../src/GameServer/Bot/AI/BotEquipmentCompatibility');
    if (name === '../../Item/ItemTemplateIndex') return require('../src/GameServer/Item/ItemTemplateIndex');
    if (name.endsWith('BoardIndex')) return { SELL: 1 };
    if (name === './BotImprovementPolicy') return { isCaster: () => false };
    if (name === './BotLuxuryExchange') return { recipes: () => new Map() };
    if (name === './WishPurchaseEvidence') return require('../src/GameServer/Bot/Economy/WishPurchaseEvidence');
    if (name === './WealthCraftDecision') return { freeAmount: (state, row) => Number(row.amount || 0) };
    throw Error(name);
}, invokeAdapter);
const context = { timestamp: 1, persona, board, hunt: { perHour: 100, expPerHour: 0 }, hourAdena: 100, wallet: 1000, deathHours: 0,
    price: id => id === 101 ? 100 : 1, buyback: () => 0,
    stock: () => ({ itemId: 900, missing: 0 }), spotValue: () => { spotReads++; return {}; } };
const preparedTrip = town => town === 'Giran' ? 0 : Infinity;
preparedTrip.details = town => ({ known: town === 'Giran', hours: 0, fees: 0 });
context.trip = preparedTrip;
function run(craft, extra = {}) {
    allowCraft = craft;
    const projection = provider.build(state, { ...context, ...extra.context }, { board, ...(extra.deps || {}) });
    const result = new network.WishNetwork().build({ actorKey: 'character:1', inputKey: String(craft),
        characterId: 1, nodes: projection.nodes, roots: projection.roots,
        wallet: extra.wallet ?? 1000, hourAdena: 100, persona, remembered: false });
    return { publicOffers: 0, nodes: projection.nodes, focus: result.focus,
        queue: result.queue.map(row => ({ key: row.key, funded: row.funded, price: row.price })),
        plans: [...result.plans], activity: result.activity, spotReads };
}
const buy = run(false), craft = run(true);
const savedBook = state.stats.recipes;
state.stats.recipes = [];
const nativeBook = run(true, { deps: { knownRecipes: [{ recipeId: 301 }] } });
const nativeCraft = nativeBook.nodes.find(row => row.key === 'item:101').paths.find(row => row.kind === 'craft');
assert(nativeCraft, 'prepared native book enables ingredient collection without a second recipe scroll');
assert.equal(nativeCraft.requiresRecipeLearning, false);
assert.equal(nativeCraft.grossRequirements.length, 1);
assert.equal(nativeCraft.grossRequirements[0].key, 'item:9202');
const unknownBook = run(true).nodes.find(row => row.key === 'item:101').paths.find(row => row.kind === 'craft');
assert(unknownBook?.requiresRecipeLearning, 'an unknown recipe remains a preparation goal');
assert(unknownBook.grossRequirements.some(row => row.key === 'item:9401' && row.once),
    'the goal acquires a real scroll without inventing recipe knowledge');
state.stats.recipes = savedBook;
assert.equal(run(true, { deps: { knownRecipes: [] } }).nodes.find(row => row.key === 'item:101')
    .paths.find(row => row.kind === 'craft').requiresRecipeLearning, true,
    'an authoritative empty book overrides stale compatibility knowledge');
assert.deepEqual(provider.recipeIds(state, { knownRecipes: [301, { recipeId: 301 }, 302, 0, NaN] }), [301, 302]);
let safeScroll = true, scrollKind = 'drop', raidScroll = false;
const planner = adapters['GameServer/Bot/AI/GearAcquisitionPlanner'];
planner.sourceIndexFor = () => new Map([[9401, [{ kind: scrollKind, totalCount: 1, sourceCount: 1,
    spot: { id: 'scroll-source', raidBoss: raidScroll }, reward: { selfId: 501 } }]]]);
planner.sourceYieldReaderFor = () => () => ({ expectedYield: 1 });
planner.soloSafeForSource = () => safeScroll;
adapters['GameServer/Bot/AI/BotRoles'] = { isSpoiler: () => false };
const farmScroll = () => run(true, { deps: { knownRecipes: [], spots: [{}] },
    context: { spotValue: () => ({ kills: 1000 }) } });
const farmedBook = farmScroll();
const preparingRecipe = farmedBook.nodes.find(row => row.key === 'item:101').paths.find(row => row.kind === 'craft');
assert(preparingRecipe?.requiresRecipeLearning, 'known safe scroll drop admits recipe preparation with no scroll seller');
assert(preparingRecipe.grossRequirements.some(row => row.key === 'item:9401' && row.amount === 1 && row.once));
assert.equal(farmedBook.activity.activity, 'hunting');
assert.equal(farmedBook.activity.itemId, 9401, 'the acquisition leaf farms the actual scroll, not the product');
const hasCraft = result => result.nodes.find(row => row.key === 'item:101').paths.some(row => row.kind === 'craft');
safeScroll = false;
const unsafeScroll = farmScroll();
assert(hasCraft(unsafeScroll), 'unsafe ground does not delete the future recipe purchase goal');
assert.equal(unsafeScroll.plans.find(([key]) => key === 'item:9401')[1].executable, false,
    'unsafe recipe farming cannot execute');
safeScroll = true; raidScroll = true;
assert.notEqual(farmScroll().activity?.kind, 'raid', 'a raid scroll source is not a solo route');
raidScroll = false; scrollKind = 'spoil';
assert.notEqual(farmScroll().activity?.kind, 'spoil', 'a crafter cannot obtain a spoil-only recipe by ordinary hunting');
assert.equal(buy.activity, null, 'known price with no offer preserves wish without shopping');
assert(buy.queue.length && buy.focus, 'unknown future supply does not erase the desired gear');
// A reference estimate is not an offer: the purchase cannot execute and the
// wish keeps its queue place without money.
assert.equal(buy.plans.find(([key]) => key === 'item:101')[1].executable, false, 'an estimate without an offer cannot pay');
assert.equal(buy.queue[0].funded, false, 'an unexecutable purchase draws no money');
assert.equal(craft.activity, null, 'missing ingredient forecast cannot execute shopping/craft');
assert.equal(craft.plans.find(([key]) => key === 'item:9202')[1].executable, false);
assert.equal(spotReads, 0, 'gear gain still has no hypothetical best-spot evaluation');
function stock(id, amount, ownerId = 2, enchant = 0) {
    board.put({ id: 11, ownerId, storeType: 1, kind: 'sell_ad', town: 'Giran', revision: 1,
        lines: [{ lineId: 11, selfId: id, count: amount, price: 1, enchant }] });
}
stock(9202, 6);
const partial = run(true);
assert.equal(partial.activity.activity, 'shopping');
assert.equal(partial.activity.object, 9202);
assert.equal(partial.activity.amount, 6, 'partial source cannot purchase the unavailable remainder');
assert.equal(partial.plans.find(([key]) => key === 'item:101')[1].executable, false);
stock(9202, 10);
const full = run(true);
assert.equal(full.activity.activity, 'shopping', 'ingredients must be acquired before crafting');
assert.equal(full.activity.amount, 10);
assert.equal(full.plans.find(([key]) => key === 'item:101')[1].executable, true);
stock(9202, 10, 1);
assert.equal(run(true).activity, null, 'own standing stock does not establish external buying supply');
stock(9202, 10, 2, 1);
assert.equal(run(true).activity, null, 'enchanted item is not a normal recipe ingredient');
stock(101, 1);
board.put({ id: 11, ownerId: 2, storeType: 1, kind: 'sell_ad', town: 'Giran',
    lines: [{ lineId: 11, selfId: 101, count: 1, price: 1200 }] });
const expensive = run(false);
assert.equal(expensive.queue[0].price, 1200, 'observed ask replaces the optimistic 100-adena forecast in the purse');
assert.equal(expensive.queue[0].funded, false);
assert.equal(expensive.activity, null, 'an unaffordable actual ask cannot execute shopping');
const paidTrip = town => town === 'Giran' ? 6 : Infinity;
// The road inside the horizon: a path past it waits (E212), this case is the fees.
paidTrip.details = town => ({ known: town === 'Giran', hours: 0.5, fees: 400 });
const travelTooDear = run(false, { wallet: 1500, context: { trip: paidTrip, wallet: 1500, persona: { ...persona, traits: { ...persona.traits, commitment: 0.5 } } } });
assert.equal(travelTooDear.queue[0].price, 1600, 'the purse includes actual future road fees');
assert.equal(travelTooDear.queue[0].funded, false);
assert.equal(travelTooDear.activity, null);
assert.equal(run(false, { context: { trip: undefined } }).activity, null,
    'unprepared route keeps desire but cannot synchronously prove supply');

// Two ingredients share one prepared visit. Price and effort charge its fee
// once for the complete craft, while individual leaves retain their own trip.
const basketNodes = [{ key: 'gear', need: 'power', price: 1, valueHours: 100,
    paths: [{ kind: 'craft', activity: 'crafting', price: 0, requirements: [
        { key: 'a', amount: 10 }, { key: 'b', amount: 4 }] }] },
...['a', 'b'].map(key => ({ key, paths: [{ kind: 'buy', activity: 'shopping', price: 2,
    executable: true, quoted: true, availableUnits: 20, town: 'Giran', tripFees: 100, tripHours: 3 }] }))];
const basket = new network.WishNetwork().build({ actorKey: 'basket', inputKey: 'basket', nodes: basketNodes,
    roots: ['gear'], wallet: 128, hourAdena: 100, persona, remembered: false });
assert.equal(basket.queue[0].price, 128, '28 adena of ingredients plus one 100-adena trip');
assert.equal(basket.queue[0].effort, 4.28, 'ingredient work plus one three-hour trip and cash cost');
assert.equal(basket.queue[0].funded, true);
const memberNodes = [{ key: 'group', need: 'power', valueHours: 100,
    paths: [{ requirements: [{ key: 'first', amount: 1 }, { key: 'second', amount: 1 }] }] },
...['first', 'second'].map(key => ({ key, paths: [{ kind: 'buy', activity: 'shopping', quoted: true,
    price: 100, town: 'Giran', tripScope: key, tripFees: 900, tripHours: 1 }] }))];
const memberBasket = new network.WishNetwork().build({ actorKey: 'group', inputKey: 'members',
    nodes: memberNodes, roots: ['group'], wallet: 1900, hourAdena: 100, persona, remembered: false });
assert.equal(memberBasket.queue[0].price, 2000, 'different members pay their own same-town trips');
assert.equal(memberBasket.queue[0].funded, false, 'a group cannot afford two trips with only one trip in its purse');
const manyNodes = [{ key: 'crowd', need: 'power', valueHours: 1000, paths: [{
    requirements: Array.from({ length: 39 }, (_, index) => ({ key: `member:${index}`, amount: 1 })) }] },
...Array.from({ length: 39 }, (_, index) => ({ key: `member:${index}`, paths: [{ kind: 'buy',
    activity: 'shopping', quoted: true, price: 100, town: 'Giran', tripScope: `member:${index}`,
    tripFees: 900, tripHours: 1 }] }))];
const crowdBasket = new network.WishNetwork().build({ actorKey: 'crowd', inputKey: 'crowd', nodes: manyNodes,
    roots: ['crowd'], wallet: 39000, hourAdena: 100, persona, remembered: false });
assert.equal(crowdBasket.queue[0].price, 39000, 'all bounded graph scopes survive beyond seventeen towns and thirty-two mask bits');
assert.equal(crowdBasket.plans.get('crowd').tripEntries.length, 39);
// Valid 40-node graph with 78 distinct (tripScope, town) routes (> 64 legacy u64 bitmask):
// 39 members each with two alternative town paths (Giran cheaper, Dion pricier) -> 78 trips registered.
const denseTripNodes = [{ key: 'crowd78', need: 'power', valueHours: 1000, paths: [{
    requirements: Array.from({ length: 39 }, (_, index) => ({ key: `member78:${index}`, amount: 1 })) }] },
...Array.from({ length: 39 }, (_, index) => ({ key: `member78:${index}`, paths: [
    { kind: 'buy', activity: 'shopping', quoted: true, price: 100, town: 'Giran', tripScope: `member78:${index}`, tripFees: 900, tripHours: 1 },
    { kind: 'buy', activity: 'shopping', quoted: true, price: 200, town: 'Dion', tripScope: `member78:${index}`, tripFees: 900, tripHours: 1 }
] }))];
const denseTripBasket = new network.WishNetwork().build({ actorKey: 'crowd78', inputKey: 'crowd78', nodes: denseTripNodes,
    roots: ['crowd78'], wallet: 39000, hourAdena: 100, persona, remembered: false });
assert.equal(denseTripBasket.queue[0].price, 39000, 'graphs with > 64 distinct (tripScope, town) trips stay inside native 256-trip bound');
assert.equal(denseTripBasket.plans.get('crowd78').tripEntries.length, 39);
// Reusing one buildScratch() across > 64 unrelated candidate towns must not accumulate trips across solvers.
const sharedScratch = network.buildScratch();
for (let c = 0; c < 80; c += 1) {
    const single = [{ key: `cand:${c}`, need: 'power', valueHours: 10, paths: [
        { kind: 'buy', activity: 'shopping', quoted: true, price: 10, town: `Town${c}`, tripScope: `scope:${c}`, tripFees: 5, tripHours: 1 }
    ] }];
    const solver = network.createSolver({ nodes: single, hourAdena: 100, wallet: 100, scratch: sharedScratch });
    assert.equal(solver.rootWish(`cand:${c}`).price, 15);
}
const zeroIncome = new network.WishNetwork().build({ actorKey: 'zero', inputKey: 'zero', nodes: basketNodes,
    roots: ['gear'], wallet: 128, hourAdena: 0, persona, remembered: false });
assert.equal(zeroIncome.queue[0].effort, Infinity, 'unknown hour conversion is infinite, never NaN');
const freeNodes = [{ key: 'free', need: 'power', valueHours: 10, paths: [{ kind: 'buy', activity: 'shopping',
    price: 0, quoted: true, town: 'Giran', tripFees: 0, tripHours: 3 }] }];
const freeVisit = new network.WishNetwork().build({ actorKey: 'free', inputKey: 'free', nodes: freeNodes,
    roots: ['free'], wallet: 0, hourAdena: 0, persona, remembered: false });
assert.equal(freeVisit.plans.get('free').effort, 3, 'zero cash is not multiplied by an unknown hour price');

const ColdDecision = require('../src/GameServer/Bot/Population/ColdEconomyDecision');
const decoded = ColdDecision.compact({ echo: [1, 0, null], updatedAt: 1, riskWeight: 1,
    activity: { activity: 'shopping', itemId: 9202, amount: 6, price: 106, unitPrice: 1,
        rootKey: 'gear', town: 'Giran', sourceType: 'npc' } }).activity;
assert.equal(decoded.town, 'Giran'); assert.equal(decoded.sourceType, 'npc');
assert.equal(decoded.heldAtDecision, undefined, 'optional town fields do not manufacture held inventory');
const goalsModule = { exports: {} };
new Function('require', 'invoke', 'module', 'exports', fs.readFileSync(path.join(root, '../Goals/NeedsEvaluator.js'), 'utf8'))(
    name => name.includes('ItemTemplateIndex') ? { find: () => null }
        : name.endsWith('Fnv1a') ? { fnv1a32: () => 1 }
        : name.endsWith('FailureLog') ? require('../src/FailureLog')
        : name.endsWith('ColdEconomyDecision') ? ColdDecision : (() => { throw Error(name); })(),
    name => name.endsWith('SurvivalFloor') ? { forState: () => null }
        : name.endsWith('EconomyContext') ? { refillReserve: () => 0 }
        : name.endsWith('PurchaseFunding') ? { rootRatio: () => 0, leafRatio: () => 0 }
        : name.endsWith('DataCache') ? { items: [] }
        : name.endsWith('WishNetwork') ? invoke('GameServer/Bot/Economy/WishNetwork') : (() => { throw Error(name); })(),
    goalsModule, goalsModule.exports);
const otherTownBoard = new BoardIndex();
otherTownBoard.put({ id: 2, ownerId: 3, storeType: 1, town: 'Dion', kind: 'sell_ad',
    lines: [{ lineId: 2, selfId: 9202, price: 1, count: 20 }] });
const goal = goalsModule.exports.evaluate(state, { errand: null, board: otherTownBoard, npcOffersFor: () => [],
    economy: { network: { activity: decoded }, inputKey: 'city' } })[0];
assert.equal(goal.plan.marketTown, 'Giran', 'execution keeps the selected reachable city instead of first public head');
assert.equal(goal.plan.sourceType, 'npc', 'execution keeps the chosen source class');
assert.equal(goal.target.adena, 1, 'travel fee cannot inflate the executable unit quote');
assert.equal(goal.plan.estimatedCost, 106, 'the complete monetary estimate retains its future trip');
const wideDecision = ColdDecision.compact({ echo: [65, 57, null], updatedAt: 1, riskWeight: 1,
    usefulness: Array.from({ length: 80 }, (_, i) => i + 1),
    watch: Array.from({ length: 3 }, (_, i) => [200 + i, Number.MAX_SAFE_INTEGER, Number.MAX_SAFE_INTEGER, 3]),
    materials: Array.from({ length: 8 }, (_, i) => [300 + i, Number.MAX_SAFE_INTEGER]),
    wish: [0, Number.MAX_SAFE_INTEGER, Number.MAX_SAFE_INTEGER],
    activity: { ...decoded, town: 'DarkElf', amount: Number.MAX_SAFE_INTEGER, price: Number.MAX_SAFE_INTEGER,
        unitPrice: Number.MAX_SAFE_INTEGER, heldAtDecision: Number.MAX_SAFE_INTEGER } });
assert(require('node:v8').serialize(wideDecision).byteLength <= ColdDecision.MAX_BYTES,
    'selected source and exact unit quote retain the existing 800-byte compact wire bound');
// CompactDecision bit 14 preserves weaponBridge with zero extra bytes, across shot updates
// and economic-output comparison; NeedsEvaluator gates weaponBridge strictly on equipment.
{
    const Agenda = require('../src/GameServer/Bot/Economy/Agenda');
    const bridgeLeaf = { activity: 'shopping', kind: 'buy', itemId: 101, amount: 1, price: 100, unitPrice: 100,
        rootKey: 'power:101:7', town: 'Giran', sourceType: 'npc', weaponBridge: true };
    assert.equal(Agenda.stepRow(bridgeLeaf).weaponBridge, true, 'Agenda.stepRow retains weaponBridge');
    const plainCard = ColdDecision.compact({ echo: [1, 0, null], updatedAt: 1, riskWeight: 1,
        activity: { ...bridgeLeaf, weaponBridge: undefined } });
    const truthyCard = ColdDecision.compact({ echo: [1, 0, null], updatedAt: 1, riskWeight: 1,
        activity: { ...bridgeLeaf, weaponBridge: 1 } });
    const bridgeCard = ColdDecision.compact({ echo: [1, 0, null], updatedAt: 1, riskWeight: 1, activity: bridgeLeaf });
    assert.equal(plainCard.counts & 16384, 0, 'non-bridge card leaves bit 14 clear');
    assert.equal(plainCard.activity.weaponBridge, undefined);
    assert.equal(truthyCard.counts & 16384, 0, 'non-boolean truthy weaponBridge does not set bit 14');
    assert.equal(truthyCard.activity.weaponBridge, undefined);
    assert.equal(bridgeCard.counts & 16384, 16384, 'weaponBridge sets spare bit 14');
    assert.equal(bridgeCard.activity.weaponBridge, true, 'CompactDecision round-trips weaponBridge');
    assert.equal(bridgeCard.data.byteLength, plainCard.data.byteLength, 'bit 14 adds zero bytes to the compact card');
    assert.equal(ColdDecision.sameEconomicOutput(plainCard, bridgeCard), false, 'sameEconomicOutput detects weaponBridge toggle');
    assert.equal(ColdDecision.sameEconomicOutput(bridgeCard, ColdDecision.compact({ echo: [1, 0, null], updatedAt: 2, riskWeight: 1, activity: bridgeLeaf })), true);
    const withShot = ColdDecision.cardWithShot(bridgeCard, { craft: 1 });
    assert.equal(withShot.activity.weaponBridge, true, 'cardWithShot preserves bit 14 when adding a shot');
    assert.equal(ColdDecision.cardWithShot(withShot, null).activity.weaponBridge, true, 'cardWithShot preserves bit 14 when stripping a shot');
    const rereadBuffer = ColdDecision.readAdvisoryCard({ echo: bridgeCard.echo, data: bridgeCard.data });
    assert.equal(rereadBuffer?.counts & 16384, 16384, 'readAdvisoryCard accepts bit 14 from ArrayBuffer');
    assert.equal(rereadBuffer?.activity?.weaponBridge, true, 'readAdvisoryCard preserves weaponBridge from ArrayBuffer');
    const rereadBase64 = ColdDecision.readAdvisoryCard({ echo: bridgeCard.echo,
        data: Buffer.from(bridgeCard.data).toString('base64') });
    assert.equal(rereadBase64?.counts & 16384, 16384, 'readAdvisoryCard accepts bit 14 from base64');
    assert.equal(rereadBase64?.activity?.weaponBridge, true, 'readAdvisoryCard preserves weaponBridge from base64');
    const wideBridge = ColdDecision.compact({ echo: [65, 57, null], updatedAt: 1, riskWeight: 1,
        usefulness: Array.from({ length: 80 }, (_, i) => i + 1),
        watch: Array.from({ length: 3 }, (_, i) => [200 + i, Number.MAX_SAFE_INTEGER, Number.MAX_SAFE_INTEGER, 3]),
        materials: Array.from({ length: 8 }, (_, i) => [300 + i, Number.MAX_SAFE_INTEGER]),
        wish: [0, Number.MAX_SAFE_INTEGER, Number.MAX_SAFE_INTEGER],
        activity: { ...decoded, town: 'DarkElf', amount: Number.MAX_SAFE_INTEGER, price: Number.MAX_SAFE_INTEGER,
            unitPrice: Number.MAX_SAFE_INTEGER, heldAtDecision: Number.MAX_SAFE_INTEGER, weaponBridge: true } });
    assert(require('node:v8').serialize(wideBridge).byteLength <= ColdDecision.MAX_BYTES,
        'weaponBridge stays within the 800-byte compact wire bound');
    const equipGoals = { exports: {} };
    new Function('require', 'invoke', 'module', 'exports', fs.readFileSync(path.join(root, '../Goals/NeedsEvaluator.js'), 'utf8'))(
        name => name.includes('ItemTemplateIndex') ? { find: (_items, id) => Number(id) === 101 ? item : null }
            : name.endsWith('Fnv1a') ? { fnv1a32: () => 1 }
            : name.endsWith('FailureLog') ? require('../src/FailureLog')
            : name.endsWith('ColdEconomyDecision') ? ColdDecision : (() => { throw Error(name); })(),
        name => name.endsWith('SurvivalFloor') ? { forState: () => null }
            : name.endsWith('EconomyContext') ? { refillReserve: () => 0 }
            : name.endsWith('PurchaseFunding') ? { rootRatio: () => 0, leafRatio: () => 0 }
            : name.endsWith('DataCache') ? { items: [item] }
            : name.endsWith('WishNetwork') ? invoke('GameServer/Bot/Economy/WishNetwork') : (() => { throw Error(name); })(),
        equipGoals, equipGoals.exports);
    const bridgeGoal = equipGoals.exports.evaluate(state, { errand: null, economy: { network: { activity: bridgeCard.activity } } })[0];
    assert.equal(bridgeGoal.type, 'upgrade_gear');
    assert.equal(bridgeGoal.plan.weaponBridge, true, 'NeedsEvaluator sets goal.plan.weaponBridge on bridge gear');
    const nonBridgeGoal = equipGoals.exports.evaluate(state, { errand: null, economy: { network: { activity: plainCard.activity } } })[0];
    assert.equal(nonBridgeGoal.type, 'upgrade_gear');
    assert.equal(nonBridgeGoal.plan.weaponBridge, undefined, 'non-bridge gear never gets weaponBridge');
    const materialGoal = equipGoals.exports.evaluate(state, { errand: null, economy: { network: { activity: { ...bridgeLeaf, itemId: 9202 } } } })[0];
    assert.equal(materialGoal.type, 'buy_craft_material');
    assert.equal(materialGoal.plan.weaponBridge, undefined, 'craft materials never inherit weaponBridge');
}
console.log('PASS actual prices/road funding, one basket trip, zero-hour arithmetic, compact and native goal city/source');
console.log('PASS actual provider/network: unknown wish retained, no unsupported activity, finite partial/full sources, prerequisite acquisition, owner/enchant restrictions');
const Evidence = require('../src/GameServer/Bot/Economy/WishPurchaseEvidence');
const knownNpc = Evidence.reader(state, context, { board: new BoardIndex(), npcOffersFor: () => [
    { sourceType: 'npc', selfId: 9202, town: 'Giran', price: 3, available: true }] })(9202);
assert.equal(knownNpc.availableUnits, Infinity, 'permitted static NPC source is unlimited');
assert.equal(Evidence.reader(state, context, { board: new BoardIndex(), tripCost: () => 0,
    npcOffersFor: () => [{ sourceType: 'npc', selfId: 9202, town: 'Giran', price: 3 }] })(9202), null,
    'a generic scalar cost without separate prepared cash/time cannot claim a free road');
const unknownTown = Evidence.reader(state, context, { board: new BoardIndex(), npcOffersFor: () => [
    { sourceType: 'npc', selfId: 9202, town: 'Unknown', price: 3 }] })(9202);
assert.equal(unknownTown, null, 'unknown route is not an executable quote');
const limitedBoard = new BoardIndex();
for (let id = 1; id <= 30; id++) limitedBoard.put({ id, ownerId: id < 30 ? 1 : 2,
    storeType: 1, kind: 'sell_ad', town: 'Giran', lines: [{ lineId: id, selfId: 9202, count: 1, price: id }] });
assert.equal(Evidence.reader(state, context, { board: limitedBoard })(9202), null,
    'quote evidence stops at its twenty-row budget rather than scanning an owner-heavy book');
console.log('PASS source evidence: native quote query, allowed NPC, unknown route, finite inspection budget');

// Native producer -> compact transport -> main consumer. A rich buyer loses
// benefit while waiting even when no earning gap remains in its saved packet.
const NativeData = invoke('GameServer/DataCache'); NativeData.init();
const NativeEconomy = invoke('GameServer/Bot/Economy/EconomyContext');
const nativeKit = {};
for (const row of invoke('GameServer/Bot/AI/BotGear').planFor({ classId: 1, level: 40 }).items) {
    const equippedSlots = [...nativeKit[row.selfId]?.equippedSlots || [], row.slot];
    nativeKit[row.selfId] = { ...row, amount: equippedSlots.length, equipped: true,
        equippedCount: equippedSlots.length, equippedSlots };
}
const nativeState = { ...state, characterId: 90110, phase: 'cold', adena: 1e12,
    inventory: { ...nativeKit, 57: { selfId: 57, amount: 1e12 } },
    stats: { classId: 1, exp: NativeData.experience[39] + 1 },
    vitals: { hp: 1000, maxHp: 1000, mp: 1000, maxMp: 1000 } };
const nativeDeps = { board: new BoardIndex(), spots: [], npcOffersFor: () => [], tripCost: preparedTrip,
    persona, timestamp: 1000, nodes: [{ key: 'fixture:power', need: 'power', valueHours: 1e9,
        object: { itemId: 101 }, paths: [{ kind: 'owned', price: 100, costHours: 1 }] }] };
const richNative = NativeEconomy.forState(nativeState, nativeDeps);
assert.equal(richNative.network.gap, null);
assert.equal(Packet.firstUnfundedPrice(richNative.statsPacket.money), 0);
assert(richNative.gapHorizonHours > 0);
const committedRich = { ...nativeState, stats: { ...nativeState.stats, ...richNative.statsPacket } };
const richTransport = ColdDecision.compact(structuredClone(ColdDecision.capture(richNative, committedRich, nativeState)));
const richView = ColdDecision.view(committedRich, richTransport, nativeDeps);
assert.equal(richView.gapHorizonHours, richNative.gapHorizonHours, 'funded wish urgency reaches the native main-thread consumer');
assert(invoke('GameServer/Bot/Economy/PriceDecision').waitRate(richView) > 0,
    'zero earning gap cannot make waiting free for a rich buyer');
const waitingTransport = ColdDecision.capture({ ...richNative, network: { ...richNative.network, activity: null } }, committedRich);
assert.equal(ColdDecision.view(committedRich, waitingTransport, nativeDeps).gapHorizonHours, richView.gapHorizonHours,
    'waiting for prepared source evidence does not remove an existing wish urgency');
// A funded stock's horizon travels in the plan's own packet (T189): pinned in test_agenda.
const emptyTransport = ColdDecision.capture({ ...richNative, network: {
    queue: [], focus: null, gap: null, activity: null } }, committedRich);
assert.equal(ColdDecision.view(committedRich, emptyTransport, nativeDeps).gapHorizonHours, 0,
    'an empty queue has no useful wish urgency');
assert(require('node:v8').serialize(richTransport).byteLength <= ColdDecision.MAX_BYTES);
NativeEconomy.reset();
console.log('PASS native capture/transport/view: rich funded urgency, unknown arrival, stock horizons, empty queue and wire bound');

// Identical facts: the wish craft path, CraftProfitPolicy.craftFacts
// and the producer's basket read one recipe through the one labour reader.
{
    const Occupation = invoke('GameServer/Bot/Population/ColdOccupationSources');
    const Basket = require('../src/GameServer/Bot/Economy/WealthCraftPolicy');
    const Profit = require('../src/GameServer/Bot/Economy/CraftProfitPolicy');
    const stub = adapters['GameServer/Bot/Population/ColdOccupationSources'];
    const saved = { labour: stub.craftLabour, mpCost: recipe.mpCost, successRate: recipe.successRate,
        stats: state.stats, vitals: state.vitals, phase: state.phase };
    const whole = (id, units) => ({ whole: true, units, cost: units, landed: units, town: 'Giran' });
    stub.craftLabour = Occupation.craftLabour;
    Object.assign(recipe, { mpCost: 30, successRate: 70 });
    state.stats = { ...state.stats, classId: 1, recipes: [301] };
    state.vitals = { hp: 1000, maxHp: 1000, mp: 1000, maxMp: 1000 };
    try {
        assert.equal(Occupation.craftLabour({ ...state, vitals: {} }, 1, () => ({ maxMp: 600 })).mpCapacity, 600,
            'no stored MP cap: the combat profile supplies it');
        for (const phase of ['cold', 'hot']) {
            state.phase = phase;
            const labour = Occupation.craftLabour(state, 1);
            assert(labour.mpPerHour > 0, phase);
            const path = run(true).nodes.find(row => row.key === 'item:101').paths.find(row => row.kind === 'craft');
            assert(path, phase);
            const direct = Profit.craftFacts(recipe, { batches: 1, ...labour });
            // The producer's own context builder carries the same labour facts.
            const producerContext = Profit.contextFor(state, 1);
            for (const field of ['executor', 'mpCapacity', 'mpPerHour']) assert.equal(producerContext[field], labour[field], `${phase} ${field}`);
            const producer = Basket.basketFor(recipe, whole, () => null, 1, { ...labour, hourAdena: 100 }).facts;
            for (const facts of [direct, producer]) {
                assert.equal(facts.status, 'ready', phase);
                assert.equal(path.successProbability, facts.successProbability, phase);
                assert.equal(path.perCommand, facts.perCommand, phase);
                assert.equal(path.productCount, facts.productCount, phase);
                assert.equal(path.costHours, facts.labourHours, phase);
                assert.deepEqual(path.grossRequirements.map(row => [row.key, row.amount]),
                    [...facts.gross].map(([id, amount]) => [`item:${id}`, amount]), phase);
            }
            // floor(1000 MP / 30 per batch) = 33 batches per cold command; a hot bot crafts one.
            assert.equal(path.perCommand, phase === 'hot' ? 1 : 33, phase);
            assert.equal(path.successProbability, .7, phase);
        }
    } finally {
        stub.craftLabour = saved.labour;
        Object.assign(recipe, { mpCost: saved.mpCost, successRate: saved.successRate });
        Object.assign(state, { stats: saved.stats, vitals: saved.vitals, phase: saved.phase });
        if (saved.vitals === undefined) delete state.vitals;
        if (saved.phase === undefined) delete state.phase;
    }
}
console.log('PASS identical craft facts: wish path = craftFacts = producer basket, cold 33 per command, hot 1');

// A fighter buys a published service instead of pretending to learn a dwarf recipe.
ownCraft = false;
state.stats.recipes = [];
const publicService = { characterId: 2, recipeId: 301, price: 5, entryPrice: 5, revision: 2,
    townName: 'Giran', loc: { locX: 81100, locY: 148000, locZ: -3466 }, capacityBatches: 3 };
const services = rows => ({ workshops: () => rows });
let projected = run(true, { deps: services([publicService]) });
let craftPath = projected.nodes.find(row => row.key === 'item:101').paths.find(row => row.kind === 'craft');
assert(craftPath, 'a real public service makes the same craft transformation feasible for a fighter');
assert.equal(craftPath.requiresRecipeLearning, false);
assert.equal(craftPath.price, 5);
assert(!craftPath.grossRequirements.some(row => row.key === 'item:9401'), 'no recipe scroll charged to the customer');
assert.equal(run(true, { deps: services([]) }).nodes.find(row => row.key === 'item:101').paths.some(row => row.kind === 'craft'), false);
assert.equal(run(true, { deps: services([{ ...publicService, capacityBatches: 0 }]) }).nodes.find(row => row.key === 'item:101').paths.some(row => row.kind === 'craft'), false);
assert.equal(run(true, { deps: services([{ ...publicService, townName: 'Unknown' }]) }).nodes.find(row => row.key === 'item:101').paths.some(row => row.kind === 'craft'), false);
const serviceIndex = new (require('../src/GameServer/Bot/Economy/PublicWorkshopIndex').PublicWorkshopIndex)();
for (let i = 0; i < 20; i++) serviceIndex.put(`bad:${i}`, { ...publicService, characterId: i + 2,
    capacityBatches: i % 2 ? 0 : 3, townName: i % 2 ? 'Giran' : 'Unknown' });
serviceIndex.put('usable', { ...publicService, characterId: 22 });
const indexed = { workshops: (recipeId, owner) => serviceIndex.candidates(recipeId, owner.characterId) };
assert.equal(provider.knownWorkshop(recipe, state, context, indexed).characterId, 22,
    'twenty unusable public services cannot hide the next usable source');
serviceIndex.put('cheaper', { ...publicService, characterId: 23, price: 2 });
assert.equal([...serviceIndex.candidates(301)].length, 1, 'only the best usable source per town reaches a customer');
assert.equal(provider.knownWorkshop(recipe, state, context, indexed).characterId, 23);
serviceIndex.remove('cheaper');
assert.equal(provider.knownWorkshop(recipe, state, context, indexed).characterId, 22,
    'withdrawal reveals the next public source without a new crowd scan');
const planned = provider.personalCraftPlan(state, { network: { activity: { rootKey: 'power:101:7', activity: 'crafting' },
    queue: [{ key: 'power:101:7', object: { itemId: 101 }, ratio: 2, plan: craftPath }], plans: new Map() } });
assert.equal(planned.craftProviders[301].characterId, 2);
assert.equal(planned.valueRate, 2, 'paid service inherits the personal root funding rate');
const uncertainVariant = { ...recipe, recipeId: 302, recipeItemId: 402, successRate: 60,
    materials: [{ selfId: 9202, amount: 5 }] };
recipeVariants = [uncertainVariant, recipe];
const uncertainService = { ...publicService, characterId: 3, recipeId: 302, price: 3, entryPrice: 3 };
const variantPaths = run(true, { deps: services([publicService, uncertainService]) }).nodes
    .find(row => row.key === 'item:101').paths.filter(row => row.kind === 'craft');
assert.equal(variantPaths.length, 2, 'both feasible native variants enter the shared comparison');
const certain = variantPaths.find(row => row.recipeId === 301), uncertain = variantPaths.find(row => row.recipeId === 302);
assert.equal(certain.successProbability, 1); assert.equal(uncertain.successProbability, .6);
assert.equal(certain.price, 5); assert.equal(uncertain.price, 3);
assert.equal(certain.grossRequirements.find(row => row.key === 'item:9202').amount, 10);
assert.equal(uncertain.grossRequirements.find(row => row.key === 'item:9202').amount, 5,
    'chance, service fee and inputs stay attached to their own variant');
const onlyPublished = run(true, { deps: services([publicService]) }).nodes.find(row => row.key === 'item:101')
    .paths.filter(row => row.kind === 'craft');
assert.deepEqual(onlyPublished.map(row => row.recipeId), [301],
    'an unavailable first variant cannot hide a later published one');
recipeVariants = [recipe];
console.log('PASS public paid service for fighter, no scroll/phantom source, route and capacity gates, indexed usable choice per known town');
