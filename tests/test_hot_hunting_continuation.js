'use strict';
const assert = require('node:assert/strict');
require('./helpers/databaseIsolation');
require('../src/Global');
invoke('GameServer/DataCache').init();
const Decision = invoke('GameServer/Bot/AI/BotDecisionService');
const Events = invoke('GameServer/Bot/AI/DecisionEvents');
const Hunting = invoke('GameServer/Bot/AI/States/HuntingState');
const Shopping = invoke('GameServer/Bot/AI/States/ShoppingState');
const Spots = invoke('GameServer/Bot/AI/SpotService');
const SpotTravel = invoke('GameServer/Bot/AI/BotSpotTravel');
const World = invoke('GameServer/World/World');
const Situations = invoke('GameServer/Bot/Situations');
const town = { locX: 82992, locY: 53171, locZ: -1496 };
const primary = { id: '25_12', name: 'Original hunt', density: 12,
    minLevel: 55, maxLevel: 59, avgLevel: 57, center: { locX: 151966, locY: 74719, locZ: -3276 } };
const alternative = { ...primary, id: '13_0', name: 'Accepted detour',
    center: { locX: 82000, locY: 3200, locZ: -2880 } };
const leaf = { activity: 'hunting', spotId: primary.id };
const restores = [];
function stub(object, key, value) {
    const original = object[key]; object[key] = value;
    restores.push(() => { object[key] = original; });
}
// Main never chooses a spot: it walks to the spot its held
// decisions name or raises the earning spot's situation. searchCalls: the earning
// spot searches (none on main).
let available = [], searchCalls = [], nextId = 972000;
stub(Spots, 'ensureIndexed', () => [primary, alternative]);
const IncomeRoute = invoke('GameServer/Bot/Economy/EquipmentIncomeRoute');
const nativeSearch = IncomeRoute.search;
stub(IncomeRoute, 'search', (...args) => { searchCalls.push(args); return nativeSearch(...args); });
stub(Events, 'held', session => session.heldEconomy);
stub(World, 'user', { sessions: [] });
stub(World, 'npc', { spawns: [] });
stub(World, 'fetchNpcsInRadius', () => available);
stub(invoke('GameServer/Bot/BotManager'), 'sessions', []);
stub(invoke('GameServer/Geodata/GeodataEngine'), 'canWalkStraight', () => true);
stub(invoke('GameServer/Bot/AI/PartyAwareness'), 'npcThreateningActor', () => null);
stub(invoke('GameServer/Bot/AI/HotTownRebuff'), 'syncVisit', () => null);
stub(invoke('GameServer/Bot/AI/HotTownRebuff'), 'needsVisit', () => false);
stub(invoke('GameServer/Bot/AI/BotBuffs'), 'needsNewbieRefresh', () => false);
stub(invoke('GameServer/Bot/AI/TownChatter'), 'say', () => {});
stub(Math, 'random', () => 0.75);
stub(SpotTravel, 'start', (session, _bot, spot) => {
    session.spotRelocation = { spotId: spot.id, method: 'soe_gatekeeper' };
    session.trips.push(spot.id); return true;
});
// The held earning answer naming a spot (EquipmentIncomeRoute.answerOf's layout), its decision not woken,
// and the spot the worker's route publishes for it (huntSpot: its one choice).
const holds = spot => ({ woken: 0, earning: { spotId: spot.id, shots: true, income: 1000, expected: 1000, earning: 1000, error: 0, at: 1 },
    huntSpot: { spotId: spot.id } });
function fixture(location, chosen = leaf, stats = {}) {
    const loc = { ...location }, id = ++nextId;
    const bot = { fetchId: () => id, fetchName: () => `HuntContinuation${id}`,
        fetchLevel: () => 57, fetchClassId: () => 6, fetchRace: () => 0, fetchKarma: () => 0,
        fetchLocX: () => loc.locX, fetchLocY: () => loc.locY, fetchLocZ: () => loc.locZ,
        fetchHp: () => 5000, fetchMaxHp: () => 5000, fetchMp: () => 500, fetchMaxMp: () => 500,
        fetchPAtk: () => 2000, fetchCollectivePAtk: () => 2000, fetchPDef: () => 2000,
        fetchCollectivePDef: () => 2000, fetchMAtk: () => 200, fetchMaxLoad: () => 100000,
        fetchIsOnline: () => true, isDead: () => false,
        state: { fetchDead: () => false, fetchTowards: () => false, fetchHits: () => false,
            fetchCasts: () => false, fetchSeated: () => false, setCasts() {} },
        backpack: { fetchItems: () => [], fetchTotalLoad: () => 0, fetchTotalAdena: () => 1000000,
            fetchTotalWeaponKind: () => 'Weapon.Sword', fetchItemFromSelfId: () => null },
        automation: { abortAll() {} }, select() {}, unselect() {},
        moveTo(move) { session.moves.push(move); }
    };
    const session = { actor: bot, accountId: 'bot_hunt_continuation', plan: 'hunting', currentSpot: primary, moves: [], trips: [], attacks: [],
        coldLifeState: { characterId: id, activity: 'hunting', spotId: primary.id, loc: { ...loc },
            stats: { classId: 6, decisionSeq: 1, ...stats }, inventory: {} },
        heldEconomy: { decided: true, network: { activity: chosen }, stock: () => ({ itemId: 0, usePerHour: 0 }) } };
    bot.session = session;
    session.botStatus = { available: true, mode: 'hunting', characterId: id, classId: 6, level: 57,
        loc: { ...loc }, blockers: [], nearby: { attackableNpcs: 0, eligibleAttackableNpcs: 0 } };
    const ai = { say() {}, getRandomPhrase: () => '', getStatus: s => s.botStatus,
        executeCombat: (s, _bot, npc) => s.attacks.push(npc.fetchId()),
        getClosestTown: () => ({ name: 'Oren', x: town.locX, y: town.locY, z: town.locZ }) };
    return { session, bot, ai, loc, tick: () => Hunting.tick(session, bot, {}, ai) };
}
function npcNear(point) {
    return { fetchId: () => 990101, fetchSelfId: () => 990101, fetchName: () => 'Local mob',
        fetchLocX: () => point.locX + 100, fetchLocY: () => point.locY, fetchLocZ: () => point.locZ,
        fetchLevel: () => 57, fetchKind: () => 'Monster', fetchAttackable: () => true, isDead: () => false,
        fetchHp: () => 500, fetchMaxHp: () => 500, fetchPAtk: () => 100, fetchPDef: () => 100,
        fetchMDef: () => 100 };
}
const tests = [];
function test(name, work) { tests.push({ name, work }); }

test('a body on the spot the worker chose, not its leaf\'s, continues native local combat', () => {
    const f = fixture(alternative.center, leaf, { huntSpot: { spotId: alternative.id } });
    f.session.currentSpot = alternative;
    f.session.coldLifeState.spotId = alternative.id;
    available = [npcNear(alternative.center)];
    f.session.botStatus.nearby = { attackableNpcs: 1, eligibleAttackableNpcs: 1 };
    assert.equal(Decision.suggest(f.session.botStatus, f.session).action, 'search_locally');
    f.tick();
    assert.deepEqual(f.session.trips, [], 'the chosen spot starts no new field trip');
    assert.deepEqual(f.session.attacks, [990101], 'the early hunting decision must allow the local fight');
    assert.equal(f.session.currentSpot.id, alternative.id);
    assert.equal(searchCalls.length, 0, 'an accepted occupation needs no independent spot search');
});

test('a safe blue mob starts the next fight instead of a search walk', () => {
    const f = fixture(primary.center);
    available = [{ ...npcNear(primary.center), fetchLevel: () => 42,
        fetchLocX: () => primary.center.locX + 1800 }];
    f.tick();
    assert.deepEqual(f.session.attacks, [990101]);
    assert.deepEqual(f.session.moves, [], 'a nearby safe target must prevent idle wandering');
    assert.deepEqual(f.session.trips, [], 'the next fight needs no return to the spot center');
    assert(f.session.lastTargetEvaluation.score < 0);
    assert.equal(f.session.noTargetTicks, 0);
});

test('an expanded search keeps nearby mobs across the spot boundary', () => {
    const edge = { ...primary.center, locX: 155950 };
    for (const [distance, height] of [[100, 0], [2400, 1000]]) {
        const f = fixture(edge);
        f.session.noTargetTicks = 2;
        available = [{ ...npcNear(edge), fetchLocX: () => edge.locX + distance,
            fetchLocZ: () => edge.locZ + height }];
        assert.equal(Spots.containsLocation(primary, { ...edge, locX: edge.locX + distance }), false);
        f.tick();
        assert.deepEqual(f.session.attacks, [990101], 'expanding the search must retain the ordinary local radius');
        assert.deepEqual(f.session.moves, []);
    }
});

test('an expanded search does not chase distant mobs on another spot', () => {
    const edge = { ...primary.center, locX: 155950 };
    const f = fixture(edge);
    f.session.noTargetTicks = 2;
    available = [{ ...npcNear(edge), fetchLocX: () => edge.locX + 3000 }];
    f.tick();
    assert.deepEqual(f.session.attacks, []);
    assert.equal(f.session.huntingTargetScan.attackableNpcs, 0);
});

test('a stale field and stale status coordinates cannot strand the body in town', () => {
    const f = fixture(town, leaf, { huntSpot: { spotId: primary.id } });
    assert.equal(Spots.findCurrentSpot(town), null, 'the town has no hunting sector in this catalogue');
    f.session.botStatus.loc = { ...primary.center };
    assert.equal(Decision.suggest(f.session.botStatus, f.session).spot?.id, primary.id);
    f.tick();
    assert.deepEqual(f.session.trips, [primary.id], 'the real actor location requires a return route');
    assert.equal(searchCalls.length, 0, 'a selected hunt keeps its destination');
});

test('returning from town goes where the worker\'s choice names, not the leaf\'s field', () => {
    const f = fixture(town, leaf, { huntSpot: { spotId: alternative.id } });
    f.session.currentSpot = alternative;
    assert.equal(Decision.suggest(f.session.botStatus, f.session).spot?.id, alternative.id);
    f.tick();
    assert.deepEqual(f.session.trips, [alternative.id]);
});

test('the ground it stands on cannot override a newly chosen hunt', () => {
    const f = fixture(alternative.center, leaf, { huntSpot: { spotId: primary.id } });
    f.session.currentSpot = alternative;
    assert.equal(Decision.suggest(f.session.botStatus, f.session).spot?.id, primary.id);
});

test('a first worker answer is awaited separately from an accepted empty occupation', () => {
    const f = fixture(town, null);
    f.session.pendingFarmDepartureAnnouncement = true;
    f.session.heldEconomy.decided = false;
    assert.equal(Decision.suggest(f.session.botStatus, f.session).action, 'search_locally');
    assert.equal(searchCalls.length, 0);
});

test('a visit\'s end sends a collector where the worker\'s route publishes, and waits while its raise is unanswered', () => {
    const plan = { status: 'active', strategy: 'direct_drop', next: { spotId: alternative.id } };
    const f = fixture(town, null, { ...holds(primary), equipmentPlan: plan, huntSpot: { spotId: alternative.id } });
    f.session.pendingFarmDepartureAnnouncement = true;
    assert.equal(Decision.suggest(f.session.botStatus, f.session).spot?.id, alternative.id,
        'the published spot: the source the route takes');
    // The visit's end raised in its bag (goal_done:visit) and the worker has not answered: the
    // answer may name another spot, so it does not walk to the old one and turn.
    f.session.nearRaise = { seq: 1, names: [{ name: 'goal_done:visit', payload: null, seq: 1 }], impossible: false };
    assert.equal(Decision.suggest(f.session.botStatus, f.session).reason, 'awaiting_hunt_answer');
    Events.settle(f.session, { raiseSeq: 1 });
    assert.equal(Decision.suggest(f.session.botStatus, f.session).spot?.id, alternative.id, 'the answer came: it goes');
    // Only a raise that may move the spot stops it: its buffs ended or a board line's look
    // failed wake no decision the spot reads, its gear changed does.
    f.session.nearRaise = { seq: 2, names: [{ name: 'buffs_expired', payload: null, seq: 2 },
        { name: 'goal_failed:line', payload: null, seq: 2 }], impossible: false };
    assert.equal(Decision.suggest(f.session.botStatus, f.session).spot?.id, alternative.id,
        'its buffs ended: it keeps walking to its spot');
    f.session.nearRaise.names.push({ name: 'gear_changed', payload: null, seq: 2 });
    assert.equal(Decision.suggest(f.session.botStatus, f.session).reason, 'awaiting_hunt_answer',
        'its gear changed: it waits for the answer');
    f.session.nearRaise = null;
    assert.equal(searchCalls.length, 0, 'main searches no spot');
});

test('a body\'s visit end reads its place and party as a far row\'s does', () => {
    // Death pressure at the spot it hunted rules that spot out, as for a far bot.
    const pressed = fixture(town, null, { ...holds(primary),
        spotRisk: { version: 2, spotId: primary.id, windowFights: 3, windowWins: 0, windowDeaths: 2 } });
    pressed.session.pendingFarmDepartureAnnouncement = true;
    assert.equal(Decision.suggest(pressed.session.botStatus, pressed.session).action, 'search_locally',
        'not back to the spot that killed it');
    // A party member's hunt is its party's: its own earning answer names none.
    const member = fixture(town, null, holds(primary));
    member.session.pendingFarmDepartureAnnouncement = true;
    member.session.hotBackgroundPartyId = 'hunt-continuation-party';
    assert.equal(Decision.suggest(member.session.botStatus, member.session).action, 'search_locally',
        'a party member is not sent to its solo answer');
    // Nor to its own gear plan's source the route took for it alone.
    const plan = { status: 'active', strategy: 'direct_drop', next: { spotId: alternative.id } };
    const collector = fixture(town, null, { ...holds(primary), equipmentPlan: plan, huntSpot: { spotId: alternative.id } });
    collector.session.pendingFarmDepartureAnnouncement = true;
    collector.session.hotBackgroundPartyId = 'hunt-continuation-party';
    assert.equal(Events.heldSpotId(collector.session), null, 'a party member\'s hunt is its party\'s, not its plan\'s source');
    assert.equal(Decision.suggest(collector.session.botStatus, collector.session).action, 'search_locally',
        'a party member is not sent to its solo gear source');
});

test('a completed shopping visit with an accepted null leaf starts the farming route', async () => {
    const f = fixture(town, null, holds(primary));
    f.session.plan = 'shopping';
    f.session.shoppingLiveShotStopChecked = true;
    f.session.shoppingTarget = { town: 'Oren' };
    f.session.dataSendToOthers = () => {};
    const timers = [], restoreAt = restores.length;
    try {
        stub(global, 'setTimeout', fn => { timers.push(fn); return 1; });
        stub(Events, 'raiseDecision', () => {});
        stub(invoke('GameServer/Bot/Population/BotLifeState'), 'hotRow', () => ({ phase: 'hot' }));
        const Shots = invoke('GameServer/Inventory/ShotStock');
        stub(Shots, 'planForActor', () => ({ selfId: 1835 }));
        stub(Shots, 'purchaseActorRestock', async () => ({ ok: true, delta: 0, cost: 0 }));
        const Restock = invoke('GameServer/Bot/Economy/NpcRestockPlan');
        stub(Restock, 'quoteFor', () => null);
        stub(Restock, 'purchaseForActor', async () => ({ ok: true, receipts: [] }));
        const Potions = invoke('GameServer/Bot/AI/HealingPotionStock');
        stub(Potions, 'purchasePotionFor', () => ({ selfId: 1060 }));
        stub(Potions, 'localNpcPrice', () => 0);
        stub(invoke('GameServer/Network/Response'), 'skillStarted', () => Buffer.alloc(0));
        stub(invoke('GameServer/Bot/AI/BotEventJournal'), 'record', async () => {});
        Shopping.scheduleRestock(f.session, f.bot, {}, f.ai);
        assert.equal(timers.length, 2);
        await timers.shift()(); await timers.shift()();
        assert.equal(f.session.plan, 'hunting');
        assert.equal(f.session.pendingFarmDepartureAnnouncement, true);
        // The worker may accept no new wish after the purchase. The town
        // continuation must still dispatch real farming travel in HuntingState.
        f.session.currentSpot = null;
        f.tick();
        assert.deepEqual(f.session.trips, [primary.id], 'the bot returns to its held earning answer');
        assert.equal(searchCalls.length, 0, 'main searches no spot');
        assert.equal(f.session.pendingFarmDepartureAnnouncement, undefined, 'departure is consumed once');
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('an accepted empty occupation in the field keeps local hunting', () => {
    const f = fixture(alternative.center, null);
    f.session.currentSpot = alternative;
    assert.equal(Decision.suggest(f.session.botStatus, f.session).action, 'search_locally');
    assert.equal(searchCalls.length, 0, 'an empty NPC scan in the field is not a new route request');
});

test('an unreachable sale route yields to local hunting during its retry', () => {
    const f = fixture(primary.center, null);
    const restoreAt = restores.length;
    try {
        f.session.plan = 'shopping';
        f.session.shoppingTarget = { actorId: 12345, name: 'Remote buyer', town: 'Giran',
            locX: 83510, locY: 148120, locZ: -3400 };
        f.session.shoppingEquipmentPlanChecked = true;
        f.session.shoppingWarehouseDone = true;
        f.session.shoppingLiveBuyerChecked = true;
        stub(invoke('GameServer/Bot/AI/TownNpcApproach'), 'plan', () => null);
        stub(invoke('GameServer/Bot/AI/CompanionNavigationRecovery'), 'move', () => ({ status: 'exhausted' }));
        Shopping.tick(f.session, f.bot, {}, f.ai);
        assert.equal(f.session.plan, 'hunting');
        assert.equal(f.session.shoppingTarget, undefined);
        assert(f.session.townWalkFailed, 'a plain sale route that found no way is not walked again from this ground');
        const travel = invoke('GameServer/Bot/AI/BotTownTravel');
        assert.equal(travel.request(f.session, f.bot, f.ai, 'Sell loot.'), 'deferred');
        assert.deepEqual(f.session.moves, [], 'a failed route cannot restart on the next tick');
        stub(invoke('GameServer/Bot/Economy/ItemDisposition'), 'inventoryCleanupNeed',
            () => ({ reason: 'npc_only_inventory' }));
        available = [npcNear(primary.center)];
        f.tick();
        assert.equal(f.session.plan, 'hunting', 'forced cleanup must let the bot hunt while its route waits');
        assert.deepEqual(f.session.attacks, [990101]);
        assert.deepEqual(f.session.moves, []);
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('an accepted empty occupation can leave town without a remembered field or announcement', () => {
    const f = fixture(town, null, holds(primary));
    f.session.currentSpot = null;
    f.tick();
    assert.deepEqual(f.session.trips, [primary.id]);
    assert.equal(searchCalls.length, 0);
});

test('with no held earning spot, or one it could not reach, a body in town waits for its answer', () => {
    const none = fixture(town, null);
    none.session.currentSpot = null;
    none.tick();
    assert.deepEqual(none.session.trips, []);
    assert.equal(Decision.suggest(none.session.botStatus, none.session).reason, 'no_hunting_route');
    const marked = fixture(town, null, { ...holds(primary), spotMarks: [{ spotId: primary.id, reason: 'walk_timeout', answer: 1 }] });
    marked.session.currentSpot = null;
    marked.tick();
    assert.deepEqual(marked.session.trips, [], 'a spot it could not reach is not walked to again');
    assert.equal(searchCalls.length, 0, 'and main searches no other');
});

test('a held answer with no spot asks once more, then rests in town: never a loop', () => {
    const empty = at => ({ woken: 0, earning: { spotId: null, shots: true, income: 0, expected: 0, earning: 0, error: 0, at } });
    const f = fixture(town, null, empty(1));
    f.session.currentSpot = null;
    // The body's stats are replaced at each write (DecisionEvents.replaceStats): read them fresh.
    const stats = () => f.session.coldLifeState.stats, raised = () => Number(stats().situationSeq || 0);
    const noSpot = () => Situations.counts().raised['earning:no_spot'] || 0;
    assert.equal(Decision.suggest(f.session.botStatus, f.session).reason, 'no_hunting_route');
    assert(Situations.woken(stats(), 'earning_spot'), 'it asks the decision again (spot_empty)');
    assert.equal(raised(), 1);
    Decision.suggest(f.session.botStatus, f.session);
    assert.equal(raised(), 1, 'once per answer');
    const before = noSpot();
    f.session.coldLifeState = { ...f.session.coldLifeState, stats: { ...stats(), ...empty(2) } }; // the answer to its ask: still none
    assert.equal(Decision.suggest(f.session.botStatus, f.session).reason, 'no_hunting_spot', 'it rests in town');
    Decision.suggest(f.session.botStatus, f.session);
    assert.equal(noSpot(), before + 1, 'counted once');
    assert.equal(raised(), 1, 'and asks no more');
    assert.equal(searchCalls.length, 0);
});

test('a body that arrived on a neighbouring cell of its spot does not walk again', () => {
    // A spot whose center lies just past a cell border: the body on the cell before it stands on its ground.
    const border = { ...primary, id: '26_12', name: 'Border field', center: { locX: 156200, locY: 74719, locZ: -3276 } };
    const restoreAt = restores.length;
    try {
        stub(Spots, 'ensureIndexed', () => [primary, alternative, border]);
        const f = fixture({ ...border.center, locX: 155700 }, { activity: 'hunting', spotId: border.id });
        assert.equal(Spots.findCurrentSpot(f.loc)?.id, primary.id, 'fixture: its cell is the neighbour\'s');
        assert.notEqual(Decision.suggest(f.session.botStatus, f.session).action, 'move_to_spot', 'it has arrived: no relocation');
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('an errand holds a body that arrived off its spot\'s cell: it does not walk again', () => {
    // A walk ends within the arrival radius of the spot's center, here on a neighbouring cell with no
    // spot: the body stands on its spot (SpotService.standingSpot, the cold worker's rule) and its errand runs.
    const edge = { ...primary, id: '27_12', name: 'Edge field', center: { locX: 162300, locY: 74719, locZ: -3276 } };
    const pvp = { activity: 'pvp', targetId: 7, rootKey: 'scores:7' };
    const restoreAt = restores.length;
    try {
        stub(Spots, 'ensureIndexed', () => [primary, alternative, edge]);
        const f = fixture({ ...edge.center, locX: 161600 }, pvp, { huntSpot: { spotId: edge.id } });
        f.session.currentSpot = edge;
        assert.equal(Spots.findCurrentSpot(f.loc), null, 'fixture: no spot on its cell');
        const decision = Decision.suggest(f.session.botStatus, f.session);
        assert.equal(decision.action, 'continue_occupation', 'no walk to the spot it stands on');
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('a deferred purchase recovers from an empty field without losing its wish or cancelling the trip', () => {
    const purchase = { activity: 'shopping', rootKey: 'power:148:7', itemId: 1459,
        amount: 24, town: 'Aden', kind: 'buy', sourceType: 'afk' };
    const f = fixture(alternative.center, purchase, holds(primary));
    f.session.currentSpot = alternative;
    const restoreAt = restores.length;
    try {
        stub(invoke('GameServer/Bot/AI/BotTownTravel'), 'request', () => 'deferred'); // its trip deferred (a fight, its road)
        // Its ground admits none of its fights (the hunt's own look, groundLook).
        stub(invoke('GameServer/Bot/AI/BotTargetMatchup'), 'admitsNone', () => true);
        available = [];
        f.tick();
        assert.deepEqual(f.session.trips, [], 'an ordinary empty scan must not reroute a deferred errand');
        assert.equal(searchCalls.length, 0);
        f.session.noTargetTicks = 3;
        f.tick();
        const stats = f.session.coldLifeState.stats;
        assert(Situations.woken(stats, 'earning_spot'), 'sustained empty scans on ground that admits none raise spot_empty');
        assert.equal(stats.emptyGround, alternative.id, 'once a stay');
        assert.deepEqual(f.session.trips, [primary.id], 'and it walks to its held earning answer');
        assert.equal(searchCalls.length, 0, 'main searches no recovery ground');
        assert.equal(f.session.heldEconomy.network.activity, purchase, 'the acquisition wish stays held');
        assert.equal(f.session.spotRelocation.deferredOccupation, Decision.occupationKey(purchase));
        // A worker can republish the same logical wish in another object.
        f.session.heldEconomy.network.activity = { ...purchase };
        f.tick();
        assert.deepEqual(f.session.trips, [primary.id], 'the same deferred wish must let its recovery journey finish');
        assert(f.session.spotRelocation);
        assert.deepEqual(f.session.attacks, []);
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('a deferred errand whose held answer is its own empty ground raises once and stays', () => {
    const f = fixture(alternative.center, { activity: 'shopping', itemId: 1459, amount: 24, town: 'Aden' }, holds(alternative));
    f.session.currentSpot = alternative;
    const restoreAt = restores.length;
    try {
        stub(invoke('GameServer/Bot/AI/BotTownTravel'), 'request', () => 'deferred'); // its trip deferred (a fight, its road)
        stub(invoke('GameServer/Bot/AI/BotTargetMatchup'), 'admitsNone', () => true);
        f.session.huntingTargetScan = { eligibleAttackableNpcs: 0 };
        for (let n = 0; n < 2; n++) {
            f.session.noTargetTicks = 3;
            f.tick();
        }
        assert.equal(f.session.coldLifeState.stats.situationSeq, 1, 'spot_empty is raised once a stay');
        assert.deepEqual(f.session.trips, [], 'its held answer is where it stands: it waits for the next one');
        assert.equal(searchCalls.length, 0);
        assert.equal(f.session.heldEconomy.network.activity.activity, 'shopping');
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('unsafe ground raises spot_dangerous once and walks to the held spot, else stands off', () => {
    // The body stands on party ground (inside its arrival radius, on no other spot's cell).
    const partyField = { locX: 90000, locY: 20000, locZ: -3000 };
    const unsafe = { ...alternative, id: 'unsafe-ground', name: 'Party ground', center: { ...partyField },
        tags: ['party_required'], tagsAuthoritative: true };
    const restoreAt = restores.length;
    stub(Spots, 'ensureIndexed', () => [primary, alternative, unsafe]);
    try {
        // The worker publishes the leaf's spot when it may hunt there (BotRoute.huntSpot).
        const onUnsafe = chosen => {
            const f = fixture(partyField, chosen, chosen.spotId === primary.id ? { huntSpot: { spotId: primary.id } } : {});
            f.session.currentSpot = unsafe;
            return f;
        };
        const leaving = onUnsafe(leaf);
        leaving.tick();
        assert(Situations.woken(leaving.session.coldLifeState.stats, 'earning_spot'), 'spot_dangerous wakes the earning spot');
        assert.deepEqual(leaving.session.trips, [primary.id], 'the held spot is other ground it may hunt: it goes');
        const waiting = onUnsafe({ activity: 'hunting', spotId: unsafe.id });
        waiting.tick(); waiting.tick();
        assert.deepEqual(waiting.session.trips, [], 'no other held spot: it stands off');
        assert.equal(waiting.session.lastDecision.action, 'avoid_hunting_ground');
        assert.equal(waiting.session.coldLifeState.stats.situationSeq, 1, 'raised once a ground');
        assert.equal(searchCalls.length, 0, 'main searches no spot');
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('a pending bounded visibility scan keeps ownership until its candidates are checked', () => {
    const purchase = { activity: 'shopping', itemId: 1459, amount: 24, town: 'Aden' };
    const f = fixture(alternative.center, purchase);
    f.session.deferredOccupation = Decision.occupationKey(purchase);
    f.session.noTargetTicks = 4;
    f.session.huntingTargetScan = { eligibleAttackableNpcs: 10 };
    f.session.huntTargetScanPending = true;
    assert.equal(Decision.suggest(f.session.botStatus, f.session).action, 'continue_occupation');
    assert.equal(searchCalls.length, 0, 'a partially checked scan is not evidence of an empty field');
});

test('a deferred errand leaves only ground that admits none of its fights, as a hunt does', () => {
    const f = fixture(alternative.center, { activity: 'shopping', itemId: 1459, amount: 24, town: 'Aden' });
    f.session.currentSpot = alternative;
    const restoreAt = restores.length;
    try {
        stub(invoke('GameServer/Bot/AI/BotTownTravel'), 'request', () => 'deferred'); // its trip deferred (a fight, its road)
        stub(invoke('GameServer/Geodata/GeodataEngine'), 'canWalkStraight', () => false);
        Object.assign(f.session.coldLifeState.stats, holds(primary));
        available = [npcNear(alternative.center)];
        for (let i = 0; i < 4; i++) f.tick();
        assert.deepEqual(f.session.attacks, []);
        assert(f.session.huntingTargetScan.eligibleAttackableNpcs > 0, 'the ranked mob exists, but is hidden behind a wall');
        assert.deepEqual(f.session.trips, [], 'ground whose spawns admit its fights is not empty for it (groundLook)');
        assert.equal(f.session.coldLifeState.stats.situationSeq, undefined, 'and raises nothing');
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('a deferred purchase still hunts a safe local mob without taking a recovery trip', () => {
    const f = fixture(primary.center, { activity: 'shopping', itemId: 1459, amount: 24, town: 'Aden' });
    const restoreAt = restores.length;
    try {
        stub(invoke('GameServer/Bot/AI/BotTownTravel'), 'request', () => 'deferred'); // its trip deferred (a fight, its road)
        available = [npcNear(primary.center)];
        f.tick();
        assert.deepEqual(f.session.attacks, [990101]);
        assert.deepEqual(f.session.trips, []);
        assert.equal(searchCalls.length, 0);
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('a solo hunt prefers its planned mob (gear plan or drop) on the spot and otherwise hunts the spot\'s other mobs, as the cold kill draw does', () => {
    const drop = { activity: 'hunting', spotId: alternative.id, itemId: 167, amount: 1, npcId: 990202 };
    const planned = (point, level = 57) => ({ ...npcNear(point), fetchId: () => 990202, fetchSelfId: () => 990202,
        fetchName: () => 'Planned mob', fetchLocX: () => point.locX + 600, fetchLevel: () => level });
    const BotManager = invoke('GameServer/Bot/BotManager');
    // Another solo hunter already fighting the planned mob.
    const rival = { plan: 'hunting', currentTargetId: 990202, actor: { state: { fetchDead: () => false } } };
    const cases = [
        { why: 'on ground without the planned mob the hunter takes the spot\'s mob instead of standing idle',
            entries: [990101], mobs: [npcNear(primary.center)], expected: 990101 },
        { why: 'on ground that spawns it the planned mob wins over a nearer one',
            mobs: [npcNear(primary.center), planned(primary.center)], expected: 990202 },
        { why: 'a planned mob another hunter fights leaves the hunter the spot\'s other mob',
            mobs: [npcNear(primary.center), planned(primary.center)], sessions: [rival], expected: 990101 },
        { why: 'a planned mob the hunter cannot take leaves it the spot\'s other mob',
            mobs: [npcNear(primary.center), planned(primary.center, 70)], expected: 990101 },
        { why: 'a gear plan\'s next hunt is the planned mob on its spot, without a drop leaf',
            chosen: leaf, stats: { equipmentPlan: { status: 'active', next: { kind: 'material_drop', spotId: primary.id, npcId: 990202 } } },
            mobs: [npcNear(primary.center), planned(primary.center)], expected: 990202 },
        { why: 'a planned mob standing off the bot\'s spot is not preferred over the spot\'s mob',
            mobs: [npcNear(primary.center), planned({ ...primary.center, locX: 155500 })], expected: 990101 },
        { why: 'a planned mob the bot is not ready for now goes after the fights it is ready for',
            mobs: [npcNear(primary.center), { ...planned(primary.center), fetchHp: () => 5000, fetchMaxHp: () => 5000 }],
            expected: 990101 }
    ];
    const restoreAt = restores.length;
    try {
        // Readiness reads what the bot has now, the scorer a whole bar: a 5000 HP mob
        // stands for a fight longer than the bot's reserve now, one the scorer still admits.
        const Readiness = invoke('GameServer/Bot/AI/BotEncounterReadiness');
        const evaluate = Readiness.evaluate;
        stub(Readiness, 'evaluate', (remaining, target, ...rest) => target.maxHp >= 5000
            ? { ready: false, reason: 'no_reserve' } : evaluate(remaining, target, ...rest));
        for (const { why, entries = [990101, 990202], chosen = drop, stats = {}, mobs, sessions = [], expected } of cases) {
            const here = { ...primary, npcEntries: entries.map(selfId => ({ selfId, count: 5 })) };
            const spots = [here, alternative];
            stub(Spots, 'ensureIndexed', () => spots);
            stub(BotManager, 'sessions', sessions);
            const f = fixture(primary.center, chosen, { huntSpot: { spotId: primary.id }, ...stats });
            f.session.currentSpot = here;
            available = mobs;
            f.tick();
            assert.deepEqual(f.session.attacks, [expected], why);
            assert.deepEqual(f.session.trips, []);
        }
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('deferred scroll restocking can hunt a safe local mob below the ordinary level floor', () => {
    const f = fixture(primary.center, { activity: 'shopping', rootKey: 'stock:scrolls',
        itemId: 736, amount: 1, town: 'Aden' });
    const restoreAt = restores.length;
    try {
        stub(invoke('GameServer/Bot/AI/BotTownTravel'), 'request', () => 'deferred'); // its trip deferred (a fight, its road)
        available = [{ ...npcNear(primary.center), fetchLevel: () => f.bot.fetchLevel() - 16 }];
        f.tick();
        assert.deepEqual(f.session.attacks, [990101], 'a proven-safe local fight beats another empty wander');
        assert.deepEqual(f.session.trips, []);
        assert.deepEqual(f.session.moves, []);
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('a player\'s spot command is the body\'s held answer at once, raised for the background thread', () => {
    const f = fixture(primary.center, leaf, holds(primary));
    const restoreAt = restores.length;
    try {
        const Life = invoke('GameServer/Bot/Population/BotLifeState');
        stub(Life, 'cachedState', () => ({ phase: 'hot' }));
        stub(Life, 'notifyNearFacts', () => {});
        Events.raiseDecision(f.session, 'player_command', { payload: { spotId: alternative.id, at: 1 } });
        assert.equal(f.session.coldLifeState.stats.earning.spotId, alternative.id, 'the commanded spot is held');
        assert.equal(f.session.coldLifeState.stats.earning.earning, 1000, 'with the bot\'s hour kept');
        assert.equal(Events.heldSpotId(f.session), 'pending',
            'a visit\'s end or a body leaving its ground waits for the worker to publish the commanded spot');
        assert.deepEqual(f.session.nearRaise.names.map(entry => entry.name), ['player_command'], 'it rides the body\'s bag');
        assert.equal(Decision.suggest(f.session.botStatus, f.session).reason, 'awaiting_command_answer',
            'the card naming the old spot does not pull it back while the answer is pending');
        assert.equal(searchCalls.length, 0, 'no search');
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('a body never waits for a command answer that will not come', () => {
    const f = fixture(primary.center, leaf, holds(primary));
    const restoreAt = restores.length;
    const FailureLog = require('../src/FailureLog');
    const failures = site => FailureLog.snapshot()?.[site] || 0;
    try {
        const Life = invoke('GameServer/Bot/Population/BotLifeState');
        let phase = 'hot';
        stub(Life, 'cachedState', () => ({ phase }));
        stub(Life, 'notifyNearFacts', () => {});
        const command = () => {
            Events.raiseDecision(f.session, 'player_command', { payload: { spotId: alternative.id, at: 1 } });
            f.session.nearRaise.commandPost = 7; // the post that carried it (detectNear stamps it)
        };
        const waits = () => Decision.suggest(f.session.botStatus, f.session).reason === 'awaiting_command_answer';
        command();
        assert(waits(), 'fixture: the command waits');
        Events.settle(f.session, { raiseSeq: f.session.nearRaise.seq - 1, nearSeq: 6 });
        assert(waits(), 'an answer to an earlier post leaves it waiting');
        Events.settle(f.session, { raiseSeq: f.session.nearRaise.commandSeq, nearSeq: 7 });
        assert(!waits(), 'the answer that took it ends the wait');
        command();
        const lost = failures('near.command_lost');
        Events.settle(f.session, { raiseSeq: f.session.nearRaise.commandSeq - 1, nearSeq: 7 });
        assert(!waits(), 'an answer to its post without it ends the wait');
        assert.equal(failures('near.command_lost'), lost + 1, 'counted');
        command();
        const dropped = failures('near.command_dropped');
        phase = 'cold';
        assert(!waits(), 'a body no longer near waits for nothing');
        assert.equal(failures('near.command_dropped'), dropped + 1, 'counted');
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('a body whose command was lost walks to its published spot instead of waiting for it', () => {
    const restoreAt = restores.length;
    try {
        const Life = invoke('GameServer/Bot/Population/BotLifeState');
        stub(Life, 'cachedState', () => ({ phase: 'hot' }));
        stub(Life, 'notifyNearFacts', () => {});
        let posts = true;
        stub(Life, 'nearPosts', () => posts);
        // Lost on the way: the answer to its post came without it. Or never posted: a body that posts nothing.
        for (const lose of ['answered', 'never_posted']) {
            const f = fixture(alternative.center, leaf, holds(primary));
            f.session.currentSpot = alternative;
            posts = lose === 'answered';
            Events.raiseDecision(f.session, 'player_command', { payload: { spotId: alternative.id, at: 1 } });
            if (lose === 'answered') {
                f.session.nearRaise.commandPost = 7;
                Events.settle(f.session, { raiseSeq: f.session.nearRaise.commandSeq - 1, nearSeq: 7 });
            }
            assert.equal(f.session.coldLifeState.stats.earning.command, true, `fixture (${lose}): its stats still name the command`);
            const decision = Decision.suggest(f.session.botStatus, f.session);
            assert.equal(decision.action, 'move_to_spot', `${lose}: it does not wait for a spot the worker never heard of`);
            assert.equal(decision.spot?.id, primary.id, `${lose}: the worker's published spot`);
        }
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('an unreachable mark, a pending command, survival and explicit non-hunting work keep their priority', () => {
    const f = fixture(town, leaf, { huntSpot: { spotId: primary.id } });
    const stats = f.session.coldLifeState.stats;
    stats.spotMarks = [{ spotId: primary.id, reason: 'walk_route_unavailable', answer: null }];
    assert.equal(Decision.suggest(f.session.botStatus, f.session).action, 'search_locally', 'a spot it could not reach is not walked to');
    stats.spotMarks = null;
    assert.equal(Decision.suggest(f.session.botStatus, f.session).action, 'move_to_spot');
    const restoreAt = restores.length;
    try {
        stub(invoke('GameServer/Bot/Population/BotLifeState'), 'cachedState', () => ({ phase: 'hot' }));
        f.session.nearRaise = { seq: 1, commandSeq: 1, names: [{ name: 'player_command', payload: { spotId: alternative.id }, seq: 1 }] };
        assert.equal(Decision.suggest(f.session.botStatus, f.session).reason, 'awaiting_command_answer',
            'a player\'s command waits for its answer, not the spot its card still names');
    } finally { while (restores.length > restoreAt) restores.pop()(); }
    f.session.nearRaise = null;
    assert.equal(Decision.suggest({ ...f.session.botStatus, blockers: ['low_hp'] }, f.session).action, 'rest');
    // Its errand holds it on its ground (in town it holds nothing: see below).
    f.session.heldEconomy.network.activity = { activity: 'shopping', town: 'Oren' };
    Object.assign(f.loc, primary.center);
    assert.equal(Decision.suggest(f.session.botStatus, f.session).action, 'continue_occupation');
});

test('an errand does not hold a body pushed off its ground: it walks to its spot', () => {
    // A stronger arrival displaced it (the contest's mark on the ground it stands on): it may not
    // hunt there, so the errand starts from the spot the worker publishes, as a far bot's does.
    const selling = { activity: 'selling', rootKey: 'money:liquidate' };
    const f = fixture(alternative.center, selling, holds(primary));
    f.session.currentSpot = alternative;
    assert.equal(Decision.suggest(f.session.botStatus, f.session).action, 'continue_occupation', 'fixture: its ground holds it');
    f.session.coldLifeState.stats.spotMarks = [{ spotId: alternative.id, reason: 'contest_lost' }];
    const decision = Decision.suggest(f.session.botStatus, f.session);
    assert.equal(decision.action, 'move_to_spot', 'pushed off: the errand no longer holds it');
    assert.equal(decision.spot?.id, primary.id, 'to the published spot');
    assert.equal(decision.deferredOccupation, Decision.occupationKey(selling), 'the errand kept for the field');
    // Its ground raised empty for it (spot_empty) while the worker publishes another spot: released the same.
    const g = fixture(alternative.center, selling, { ...holds(primary), emptyGround: alternative.id });
    g.session.currentSpot = alternative;
    const emptied = Decision.suggest(g.session.botStatus, g.session);
    assert.equal(emptied.action, 'move_to_spot', 'an emptied ground no longer holds the errand');
    assert.equal(emptied.spot?.id, primary.id, 'to the published spot');
    assert.equal(searchCalls.length, 0, 'main searches no spot');
});

test('a body pushed off its ground with no spot published asks once, as the far trip does', () => {
    // A stronger arrival displaced it (the contest's mark) and its answer names none: its leaf's ground
    // holds no hunt; it asks the decision again (spot_empty) for the worker to send it elsewhere.
    const empty = { woken: 0, earning: { spotId: null, shots: true, income: 0, expected: 0, earning: 0, error: 0, at: 1 } };
    const f = fixture(primary.center, leaf, { ...empty, spotMarks: [{ spotId: primary.id, reason: 'contest_lost' }] });
    assert.equal(Decision.suggest(f.session.botStatus, f.session).reason, 'no_hunting_route', 'its lost ground holds no hunt');
    assert(Situations.woken(f.session.coldLifeState.stats, 'earning_spot'), 'it asks the decision again (spot_empty)');
    assert.equal(searchCalls.length, 0, 'main searches no spot');
});

test('a body on ground it raised empty with no spot asks once and walks where the answer sends it, as the far trip does', () => {
    // Its stay's spot_empty spent (stats.emptyGround) and its answer naming none: that ground holds no
    // hunt, with a hunting leaf or none (a build whose goal funds no step). A streak of empty scans keeps
    // the stay's raise (noTargetTicks).
    const none = at => ({ woken: 0, earning: { spotId: null, shots: true, income: 0, expected: 0, earning: 0, error: 0, at },
        huntSpot: { spotId: null } });
    for (const plan of [leaf, null]) {
        const f = fixture(primary.center, plan, { ...none(1), emptyGround: primary.id });
        f.session.noTargetTicks = 3;
        const stats = () => f.session.coldLifeState.stats, raised = () => Number(stats().situationSeq || 0);
        assert.equal(Decision.suggest(f.session.botStatus, f.session).reason, 'no_hunting_route', 'its ground holds no hunt');
        assert(Situations.woken(stats(), 'earning_spot'), 'it asks the decision again (spot_empty)');
        assert.equal(raised(), 1);
        Decision.suggest(f.session.botStatus, f.session);
        assert.equal(raised(), 1, 'once per answer');
        f.session.coldLifeState = { ...f.session.coldLifeState, stats: { ...stats(), ...holds(alternative) } };
        const walk = Decision.suggest(f.session.botStatus, f.session);
        assert.deepEqual([walk.action, walk.spot?.id], ['move_to_spot', alternative.id], 'it walks to the camp the answer names');
    }
    // A body with no leaf that holds a published camp elsewhere walks there and asks nothing.
    const g = fixture(primary.center, null, { ...holds(alternative), emptyGround: primary.id });
    g.session.noTargetTicks = 3;
    const noSpot = Situations.counts().raised['earning:no_spot'] || 0;
    const walk = Decision.suggest(g.session.botStatus, g.session);
    assert.deepEqual([walk.action, walk.spot?.id], ['move_to_spot', alternative.id], 'its published camp');
    assert(!Situations.woken(g.session.coldLifeState.stats, 'earning_spot'), 'no ask');
    assert.equal(Situations.counts().raised['earning:no_spot'] || 0, noSpot, 'and no false no_spot');
    assert.equal(searchCalls.length, 0, 'main searches no spot');
});

test('a body pushed off its ground with no spot gets ready where it stands, as the cold round does', () => {
    // A summoner short of its summon's MP after a streak of empty scans: the ground admits its fights
    // only with its pet up (the route's view), so it sits rather than search on with nothing to fight.
    const Matchup = invoke('GameServer/Bot/AI/BotTargetMatchup'), Tactics = invoke('GameServer/Bot/AI/SummonerTactics');
    const restoreAt = restores.length, asIs = [{ as: 'is' }], ready = [{ as: 'ready' }];
    try {
        stub(Matchup, 'actorProfiles', () => asIs);
        stub(Matchup, 'actorReadyProfiles', () => ready);
        stub(Matchup, 'spotShares', profiles => profiles);
        stub(Matchup, 'admitsNone', shares => shares === asIs);
        stub(Tactics, 'petRestView', () => null);
        stub(Tactics, 'summonSkills', () => [{ fetchConsumedMp: () => 700 }]);
        stub(Tactics, 'summonSkill', () => null);
        stub(invoke('GameServer/Bot/AI/RestPolicy'), 'restWaitsForMana', () => true);
        const empty = { woken: 0, earning: { spotId: null, shots: true, income: 0, expected: 0, earning: 0, error: 0, at: 1 } };
        const f = fixture(primary.center, leaf, { ...empty, spotMarks: [{ spotId: primary.id, reason: 'contest_lost' }] });
        f.session.actor.fetchMaxMp = () => 1000;
        f.session.noTargetTicks = 3;
        const decision = Decision.suggest(f.session.botStatus, f.session);
        assert.deepEqual([decision.action, decision.reason], ['rest', 'ground_needs_rest'], 'it sits for its MP');
        assert(Situations.woken(f.session.coldLifeState.stats, 'earning_spot'), 'and still asks the decision again (spot_empty)');
        assert.equal(searchCalls.length, 0, 'main searches no spot');
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('a hunter that crosses a cell border keeps its spot: no arrival there, it walks back; a walk\'s end arrives', () => {
    // Its spot's held hunt ground and the next cell's spot: a chase over the line is no
    // arrival on the neighbour (no spot post, no arrival contest there), as a far bot keeps
    // its spot for its whole hunt. Only a walk's end moves the body's spot.
    const home = { ...primary, npcNames: [] };
    const neighbour = { ...home, id: '26_12', name: 'Neighbour field', center: { locX: 159000, locY: 74719, locZ: -3276 } };
    const restoreAt = restores.length;
    try {
        stub(Spots, 'ensureIndexed', () => [home, alternative, neighbour]);
        const posts = [];
        stub(invoke('GameServer/Bot/Population/BotLifeState'), 'notifyNearFacts', (_session, reason) => posts.push(reason));
        const f = fixture({ ...primary.center, locX: 157200 }, leaf, holds(primary));
        f.session.currentSpot = home;
        assert.equal(Spots.findCurrentSpot(f.loc)?.id, neighbour.id, 'fixture: it stands on the next cell\'s spot');
        f.tick();
        assert.equal(f.session.currentSpot.id, primary.id, 'its spot stays the one it hunts');
        assert.deepEqual(posts, [], 'no arrival post for the neighbour');
        assert.equal(f.session.spotRelocation?.spotId, primary.id, 'off its ground with no target, it walks back');
        Object.assign(f.loc, primary.center);
        f.tick();
        assert.equal(f.session.spotRelocation, undefined, 'back on its ground');
        assert.deepEqual(posts, [], 'and back is no arrival either');
        f.session.spotRelocation = { mode: 'walk', method: 'walk', spotId: neighbour.id,
            destination: { ...neighbour.center }, startedAt: Date.now(), lastCommandAt: 0 };
        Object.assign(f.loc, neighbour.center);
        f.tick();
        assert.equal(f.session.currentSpot.id, neighbour.id, 'a walk\'s end on the neighbour is its arrival');
        assert.deepEqual(posts, ['near_spot'], 'posted once');
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('an errand it cannot start in town does not hold the body there: it walks to its spot', () => {
    // The build answered a visit's end with an errand run in the field (pvp): no ground holds the
    // body in town, so it goes hunting where the worker's route publishes, the errand kept.
    const pvp = { activity: 'pvp', targetId: 7, rootKey: 'scores:7' };
    const f = fixture(town, pvp, { huntSpot: { spotId: primary.id } });
    const decision = Decision.suggest(f.session.botStatus, f.session);
    assert.equal(decision.action, 'move_to_spot');
    assert.equal(decision.spot?.id, primary.id, 'to the published spot');
    f.tick();
    assert.deepEqual(f.session.trips, [primary.id], 'the walk starts');
    assert.equal(f.session.spotRelocation?.deferredOccupation, Decision.occupationKey(pvp), 'and the errand does not cancel it');
    assert.equal(f.session.heldEconomy.network.activity, pvp, 'the errand stays held');
    // The visit's end unanswered in its bag: it waits for the answer, not walks and turns.
    const waiting = fixture(town, pvp, { huntSpot: { spotId: primary.id } });
    waiting.session.nearRaise = { seq: 1, names: [{ name: 'goal_done:visit', payload: null, seq: 1 }], impossible: false };
    assert.equal(Decision.suggest(waiting.session.botStatus, waiting.session).reason, 'awaiting_hunt_answer');
    assert.equal(searchCalls.length, 0, 'main searches no spot');
});

test('a hot bot in Dion plaza or on an outleveled camp does not hold a non-hunting leaf over an overlapping spot', () => {
    const dionPlaza = { locX: 15631, locY: 142885, locZ: -2704 };
    const dionField = { locX: 15631, locY: 136000, locZ: -2704 };
    const overlap = {
        ...alternative,
        id: '2_23',
        name: 'Dion overlapping field',
        minLevel: 15,
        maxLevel: 25,
        avgLevel: 21,
        center: { ...dionPlaza }
    };
    const outleveledCamp = {
        ...alternative,
        id: '2_22',
        name: 'Dion outskirts',
        minLevel: 15,
        maxLevel: 25,
        avgLevel: 21,
        center: { ...dionField }
    };
    const errand = { activity: 'shopping', itemId: 1459, amount: 24, town: 'Dion' };
    const restoreAt = restores.length;
    try {
        stub(Spots, 'ensureIndexed', () => [primary, alternative, overlap, outleveledCamp]);
        assert.equal(Spots.findCurrentSpot(dionPlaza)?.id, overlap.id, 'fixture: raw SpotService overlaps Dion plaza');

        const inDion = fixture(dionPlaza, errand, holds(primary));
        inDion.session.currentSpot = overlap;
        const dionDecision = Decision.suggest(inDion.session.botStatus, inDion.session);
        assert.equal(dionDecision.action, 'move_to_spot', 'town plaza must not hold occupation over overlapping spot');
        assert.equal(dionDecision.spot?.id, primary.id, 'routes to held spot from Dion plaza');

        const onOutleveled = fixture(dionField, errand, holds(primary));
        onOutleveled.session.currentSpot = outleveledCamp;
        const outleveledDecision = Decision.suggest(onOutleveled.session.botStatus, onOutleveled.session);
        assert.equal(outleveledDecision.action, 'move_to_spot', 'outleveled camp must release occupation to held spot');
        assert.equal(outleveledDecision.spot?.id, primary.id, 'routes to held spot from outleveled camp');

        const onSuitable = fixture(alternative.center, errand, holds(primary));
        onSuitable.session.currentSpot = alternative;
        assert.equal(Decision.suggest(onSuitable.session.botStatus, onSuitable.session).action, 'continue_occupation',
            'positive control: non-outleveled non-town camp still holds occupation');
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('a town plaza overlapping a target spot does not falsely satisfy arrival, walk completion, or near fight spot risk', () => {
    const BotRoute = invoke('GameServer/Bot/Population/BotRoute');
    const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
    const tiPlaza = { locX: -84108, locY: 244604, locZ: -3728 };
    const tiField = { locX: -88500, locY: 241000, locZ: -3728 };
    const tiSpot = {
        ...alternative,
        id: '-15_40',
        name: 'Talking Island outskirts',
        npcNames: [],
        minLevel: 55,
        maxLevel: 59,
        avgLevel: 57,
        center: { ...tiField }
    };
    const tiLeaf = { activity: 'hunting', spotId: tiSpot.id };
    const restoreAt = restores.length;
    try {
        stub(Spots, 'ensureIndexed', () => [primary, alternative, tiSpot]);
        assert.equal(Spots.arrivedAt(tiSpot, tiPlaza), true,
            'fixture: raw SpotService.arrivedAt overlaps Talking Island plaza in cell -15_40');
        assert.equal(BotRoute.arrivedAt(tiSpot, tiPlaza), false,
            'BotRoute.arrivedAt excludes Talking Island plaza');
        assert.equal(BotRoute.arrivedAt(tiSpot, tiField), true,
            'positive control: BotRoute.arrivedAt accepts non-town field in cell -15_40');

        // (a) Hunting leaf targeting overlapping spot from inside town plaza routes out of town.
        const inTown = fixture(tiPlaza, tiLeaf, holds(tiSpot));
        inTown.session.currentSpot = null;
        const townDecision = Decision.suggest(inTown.session.botStatus, inTown.session);
        assert.equal(townDecision.action, 'move_to_spot', 'inside Talking Island plaza must move_to_spot, not search_locally');
        assert.equal(townDecision.spot?.id, tiSpot.id);

        const inField = fixture(tiField, tiLeaf, holds(tiSpot));
        inField.session.currentSpot = tiSpot;
        assert.equal(Decision.suggest(inField.session.botStatus, inField.session).action, 'search_locally',
            'positive control: outside town zone on -15_40 hunts locally');

        // (b) Walk relocation must not finish while the body is still inside the town plaza.
        const walking = fixture(tiPlaza, tiLeaf, holds(tiSpot));
        walking.session.currentSpot = null;
        walking.session.spotRelocation = {
            mode: 'walk',
            method: 'walk',
            spotId: tiSpot.id,
            destination: { ...tiField },
            startedAt: Date.now(),
            lastCommandAt: 0
        };
        walking.tick();
        assert.equal(walking.session.spotRelocation?.spotId, tiSpot.id,
            'tickSpotRelocation must not finish walk while still inside Talking Island plaza');
        assert.equal(walking.session.currentSpot, null, 'currentSpot stays unset while inside town');

        Object.assign(walking.loc, tiField);
        walking.tick();
        assert.equal(walking.session.spotRelocation, undefined,
            'positive control: walk completes once the body steps outside the town zone');
        assert.equal(walking.session.currentSpot?.id, tiSpot.id);

        // (c) recordNearFight inside an overlapping town plaza records no hunting-spot risk.
        const townFight = fixture(tiPlaza, tiLeaf, holds(tiSpot));
        townFight.session.currentSpot = tiSpot;
        const townRecorded = LifeState.recordNearFight(townFight.session, townFight.session.coldLifeState, { won: true });
        assert.equal(townRecorded.stats.spotRisk, undefined,
            'recordNearFight must treat a fight inside Talking Island plaza as off-spot');
        assert.equal(townRecorded.stats.fightsWon, 1);

        Object.assign(townFight.loc, tiField);
        const fieldRecorded = LifeState.recordNearFight(townFight.session, townFight.session.coldLifeState, { won: true });
        assert.equal(fieldRecorded.stats.spotRisk?.spotId, tiSpot.id,
            'positive control: recordNearFight outside town records spotRisk on -15_40');
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

test('a hot body on outleveled ground with null earning.spotId asks spot_empty even when TOWN-plane waiting is set', () => {
    const outleveled = { ...primary, id: '-9_-19', name: 'Starter Keltirs', minLevel: 1, maxLevel: 4, avgLevel: 2,
        center: { locX: -51000, locY: -111000, locZ: -240 } };
    const restoreAt = restores.length;
    try {
        stub(Spots, 'ensureIndexed', () => [primary, alternative, outleveled]);
        assert.equal(Spots.findCurrentSpot(outleveled.center)?.id, outleveled.id,
            'fixture: physical spot resolves to outleveled -9_-19');
        const townWaitBits = ((Situations.BITS.earning_spot | Situations.BITS.build | Situations.BITS.gear_plan) << 8)
            | Situations.BITS.build | Situations.BITS.gear_plan;
        const none = {
            woken: 0,
            waiting: townWaitBits,
            earning: { spotId: null, shots: true, income: 0, expected: 0, earning: 0, error: 0, at: 1 },
            huntSpot: { spotId: null }
        };
        const f = fixture(outleveled.center, null, none);
        f.session.currentSpot = outleveled;
        f.session.coldLifeState.spotId = outleveled.id;
        const stats = () => f.session.coldLifeState.stats;
        const raisedSeq = () => Number(stats().situationSeq || 0);
        assert.equal(Decision.suggest(f.session.botStatus, f.session).reason, 'no_hunting_route',
            'first suggest on outleveled ground with null earning.spotId triggers displaced ask');
        assert(Situations.woken(stats(), 'earning_spot'), 'first ask wakes earning_spot');
        assert.equal(raisedSeq(), 1, 'first ask increments situationSeq');
        assert.equal(f.session.spotAsk?.at, 1, 'fixture: spotAsk is now initialized for earning.at = 1');

        // Second suggest with initialized spotAsk, cleared woken/nearRaise, and TOWN-plane waiting intact:
        // exercises pending = Situations.woken(...) (would latch 'wait' under Situations.raised).
        f.session.coldLifeState = { ...f.session.coldLifeState, stats: { ...stats(), woken: 0, waiting: townWaitBits } };
        f.session.nearRaise = null;
        assert.equal(Situations.raised(stats(), 'earning_spot'), true,
            'fixture: TOWN-plane waiting makes Situations.raised true');
        assert.equal(Situations.woken(stats(), 'earning_spot'), false,
            'fixture: woken cleared while TOWN-plane waiting stays set');
        assert.equal(Decision.suggest(f.session.botStatus, f.session).reason, 'no_hunting_route',
            'second suggest with initialized spotAsk still triggers displaced ask');
        assert(Situations.woken(stats(), 'earning_spot'),
            'spot_empty re-wakes earning_spot despite TOWN-plane waiting on initialized spotAsk');
        assert.equal(raisedSeq(), 2, 'second ask increments situationSeq');

        // Positive control on same initialized session: actively woken earning_spot waits without re-raising.
        f.session.nearRaise = null;
        assert.equal(Decision.suggest(f.session.botStatus, f.session).reason, 'no_hunting_route');
        assert.equal(raisedSeq(), 2, 'control: actively woken earning_spot waits without re-raising spot_empty');

        // Positive control: same null earning.spotId on appropriate-level primary (Lv 55-59 for Lv 57) does not ask.
        const matched = fixture(primary.center, { activity: 'hunting', spotId: null }, none);
        matched.session.currentSpot = primary;
        matched.session.coldLifeState.spotId = primary.id;
        assert.equal(Decision.suggest(matched.session.botStatus, matched.session).reason, 'selected_hunting_ground',
            'control: non-outleveled ground with null earning.spotId keeps hunting without asking');
        assert.equal(Situations.woken(matched.session.coldLifeState.stats, 'earning_spot'), false,
            'control: earning_spot stays unwoken on appropriate-level ground');
    } finally { while (restores.length > restoreAt) restores.pop()(); }
});

(async () => {
    let failed = 0;
    try {
        for (const { name, work } of tests) {
            available = []; searchCalls = [];
            try { await work(); console.log(`PASS ${name}`); }
            catch (error) { failed++; console.error(`FAIL ${name}\n${error.stack}`); }
        }
    } finally { restores.reverse().forEach(restore => restore()); }
    if (failed) process.exitCode = 1;
})().catch(error => { console.error(error); process.exitCode = 1; });
