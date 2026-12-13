'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
require('../src/Global');
const R = require('../src/GameServer/Events/SevenSigns/Rules');
const Event = require('../src/GameServer/Events/SevenSigns');
const Policy = require('../src/GameServer/Events/SevenSigns/BotPolicy');
const Visit = require('../src/GameServer/Events/SevenSigns/BotVisit');
const Bots = require('../src/GameServer/Events/SevenSigns/Bots');
const Ground = require('../src/GameServer/Events/SevenSigns/Ground');
const Data = invoke('GameServer/DataCache');
const Database = invoke('Database');
const World = invoke('GameServer/World/World');
const Life = invoke('GameServer/Bot/Population/BotLifeState');
const worker = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
const Routes = invoke('GameServer/Bot/AI/LevelingRoutes');
const Actor = invoke('GameServer/Actor/Actor');

function policy() {
    const cfg = R.settings({});
    assert(cfg.enabled && cfg.botParticipation);
    assert(!R.settings({ enabled: 'false' }).enabled);
    const now = Date.now();
    const state = { ...R.initial(now, cfg), period: R.COMPETE, next: now + 5000000 };
    const bot = { id: 42, account: 'bot_test', classId: 2, count: i => i === 6362 ? 1000000 : 0 };
    const drops = invoke('GameServer/Bot/Population/BackgroundDropResolver').rollRewardsForFight({
        spot: { npcSelfIds: [1173] }, npcSelfId: 1173, killerLevel: 40, rng: () => 0.01
    });
    const green = drops.items.find(item => item.selfId === 6361);
    assert(green?.amount > 0);
    assert.equal(invoke('GameServer/Bot/Economy/ItemDisposition').saleFreeAmount({ accountName: bot.account }, green), 0);
    const order = Policy.order(state, cfg, bot, now);
    assert.equal(order.side, R.DUSK);
    assert.deepEqual(order.take, [[6362, 100000]]);
    assert.equal(order.participant.credit, cfg.limit);
    assert(!state.players[42]);
    assert(!Policy.order(state, cfg, { ...bot, account: 'human' }, now));
    assert(!Policy.order(state, cfg, { ...bot, classId: 0 }, now));
    assert(!Policy.order(state, { ...cfg, botParticipation: false }, bot, now));
    assert.deepEqual(Policy.order(state, cfg, { ...bot, count: id => Number(id === 6388) }, now).take, [[6388, 1]]);
    state.players[1] = { side: 2 };
    const paid = Policy.order(state, cfg, { ...bot, leader: 1, count: id => id === 57 ? 200000 : 0 }, now);
    assert.equal(paid.side, R.DAWN);
    assert.deepEqual(paid.take, [[57, cfg.fee]]);
    state.players[42] = order.participant;
    assert(!Policy.order(state, cfg, bot, now));
    state.period = R.VALIDATE;
    state.winner = R.DAWN;
    assert(!Policy.order(state, cfg, bot, now));
    state.owners[R.GNOSIS] = R.DAWN;
    const run = { state, cfg };
    Ground.set(run);
    const allowed = (name, id, members) => Routes.groundVerdict({ name },
        { characterId: id }, { mode: 'party', capacityStates: members }).allowed;
    assert(allowed('Catacomb of the Witch', 1));
    assert(!allowed('Catacomb of the Witch', 1, [{ characterId: 42 }]));
    assert(!allowed('Necropolis of Saints', 1));
    assert(!allowed('Catacomb of the Witch', 42));
    assert(allowed('Other valley', 42));
    const denied = invoke('GameServer/Bot/Population/BackgroundPartyResolver').resolve({
        party: { partyId: 'signs-test', stats: {} },
        members: [1, 42].map(characterId => ({ characterId, stats: {}, level: 40 })),
        spot: { id: 'catacomb_of_the_witch' }
    });
    assert.equal(denied.debug.reason, 'seven_signs_access');
    assert.equal(denied.debug.fights, 0);
    const messages = [];
    const sink = { ready: true, workerEpoch: 1, post: (type, payload) => messages.push({ type, payload }) };
    run.phase = '1/3';
    Ground.publish(run, sink);
    assert.equal(messages[0].type, 'seven_signs');
    assert.deepEqual(messages[0].payload.entries, [[1, 6], [42, 0]]);
    Ground.publish(run, sink);
    assert.equal(messages.length, 1);
    Ground.set(null);
}

function soloDungeonRouting() {
    const BotRoute = require('../src/GameServer/Bot/Population/BotRoute');
    const DecisionService = invoke('GameServer/Bot/AI/BotDecisionService');
    const SpotService = invoke('GameServer/Bot/AI/SpotService');
    const catacombSpot = {
        id: '13_13:catacomb_of_the_apostate',
        name: 'Catacomb of the Apostate',
        area: { id: 'catacomb_of_the_apostate', name: 'Catacomb of the Apostate', tags: ['catacomb', 'dungeon'] },
        center: { locX: -20000, locY: 77000, locZ: -5170 },
        minLevel: 40,
        maxLevel: 50,
        avgLevel: 45,
        levelBand: '40-49',
        mobCount: 20
    };
    const makeRun = (period, winner, owners) => ({
        cfg: R.settings({ enabled: true, botParticipation: true, restrictDungeons: true }),
        state: {
            cycle: 1,
            period,
            winner,
            owners,
            players: { 42: { side: R.DUSK, seal: R.GNOSIS, contribution: 100, credit: 0 } }
        }
    });
    const state = {
        characterId: 42,
        classId: 2,
        level: 78,
        phase: 'cold',
        activity: 'hunting',
        spotId: 'town:giran',
        locX: 83400,
        locY: 148000,
        locZ: -3400,
        stats: {
            earning: { spotId: catacombSpot.id, way: 'farm' }
        }
    };
    const leaf = { activity: 'farm', spotId: catacombSpot.id };
    const spots = [catacombSpot];
    const origGroundVerdict = Routes.groundVerdict;
    const origFindById = SpotService.findById;
    try {
        Routes.groundVerdict = (spot, botState) => ({
            allowed: Ground.verdict(Ground.sealFor(spot), botState) !== false
        });
        const owner = {};
        // Positive control: COMPETE allows catacomb solo spot and caches it
        Ground.set(makeRun(R.COMPETE, R.NONE, [0, 0, 0, 0]));
        const allowed = BotRoute.heldHuntSpot(owner, state, leaf, { spots, timestamp: 1000 });
        assert.equal(allowed?.spotId, catacombSpot.id, 'COMPETE allows catacomb solo spot');

        // Losing VALIDATE revokes access; cached heldHuntSpot must invalidate and match uncached result
        Ground.set(makeRun(R.VALIDATE, R.DAWN, [0, R.DAWN, R.DAWN, R.DAWN]));
        assert.equal(Ground.verdict(Ground.sealFor(catacombSpot), state), false);
        const uncached = BotRoute.heldHuntSpot(null, state, leaf, { spots, timestamp: 2000 });
        const cached = BotRoute.heldHuntSpot(owner, state, leaf, { spots, timestamp: 2000 });
        assert.notEqual(uncached?.spotId, catacombSpot.id, 'uncached huntSpot rejects forbidden catacomb');
        assert.notEqual(cached?.spotId, catacombSpot.id, 'heldHuntSpot must not return stale forbidden dungeon');

        // Hot BotDecisionService.suggest must also enforce groundVerdict on heldSpotId
        const openField = {
            id: '16_20:plains',
            name: 'Plains',
            area: { id: 'plains', name: 'Plains', tags: [] },
            center: { locX: 10000, locY: 20000, locZ: -3000 },
            minLevel: 40,
            maxLevel: 50,
            avgLevel: 45
        };
        SpotService.findById = (id) => (String(id) === catacombSpot.id ? catacombSpot
            : String(id) === openField.id ? openField : origFindById.call(SpotService, id));
        const makeHotSession = (heldSpotId = catacombSpot.id, extra = {}) => ({
            plan: 'hunting',
            actor: {
                fetchId: () => 42,
                fetchLevel: () => 78,
                fetchLocX: () => 83400,
                fetchLocY: () => 148000,
                fetchLocZ: () => -3400,
                state: { fetchTowards: () => true, fetchCasts: () => false, setCasts: () => {} }
            },
            coldLifeState: {
                characterId: 42,
                level: 78,
                stats: {
                    woken: 0,
                    earning: { spotId: heldSpotId, at: 1 },
                    huntSpot: { spotId: heldSpotId }
                }
            },
            heldEconomy: {
                decided: true,
                network: { activity: { activity: 'hunting', spotId: heldSpotId }, decisionSeq: 1 }
            },
            ...extra
        });
        const status = { available: true, mode: 'hunting', level: 78, blockers: [], loc: { locX: 83400, locY: 148000, locZ: -3400 } };

        Ground.set(makeRun(R.COMPETE, R.NONE, [0, 0, 0, 0]));
        const allowedMove = DecisionService.suggest(status, makeHotSession());
        assert.equal(allowedMove.action, 'move_to_spot', 'COMPETE hot solo bot may move to held catacomb');
        assert.equal(allowedMove.spot?.id, catacombSpot.id);

        Ground.set(makeRun(R.VALIDATE, R.DAWN, [0, R.DAWN, R.DAWN, R.DAWN]));
        const deniedSession = makeHotSession();
        const deniedMove = DecisionService.suggest(status, deniedSession);
        assert.notEqual(deniedMove.action, 'move_to_spot', 'hot solo bot must not move_to_spot into forbidden catacomb');

        // waitingForHuntingSpot: stays seated when held spot is forbidden, wakes when held spot is allowed
        const waitMarker = { activityKey: null, decisionSeq: 1 };
        const seatedForbidden = makeHotSession(catacombSpot.id, { noHuntingSpotWait: waitMarker });
        assert.equal(DecisionService.waitingForHuntingSpot(seatedForbidden, 10000), true,
            'waitingForHuntingSpot keeps bot seated when held spot is a forbidden dungeon');
        const seatedAllowed = makeHotSession(openField.id, { noHuntingSpotWait: waitMarker });
        assert.equal(DecisionService.waitingForHuntingSpot(seatedAllowed, 10000), false,
            'waitingForHuntingSpot wakes bot when held spot is an allowed field spot');

        // Standing on an allowed field spot with forbidden held spot returns search_locally (never rest/no_hunting_spot sit-stand loop),
        // while in town (!currentSpot) once needSpot returns 'none' it rests cleanly.
        const fieldStatus = { available: true, mode: 'hunting', level: 78, blockers: [], loc: { locX: 10000, locY: 20000, locZ: -3000 } };
        const fieldSession = makeHotSession(catacombSpot.id, {
            currentSpot: openField,
            spotAsk: { at: 1, none: true, retryAt: 9999999999999 }
        });
        const fieldDecision = DecisionService.suggest(fieldStatus, fieldSession);
        assert.equal(fieldDecision.action, 'search_locally', 'field-standing forbidden held spot must not enter rest sit-stand loop');
        assert.equal(fieldDecision.reason, 'no_hunting_route');
        const townExhausted = makeHotSession(catacombSpot.id, {
            spotAsk: { at: 1, none: true, retryAt: 9999999999999 }
        });
        const townDecision = DecisionService.suggest(status, townExhausted);
        assert.equal(townDecision.action, 'rest', 'town bot with forbidden held spot and exhausted spotAsk rests cleanly');
        assert.equal(townDecision.reason, 'no_hunting_spot');

        // offGroundSpot with groundVerdict accept callback rejects forbidden catacomb and accepts allowed field
        const acceptFn = (held) => Routes.groundVerdict(held, { characterId: 42, level: 78 }, { mode: 'solo' }).allowed;
        assert.equal(DecisionService.offGroundSpot(makeHotSession(catacombSpot.id), openField, acceptFn).spot, undefined,
            'offGroundSpot rejects forbidden catacomb');
        assert.equal(DecisionService.offGroundSpot(makeHotSession(openField.id), catacombSpot, acceptFn).spot?.id, openField.id,
            'offGroundSpot accepts allowed field spot');

        // HuntingState.tickSpotRelocation cancels forbidden catacomb relocation and calls bot.automation.abortAll;
        // positive control: keeps allowed catacomb relocation during COMPETE without aborting.
        const HuntingState = invoke('GameServer/Bot/AI/States/HuntingState');
        let aborts = 0;
        const relocSession = makeHotSession(catacombSpot.id, {
            spotRelocation: { spotId: catacombSpot.id, method: 'walk', destination: catacombSpot.center, startedAt: Date.now() }
        });
        relocSession.actor.automation = { abortAll: () => { aborts += 1; } };
        Ground.set(makeRun(R.COMPETE, R.NONE, [0, 0, 0, 0]));
        assert.equal(HuntingState.tickSpotRelocation(relocSession, relocSession.actor), true,
            'positive control: COMPETE keeps active catacomb relocation');
        assert.ok(relocSession.spotRelocation);
        assert.equal(aborts, 0);

        Ground.set(makeRun(R.VALIDATE, R.DAWN, [0, R.DAWN, R.DAWN, R.DAWN]));
        assert.equal(HuntingState.tickSpotRelocation(relocSession, relocSession.actor), false,
            'tickSpotRelocation cancels relocation into forbidden catacomb');
        assert.equal(relocSession.spotRelocation, undefined);
        assert.equal(aborts, 1, 'tickSpotRelocation aborts active movement when cancelling forbidden relocation');
    } finally {
        Ground.set(null);
        Routes.groundVerdict = origGroundVerdict;
        SpotService.findById = origFindById;
    }
}

async function hotPartyDungeonAccess() {
    const HotBackgroundParty = require('../src/GameServer/Bot/AI/HotBackgroundParty');
    const BotSpotTravel = invoke('GameServer/Bot/AI/BotSpotTravel');
    const BackgroundPartyState = invoke('GameServer/Bot/Population/BackgroundPartyState');
    const HotPartyLifecycle = invoke('GameServer/Bot/Population/HotPartyLifecycle');
    const PartyRisk = invoke('GameServer/Bot/Population/PartySpotRiskPolicy');
    const SpotService = invoke('GameServer/Bot/AI/SpotService');
    const TownTransitPolicy = invoke('GameServer/Bot/AI/TownTransitPolicy');
    const Awareness = invoke('GameServer/Bot/AI/PartyAwareness');

    const origStart = BotSpotTravel.start;
    const origFindParty = BackgroundPartyState.find;
    const origFindById = SpotService.findById;
    const origContainsLoc = SpotService.containsLocation;
    const origTownAt = TownTransitPolicy.townAt;
    const origThreat = Awareness.npcThreateningActor;
    const origCooldown = HotPartyLifecycle.cooldown;
    const origRelease = HotPartyLifecycle.releaseUnsafeHunt;
    const origBackoff = PartyRisk.backoff;
    const origSessions = World.user?.sessions;
    const origActiveByChar = World.user?.activeByChar;
    const origRegisteredById = World.registeredActorById;

    try {
        const catacombSpot = {
            id: '13_13:catacomb_of_the_apostate',
            name: 'Catacomb of the Apostate',
            area: { id: 'catacomb_of_the_apostate', name: 'Catacomb of the Apostate', tags: ['catacomb', 'dungeon'] },
            center: { locX: -20000, locY: 77000, locZ: -5170 },
            radius: 1500
        };
        const makeBotSession = (id, partyId, loc, moves, extra = {}) => ({
            accountId: `bot_${id}`,
            botSession: true,
            hotBackgroundPartyId: partyId,
            plan: 'hunting',
            actor: {
                fetchId: () => id,
                fetchName: () => `headless-char-${id}`,
                fetchClassId: () => 2,
                fetchLevel: () => 48,
                fetchHp: () => 2000,
                fetchMaxHp: () => 2000,
                fetchMp: () => 1000,
                fetchMaxMp: () => 1000,
                fetchLocX: () => loc.x,
                fetchLocY: () => loc.y,
                fetchLocZ: () => loc.z,
                fetchIsOnline: () => true,
                isDead: () => false,
                effects: {},
                moveTo: (req) => moves.push(req),
                state: { fetchDead: () => false, fetchCasts: () => false, fetchTowards: () => false, fetchHits: () => false, fetchSeated: () => false },
                ...(extra.actor || {})
            },
            dataSendToMe: () => {},
            dataSendToOthers: () => {},
            dataSendToMeAndOthers: () => {},
            ...extra.session
        });

        const cooldownCalls = [];
        const releaseCalls = [];
        let cooldownResult = { ok: true };
        HotPartyLifecycle.cooldown = async (partyId, reason, opts) => {
            cooldownCalls.push({ partyId, reason, opts });
            return cooldownResult;
        };
        HotPartyLifecycle.releaseUnsafeHunt = async (partyId) => {
            releaseCalls.push(partyId);
            return { ok: true };
        };
        PartyRisk.backoff = () => null;

        const party = { partyId: 'hot-ssq-party', leaderId: 101, memberIds: [101], spotId: catacombSpot.id, status: 'hot', stats: {} };
        const duskMoves = [];
        const duskBot = makeBotSession(101, party.partyId, { x: 83400, y: 148000, z: -3400 }, duskMoves, { session: { plan: 'fleeing' } });
        World.user = { ...(World.user || {}), sessions: [duskBot], activeByChar: new Map([[101, duskBot]]) };
        World.registeredActorById = (id) => (id === 101 ? { session: duskBot, actor: duskBot.actor } : null);
        BackgroundPartyState.find = (id) => (id === party.partyId ? party : null);
        SpotService.findById = (id) => (id === catacombSpot.id ? catacombSpot : null);
        SpotService.containsLocation = () => false;
        TownTransitPolicy.townAt = () => 'giran';
        Awareness.npcThreateningActor = () => null;

        const travelCalls = [];
        BotSpotTravel.start = (_s, _b, spot) => {
            travelCalls.push(spot.id);
            return true;
        };

        const makeRun = (period, winner, owners, players) => ({
            cfg: R.settings({ enabled: true, botParticipation: true, restrictDungeons: true }),
            state: {
                cycle: 1,
                period,
                winner,
                owners,
                players: players || { 101: { side: R.DUSK, seal: R.GNOSIS, contribution: 100, credit: 0 } }
            }
        });

        // Positive control: during COMPETE, allowed hot party member returns from town to Catacomb
        duskBot.plan = 'hunting';
        Ground.set(makeRun(R.COMPETE, R.NONE, [0, 0, 0, 0]));
        HotBackgroundParty.tick(duskBot, duskBot.actor, {}, {}, 1000);
        assert.deepEqual(travelCalls, [catacombSpot.id], 'COMPETE allows hot party return to Catacomb');

        // Losing VALIDATE (off-screen party): blocked member must NOT teleport back, clears fleeing, and cools via cooldown()
        travelCalls.length = 0;
        duskBot.plan = 'fleeing';
        Ground.set(makeRun(R.VALIDATE, R.DAWN, [0, R.DAWN, R.DAWN, R.DAWN]));
        assert.equal(Ground.verdict(Ground.sealFor(catacombSpot), { characterId: 101 }), false);
        HotBackgroundParty.tick(duskBot, duskBot.actor, {}, {}, 2000);
        await new Promise((resolve) => setImmediate(resolve));
        assert.equal(travelCalls.length, 0, 'HotBackgroundParty must not call BotSpotTravel.start into forbidden Catacomb');
        assert.equal(duskBot.lastDecision?.action, 'party_seven_signs_blocked');
        assert.equal(duskBot.plan, 'hunting', 'haltForSevenSigns normalizes fleeing plan to hunting');
        assert.equal(cooldownCalls.length, 1);
        assert.equal(cooldownCalls[0].partyId, party.partyId);
        assert.equal(cooldownCalls[0].reason, 'seven_signs_access');
        assert.equal(cooldownCalls[0].opts?.ignoreCooldownGrace, true);
        assert.equal(releaseCalls.length, 0, 'off-screen cooldown success must not fall back to releaseUnsafeHunt');

        // Player-visible party: cooldown refusal (party_member_busy_or_visible) falls back to releaseUnsafeHunt
        cooldownCalls.length = 0;
        cooldownResult = { ok: false, reason: 'party_member_busy_or_visible' };
        HotBackgroundParty.tick(duskBot, duskBot.actor, {}, {}, 8000);
        await new Promise((resolve) => setImmediate(resolve));
        assert.equal(cooldownCalls.length, 1);
        assert.deepEqual(releaseCalls, [party.partyId], 'visible cooldown refusal falls back to releaseUnsafeHunt');

        // spotDeathPressure takes priority and is not shadowed by selfSignsBlocked
        releaseCalls.length = 0;
        PartyRisk.backoff = () => ({ spotId: catacombSpot.id, until: 999999 });
        HotBackgroundParty.tick(duskBot, duskBot.actor, {}, {}, 9000);
        assert.equal(duskBot.lastDecision?.action, 'party_unsafe_ground', 'spotDeathPressure must not be shadowed by selfSignsBlocked');
        assert.equal(duskBot.lastDecision?.reason, 'death_pressure');
        assert.deepEqual(releaseCalls, [party.partyId]);
        PartyRisk.backoff = () => null;
        releaseCalls.length = 0;
        cooldownCalls.length = 0;
        cooldownResult = { ok: true };

        // Mixed-cabal party: Dawn leader inside Catacomb, evicted Dusk member outside Ziggurat (> 700 units)
        // Evicted Dusk member must NOT wall-walk via party_regroup toward leader inside the forbidden dungeon.
        const mixedParty = { partyId: 'hot-ssq-mixed', leaderId: 102, memberIds: [102, 101], spotId: catacombSpot.id, status: 'hot', stats: {} };
        const leaderMoves = [];
        const evictedMoves = [];
        const dawnLeader = makeBotSession(102, mixedParty.partyId, { x: -20000, y: 77000, z: -5170 }, leaderMoves);
        const evictedDusk = makeBotSession(101, mixedParty.partyId, { x: -19000, y: 76000, z: -3000 }, evictedMoves);
        World.user = { ...(World.user || {}), sessions: [dawnLeader, evictedDusk], activeByChar: new Map([[102, dawnLeader], [101, evictedDusk]]) };
        World.registeredActorById = (id) => (id === 102 ? { session: dawnLeader, actor: dawnLeader.actor }
            : id === 101 ? { session: evictedDusk, actor: evictedDusk.actor } : null);
        BackgroundPartyState.find = (id) => (id === mixedParty.partyId ? mixedParty : null);
        SpotService.containsLocation = (_spot, point) => point.locZ < -4000;
        TownTransitPolicy.townAt = () => null;
        Ground.set(makeRun(R.VALIDATE, R.DAWN, [0, R.DAWN, R.DAWN, R.DAWN], {
            102: { side: R.DAWN, seal: R.GNOSIS, contribution: 100, credit: 0 },
            101: { side: R.DUSK, seal: R.GNOSIS, contribution: 100, credit: 0 }
        }));
        HotBackgroundParty.tick(evictedDusk, evictedDusk.actor, {}, {}, 3000);
        await new Promise((resolve) => setImmediate(resolve));
        assert.equal(evictedMoves.length, 0, 'evicted Dusk member must not wall-walk toward Dawn leader inside Catacomb');
        assert.equal(evictedDusk.lastDecision?.action, 'party_seven_signs_blocked');
        HotBackgroundParty.tick(dawnLeader, dawnLeader.actor, {}, {}, 3000);
        assert.equal(dawnLeader.lastDecision?.action, 'party_seven_signs_blocked', 'mixed-cabal Dawn leader halts pulls when party member is blocked');

        // Present healer inside Catacomb while tank is threatened by a mob must NOT abort cast/halt early;
        // once threat clears, halts cleanly with party_seven_signs_blocked.
        const fightParty = { partyId: 'hot-ssq-fight', leaderId: 103, memberIds: [103, 104], spotId: catacombSpot.id, status: 'hot', stats: {} };
        const tank = makeBotSession(103, fightParty.partyId, { x: -20000, y: 77000, z: -5170 }, []);
        const healer = makeBotSession(104, fightParty.partyId, { x: -20100, y: 77000, z: -5170 }, [], {
            session: { pendingSupportCast: { targetId: 103, expiresAt: 50000 } },
            actor: { state: { fetchDead: () => false, fetchCasts: () => true, fetchTowards: () => false, fetchHits: () => false, fetchSeated: () => false } }
        });
        World.user = { ...(World.user || {}), sessions: [tank, healer], activeByChar: new Map([[103, tank], [104, healer]]) };
        World.registeredActorById = (id) => (id === 103 ? { session: tank, actor: tank.actor }
            : id === 104 ? { session: healer, actor: healer.actor } : null);
        BackgroundPartyState.find = (id) => (id === fightParty.partyId ? fightParty : null);
        Ground.set(makeRun(R.VALIDATE, R.DAWN, [0, R.DAWN, R.DAWN, R.DAWN], {
            103: { side: R.DUSK, seal: R.GNOSIS, contribution: 100, credit: 0 },
            104: { side: R.DUSK, seal: R.GNOSIS, contribution: 100, credit: 0 }
        }));
        const mockMob = { fetchId: () => 5555, fetchKind: () => 'Monster', isDead: () => false, fetchHp: () => 500 };
        Awareness.npcThreateningActor = (s) => (s === tank ? mockMob : null);
        HotBackgroundParty.tick(healer, healer.actor, {}, {}, 4000);
        assert.ok(healer.pendingSupportCast, 'present healer casting while tank is threatened must not abort support cast');
        assert.notEqual(healer.lastDecision?.action, 'party_seven_signs_blocked');

        // Threat clears and cast finishes -> healer halts cleanly
        Awareness.npcThreateningActor = () => null;
        healer.pendingSupportCast = undefined;
        healer.actor.state.fetchCasts = () => false;
        HotBackgroundParty.tick(healer, healer.actor, {}, {}, 5000);
        await new Promise((resolve) => setImmediate(resolve));
        assert.equal(healer.lastDecision?.action, 'party_seven_signs_blocked', 'once threat clears, present member halts cleanly');
    } finally {
        Ground.set(null);
        BotSpotTravel.start = origStart;
        BackgroundPartyState.find = origFindParty;
        SpotService.findById = origFindById;
        SpotService.containsLocation = origContainsLoc;
        TownTransitPolicy.townAt = origTownAt;
        Awareness.npcThreateningActor = origThreat;
        HotPartyLifecycle.cooldown = origCooldown;
        HotPartyLifecycle.releaseUnsafeHunt = origRelease;
        PartyRisk.backoff = origBackoff;
        if (World.user) {
            World.user.sessions = origSessions;
            World.user.activeByChar = origActiveByChar;
        }
        World.registeredActorById = origRegisteredById;
    }
}

async function botVisitGuards() {
    const C = require('../src/GameServer/Events/SevenSigns/Catalog');
    const TownNpcApproach = invoke('GameServer/Bot/AI/TownNpcApproach');
    const NavRecovery = invoke('GameServer/Bot/AI/CompanionNavigationRecovery');
    const origCurrent = Event.current;
    const origInteract = Event.interact;
    const origPlanOpen = TownNpcApproach.planOpen;
    const origNavMove = NavRecovery.move;
    const origNpc = World.npc;

    try {
        const makePriest = (objId, selfId) => {
            const [x, y, z] = C.locations[selfId][0];
            return {
                fetchId: () => objId,
                fetchSelfId: () => selfId,
                fetchLocX: () => x,
                fetchLocY: () => y,
                fetchLocZ: () => z,
                fetchHead: () => 0,
                isDead: () => false
            };
        };
        const dawnPriest = makePriest(98080, 8080);
        const duskPriest = makePriest(98087, 8087);
        const [pX, pY, pZ] = C.locations[8080][0];
        World.npc = {
            spawns: [dawnPriest, duskPriest],
            byId: new Map([[98080, dawnPriest], [98087, duskPriest]]),
            byTemplate: new Map([[8080, [dawnPriest]], [8087, [duskPriest]]])
        };
        TownNpcApproach.planOpen = () => ({ ready: false });
        NavRecovery.move = () => ({ status: 'moving' });

        const run = {
            world: World,
            cfg: R.settings({ enabled: true, botParticipation: true }),
            state: {
                cycle: 1,
                period: R.COMPETE,
                winner: R.NONE,
                owners: [0, 0, 0, 0],
                players: {},
                records: {},
                pots: {},
                certificates: {},
                runs: {}
            }
        };
        Event.current = () => run;

        const makeBotSession = (extra = {}, items = []) => ({
            accountId: 'bot_101',
            botSession: true,
            plan: 'hunting',
            actor: {
                fetchId: () => 101,
                fetchName: () => 'headless-char-101',
                fetchClassId: () => 1,
                fetchLevel: () => 30,
                fetchLocX: () => pX + 50,
                fetchLocY: () => pY,
                fetchLocZ: () => pZ,
                fetchClanId: () => 0,
                fetchIsOnline: () => true,
                fetchPrivateStoreType: () => 0,
                isDead: () => false,
                moveTo: () => {},
                state: { fetchCombats: () => false, fetchCasts: () => false, fetchHits: () => false },
                backpack: {
                    fetchItems: () => items,
                    fetchTotalAdena: () => 100000
                }
            },
            ...extra
        });
        const makeJunk = (n) => Array.from({ length: n }, (_, i) => ({
            fetchSelfId: () => 1864 + i,
            fetchAmount: () => 1,
            fetchEquipped: () => false
        }));

        // Positive control: idle solo bot in Dion starts Seven Signs visit with Dion Priests (8080/8087)
        const idleSession = makeBotSession();
        assert.equal(Visit.tick(idleSession, idleSession.actor, 10000), true, 'eligible idle bot in Dion starts Seven Signs visit');
        assert.equal(idleSession.plan, 'shopping');

        // Despawned target NPC aborts active visit cleanly instead of walking until expiry
        World.npc.spawns = [];
        World.npc.byId.clear();
        World.npc.byTemplate.clear();
        assert.equal(Visit.tick(idleSession, idleSession.actor, 11000), false, 'despawned NPC must end active visit');
        assert.equal(idleSession.plan, 'hunting');
        assert.equal(idleSession.signsVisit, undefined);
        World.npc = {
            spawns: [dawnPriest, duskPriest],
            byId: new Map([[98080, dawnPriest], [98087, duskPriest]]),
            byTemplate: new Map([[8080, [dawnPriest]], [8087, [duskPriest]]])
        };

        // 80/80 full bag depositing Seal Stones in COMPETE is allowed (give: [])
        const depositItems = [...makeJunk(79), { fetchSelfId: () => 6361, fetchAmount: () => 500, fetchEquipped: () => false }];
        const depositSession = makeBotSession({}, depositItems);
        assert.equal(Visit.tick(depositSession, depositSession.actor, 10000), true, '80/80 bag depositing seal stones in COMPETE is allowed');

        // Active session.spotRelocation must not be hijacked into 'shopping'
        const travellingSession = makeBotSession({
            spotRelocation: { spotId: '16_20:plains', viaGatekeeper: true, startedAt: 9000 }
        });
        assert.equal(Visit.tick(travellingSession, travellingSession.actor, 10000), false, 'BotVisit must not hijack active spotRelocation');
        assert.equal(travellingSession.plan, 'hunting');

        // Hot background party member must not be hijacked out of its party loop
        const partySession = makeBotSession({ hotBackgroundPartyId: 'party-1' });
        assert.equal(Visit.tick(partySession, partySession.actor, 10000), false, 'BotVisit must not hijack hotBackgroundPartyId member');
        assert.equal(partySession.plan, 'hunting');

        // Full 80/80 bag winning bot claiming AA (no existing 5575 stack) must not ping-pong every 5s;
        // positive controls: 79/80 slots, 80/80 with existing 5575 stack, and 80/80 converting full 6361 stack ALL start the visit.
        run.state.period = R.VALIDATE;
        run.state.winner = R.DAWN;
        run.state.players[101] = { side: R.DAWN, seal: R.AVARICE, contribution: 100, credit: 5000 };
        const roomSession = makeBotSession({}, makeJunk(79));
        assert.equal(Visit.tick(roomSession, roomSession.actor, 10000), true, 'positive control: 79/80 slots allows AA claim visit');
        const fullSession = makeBotSession({}, makeJunk(80));
        assert.equal(Visit.tick(fullSession, fullSession.actor, 10000), false, 'full 80/80 bag without AA stack must skip claim visit');
        assert.equal(fullSession.plan, 'hunting');
        // 80/80 with existing 5575 stack (added === 0): Policy.order allows cashing or claiming
        const existingAaItems = [...makeJunk(79), { fetchSelfId: () => 5575, fetchAmount: () => 100, fetchEquipped: () => false }];
        const existingAaOrder = Policy.order(run.state, run.cfg, {
            account: 'bot_101', id: 101, classId: 1, slots: 80, capacity: 80,
            count: (id) => (id === 5575 ? 100 : id === 57 ? 1000 : 0)
        }, 10000);
        assert.ok(existingAaOrder, '80/80 with existing 5575 stack allows exchange (added === 0)');
        run.state.players[101] = { side: R.DAWN, seal: R.AVARICE, contribution: 100, credit: 5000 };
        const existingAaClaim = Policy.order(run.state, run.cfg, {
            account: 'bot_101', id: 101, classId: 1, slots: 80, capacity: 80,
            count: (id) => (id === 5575 ? 100 : id === 57 ? 2147483647 : 0)
        }, 10000);
        assert.ok(existingAaClaim && !existingAaClaim.market, '80/80 with existing 5575 stack allows AA claim');
        assert.equal(existingAaItems.length, 80);
        // 80/80 without 5575 converting entire 6361 seal stone stack (freed = 1, added = 1)
        const convertItems = [...makeJunk(79), { fetchSelfId: () => 6361, fetchAmount: () => 200, fetchEquipped: () => false }];
        const convertSession = makeBotSession({}, convertItems);
        assert.equal(Visit.tick(convertSession, convertSession.actor, 10000), true, '80/80 converting full 6361 stack frees 1 slot for 5575');

        // 60s backoff on visit.expires timeout
        const timeoutSession = makeBotSession({}, makeJunk(79));
        assert.equal(Visit.tick(timeoutSession, timeoutSession.actor, 10000), true);
        const expiresAt = timeoutSession.signsVisit.expires;
        assert.equal(Visit.tick(timeoutSession, timeoutSession.actor, expiresAt), false, 'expired visit ends');
        assert.equal(timeoutSession.signsCheckAt, expiresAt + 60000, 'expired visit applies 60s backoff');

        // 60s backoff on exhausted navigation route
        NavRecovery.move = () => ({ status: 'exhausted' });
        const navFailSession = makeBotSession({}, makeJunk(79));
        assert.equal(Visit.tick(navFailSession, navFailSession.actor, 10000), false, 'exhausted route ends visit');
        assert.equal(navFailSession.signsCheckAt, 70000, 'exhausted route applies 60s backoff');
        NavRecovery.move = () => ({ status: 'moving' });

        // 60s backoff on 'Your inventory' / 'Your load' exchange errors
        TownNpcApproach.planOpen = () => ({ ready: true });
        Event.interact = async () => { throw new Error('Your load is too heavy.'); };
        const loadFailSession = makeBotSession({}, makeJunk(79));
        const beforeFail = Date.now();
        assert.equal(Visit.tick(loadFailSession, loadFailSession.actor, beforeFail), true);
        await loadFailSession.signsVisit.pending;
        assert(loadFailSession.signsCheckAt >= beforeFail + 59000, 'load/inventory failure applies 60s retry backoff');
    } finally {
        Event.current = origCurrent;
        Event.interact = origInteract;
        TownNpcApproach.planOpen = origPlanOpen;
        NavRecovery.move = origNavMove;
        World.npc = origNpc;
    }
}

function botVisitTownNpcs() {
    const C = require('../src/GameServer/Events/SevenSigns/Catalog');
    const TownTransitPolicy = invoke('GameServer/Bot/AI/TownTransitPolicy');
    const TownRespawn = invoke('GameServer/World/TownRespawn');
    const TownNpcApproach = invoke('GameServer/Bot/AI/TownNpcApproach');
    const origCurrent = Event.current;
    const origPlanOpen = TownNpcApproach.planOpen;
    const origNpc = World.npc;

    try {
        TownNpcApproach.planOpen = () => ({ ready: false });
        const makeNpc = (objId, selfId, [x, y, z]) => ({
            fetchId: () => objId,
            fetchSelfId: () => selfId,
            fetchLocX: () => x,
            fetchLocY: () => y,
            fetchLocZ: () => z,
            fetchHead: () => 0,
            isDead: () => false
        });
        const allSpawns = [];
        const byId = new Map();
        const byTemplate = new Map();
        let nextObj = 980000;
        const spawnTemplates = [8092, ...Object.keys(C.locations).map(Number).filter(C.priest)];
        for (const selfId of spawnTemplates) {
            const list = [];
            for (const pt of C.locations[selfId]) {
                const npc = makeNpc(nextObj++, selfId, pt);
                allSpawns.push(npc);
                byId.set(npc.fetchId(), npc);
                list.push(npc);
            }
            byTemplate.set(selfId, list);
        }
        World.npc = { spawns: allSpawns, byId, byTemplate };

        const run = {
            world: World,
            cfg: R.settings({ enabled: true, botParticipation: true }),
            state: {
                cycle: 1,
                period: R.VALIDATE,
                winner: R.DAWN,
                owners: [0, R.DAWN, R.DAWN, R.DAWN],
                players: { 101: { side: R.DAWN, seal: R.AVARICE, contribution: 100, credit: 0 } }
            }
        };
        Event.current = () => run;

        const makeBotIn = (loc, items) => ({
            accountId: 'bot_101',
            botSession: true,
            plan: 'hunting',
            actor: {
                fetchId: () => 101,
                fetchName: () => 'headless-char-101',
                fetchClassId: () => 2,
                fetchLevel: () => 52,
                fetchLocX: () => loc[0],
                fetchLocY: () => loc[1],
                fetchLocZ: () => loc[2],
                fetchClanId: () => 0,
                fetchIsOnline: () => true,
                fetchPrivateStoreType: () => 0,
                isDead: () => false,
                moveTo: () => {},
                state: { fetchCombats: () => false, fetchCasts: () => false, fetchHits: () => false },
                backpack: {
                    fetchItems: () => items,
                    fetchTotalAdena: () => 1000
                }
            }
        });
        const aaItems = [{ fetchSelfId: () => 5575, fetchAmount: () => 50000, fetchEquipped: () => false }];

        // All 10 Black Marketeer towns (5 inside townAt + 5 outside townAt polygons)
        const marketTowns = [
            'gludin_village', 'gludio_town', 'dion_town', 'giran_town', 'oren_town',
            'innadril_town', 'hunters_village', 'aden_town', 'rune_town', 'goddard_town'
        ];
        for (const key of marketTowns) {
            const town = TownRespawn.towns[key];
            const bot = makeBotIn([town.locX, town.locY, town.locZ], aaItems);
            assert.equal(TownTransitPolicy.townAt(bot.actor), town.name, `bot stands in ${town.name}`);
            assert.equal(Visit.tick(bot, bot.actor, 10000), true, `BotVisit must find Black Marketeer (8092) in ${town.name}`);
            assert.equal(bot.signsVisit?.target?.npcSelfId, 8092);
            if (key === 'rune_town') {
                assert(bot.signsVisit.expires > 10000 + 45000 && bot.signsVisit.expires <= 10000 + 120000,
                    'distant Rune Marketeer walk scales visit.expires beyond 45s');
            }
            if (key === 'giran_town') {
                assert.equal(bot.signsVisit.expires, 10000 + 45000,
                    'nearby Giran Marketeer keeps 45s minimum visit.expires');
            }
        }

        // All 3 previously skipped Priests: Hunter's Village Dawn (8168), Goddard Dusk (8693), Rune Dawn (8694)
        run.state.period = R.VALIDATE;
        const priestCases = [
            { key: 'hunters_village', side: R.DAWN, expectedNpc: 8168 },
            { key: 'goddard_town', side: R.DUSK, expectedNpc: 8693 },
            { key: 'rune_town', side: R.DAWN, expectedNpc: 8694 }
        ];
        for (const { key, side, expectedNpc } of priestCases) {
            const town = TownRespawn.towns[key];
            run.state.winner = side;
            run.state.players[101] = { side, seal: R.AVARICE, contribution: 100, credit: 5000 };
            const bot = makeBotIn([town.locX, town.locY, town.locZ], []);
            assert.equal(Visit.tick(bot, bot.actor, 10000), true, `BotVisit must find Priest ${expectedNpc} in ${town.name}`);
            assert.equal(bot.signsVisit?.target?.npcSelfId, expectedNpc);
        }
    } finally {
        Event.current = origCurrent;
        TownNpcApproach.planOpen = origPlanOpen;
        World.npc = origNpc;
    }
}

async function unsealAndColdChurn() {
    const C4Unseal = invoke('GameServer/Items/C4Unseal');
    const BotMammonUnseal = invoke('GameServer/Bot/AI/BotMammonUnseal');
    const { lifecycleKind } = require('../src/GameServer/Bot/Population/ColdSimulationKernel');

    const origSevenSigns = options.default.SevenSigns;
    try {
        options.default.SevenSigns = { ...(origSevenSigns || {}), enabled: true };
        const bGradeGlove = C4Unseal.recipes.find((r) => C4Unseal.townSource(r.sourceId));
        const aGradeArmor = C4Unseal.recipes.find((r) => !C4Unseal.townSource(r.sourceId));
        assert.ok(bGradeGlove && aGradeArmor, 'found B-grade town and A/S-grade non-town unseal recipes');

        const makeState = (itemId) => ({
            characterId: 201,
            level: 65,
            classId: 2,
            phase: 'cold',
            activity: 'hunting',
            inventory: {
                [itemId]: { selfId: itemId, amount: 1, equipped: false },
                57: { selfId: 57, amount: 5000000, equipped: false }
            },
            stats: { woken: { build: 1 } }
        });

        assert.ok(BotMammonUnseal.candidate(makeState(bGradeGlove.sourceId)), 'B-grade glove eligible for Pushkin');
        assert.equal(BotMammonUnseal.candidate(makeState(aGradeArmor.sourceId)), null, 'A/S-grade armor ineligible for Pushkin while Seven Signs enabled');

        // Positive control: B-grade glove routes to 'command'
        assert.equal(lifecycleKind(makeState(bGradeGlove.sourceId)), 'command', 'Pushkin-eligible B-grade glove routes to command');

        // Regression: Pushkin-ineligible A/S-grade sealed armor must NOT bounce to main-thread 'command' while Seven Signs enabled
        assert.notEqual(
            lifecycleKind(makeState(aGradeArmor.sourceId)),
            'command',
            `lifecycleKind must not route Pushkin-ineligible sealed item ${aGradeArmor.sourceId} to command while Seven Signs is enabled`
        );

        // Positive control: when Seven Signs is disabled (permanent Mammon in Giran), A/S-grade armor DOES route to 'command'
        options.default.SevenSigns = { ...(origSevenSigns || {}), enabled: false };
        assert.equal(lifecycleKind(makeState(aGradeArmor.sourceId)), 'command', 'A/S-grade armor routes to command when Seven Signs is disabled');
    } finally {
        options.default.SevenSigns = origSevenSigns;
    }

    // Bots.schedule must skip full-bag (80/80) cold winning bots without fencing the worker,
    // while 79/80 slots DOES fence and schedule settlement.
    const origSeedStates = Life.populationSeedStates;
    const origCachedState = Life.cachedState;
    const origReady = worker.ready;
    const origStopping = worker.stopping;
    const origIsFenced = worker.isFenced;
    const origFenceBot = worker.fenceBot;
    const origPost = worker.post;
    const origEventCurrent = Event.current;
    try {
        const makeColdBot = (id, slotCount, classId = 2) => {
            const inventory = {};
            for (let i = 0; i < slotCount; i++) {
                inventory[1864 + i] = { selfId: 1864 + i, amount: 1, stackable: false, equipped: false };
            }
            return {
                characterId: id,
                accountName: `bot_full_${id}`,
                phase: 'cold',
                activity: 'hunting',
                level: 50,
                spotId: '16_20:plains',
                stats: { classId, clanId: 0 },
                inventory
            };
        };
        const fullBot = makeColdBot(701, 80, 2);
        const roomBot = makeColdBot(702, 79, 2);
        const dwarfRoomBot = makeColdBot(703, 85, 55);
        const dwarfFullBot = makeColdBot(704, 100, 55);
        const fenced = [];
        worker.ready = true;
        worker.stopping = false;
        worker.isFenced = () => false;
        worker.post = () => true;
        worker.fenceBot = async (id) => { fenced.push(id); return { ok: false }; };

        const run = {
            phase: '1/3',
            cfg: R.settings({ enabled: true, botParticipation: true }),
            state: {
                cycle: 1,
                period: R.VALIDATE,
                winner: R.DAWN,
                owners: [0, R.DAWN, R.DAWN, R.DAWN],
                players: {
                    701: { side: R.DAWN, seal: R.AVARICE, contribution: 100, credit: 5000 },
                    702: { side: R.DAWN, seal: R.AVARICE, contribution: 100, credit: 5000 },
                    703: { side: R.DAWN, seal: R.AVARICE, contribution: 100, credit: 5000 },
                    704: { side: R.DAWN, seal: R.AVARICE, contribution: 100, credit: 5000 }
                }
            }
        };
        Event.current = () => run;

        // Full 80/80 human bot: schedule must NOT fence or create run.pending
        Life.populationSeedStates = () => [fullBot];
        Life.cachedState = (id) => (id === 701 ? fullBot : null);
        Bots.schedule(run, 10000);
        assert.equal(fenced.length, 0, 'Bots.schedule must skip full-bag cold bot without fencing');
        assert.equal(run.pending, undefined, 'Bots.schedule must not start settle when all queued bots have full bags');

        // Positive control: 79/80 human bot DOES get scheduled and fenced
        run.sweepPhase = null;
        Life.populationSeedStates = () => [roomBot];
        Life.cachedState = (id) => (id === 702 ? roomBot : null);
        Bots.schedule(run, 20000);
        await run.pending;
        assert.deepEqual(fenced, [702], 'positive control: 79/80 cold bot is scheduled and fenced');

        // Cold Dwarf (classId 55, 100-slot capacity): 85/100 allowed, 100/100 skipped
        fenced.length = 0;
        run.sweepPhase = null;
        Life.populationSeedStates = () => [dwarfFullBot];
        Life.cachedState = (id) => (id === 704 ? dwarfFullBot : null);
        Bots.schedule(run, 30000);
        assert.equal(fenced.length, 0, '100/100 full cold Dwarf is skipped without fencing');

        run.sweepPhase = null;
        Life.populationSeedStates = () => [dwarfRoomBot];
        Life.cachedState = (id) => (id === 703 ? dwarfRoomBot : null);
        Bots.schedule(run, 40000);
        await run.pending;
        assert.deepEqual(fenced, [703], '85/100 cold Dwarf uses 100-slot capacity and is scheduled');
    } finally {
        Life.populationSeedStates = origSeedStates;
        Life.cachedState = origCachedState;
        worker.ready = origReady;
        worker.stopping = origStopping;
        worker.isFenced = origIsFenced;
        worker.fenceBot = origFenceBot;
        worker.post = origPost;
        Event.current = origEventCurrent;
    }
}

async function main() {
    const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-signs-bots-'));
    options.default.Database.path = path.join(directory, 'world.sqlite');
    options.default.SevenSigns = {};
    Data.init({ validate: false });
    policy();
    soloDungeonRouting();
    await hotPartyDungeonAccess();
    await botVisitGuards();
    botVisitTownNpcs();
    await unsealAndColdChurn();
    World.user = { sessions: [] };
    World.npc = { spawns: [], grid: {}, nextId: 1000000, raidBossRespawnTimers: new Map() };
    Database.init();
    const find = id => World.npc.spawns.find(n => n.fetchSelfId() === id);
    const count = async (id, item) => (await Database.fetchItems(id)).find(i => i.selfId === item)?.amount || 0;
    try {
        await Event.start(World);
        const run = Event.current();
        clearInterval(run.timer);
        await Event.transact(run, state => {
            state.period = R.COMPETE;
            state.next = Date.now() + 86400000;
        });
        const priest = find(8085);
        const pos = { locX: priest.fetchLocX(), locY: priest.fetchLocY(), locZ: priest.fetchLocZ() };
        async function create(account, name) {
            await Database.createAccount(account, 'test');
            await Database.createCharacter(account, { name, race: 0, classId: 2, maxHp: 300, maxMp: 120,
                sex: 0, face: 0, hair: 0, hairColor: 0, ...pos });
            const [character] = await Database.fetchCharacters(account);
            await Database.updateCharacterExperience(character.id, 40, Number(Data.experience[39]), 100);
            await Database.setItem(character.id, { selfId: 6361, name: Event.item(6361).template.name, amount: 100 });
            return character;
        }
        const cold = await create('bot_signs_cold', 'SignsCold');
        const hot = await create('bot_signs_hot', 'SignsHot');
        const id = Number(cold.id);
        const inventory = Life.inventorySummaryFromItems(await Database.fetchItems(id));
        const now = Date.now();
        await Database.execute([`INSERT INTO bot_life_state (characterId, accountName, characterName, phase, activity, level, exp,
            activityStartedAt, nextResolveAt, lastResolvedAt, locX, locY, locZ, hp, maxHp, mp, maxMp,
            statsJson, inventorySummary, updatedAt) VALUES (?, ?, ?, 'cold', 'hunting', 40, ?, ?, ?, ?, ?, ?, ?,
            300, 300, 120, 120, ?, ?, ?)`, [id, 'bot_signs_cold', cold.name, Number(Data.experience[39]),
            now, now + 600000, now, pos.locX, pos.locY, pos.locZ, JSON.stringify({ classId: 2 }), JSON.stringify(inventory), now]]);
        assert(await Life.init());
        await worker.start({ executeWorkerLifecycleCommand() { return null; } });
        for (let i = 0; i < 300 && !worker.ready; i++) await new Promise(resolve => setTimeout(resolve, 50));
        assert(worker.ready);
        await Database.execute(['UPDATE bot_life_state SET simulationRevision=simulationRevision+1 WHERE characterId=?', [id]]);
        const [changesBeforeNoop] = await Database.execute(['SELECT total_changes() AS n']);
        await Bots.settle(run, [id], worker);
        const [changesAfterNoop] = await Database.execute(['SELECT total_changes() AS n']);
        assert.equal(changesAfterNoop.n, changesBeforeNoop.n, 'no-op Bots.settle must not rewrite seven_signs SQLite row');
        assert(!run.state.players[id], 'a stale worker snapshot cannot spend stones or cast a vote');
        assert.equal(await count(id, 6361), 100);
        await Life.reloadRow(id);
        await Event.tick(run);
        await run.pending;
        const [changesAfterReal] = await Database.execute(['SELECT total_changes() AS n']);
        assert(changesAfterReal.n > changesAfterNoop.n, 'positive control: real settlement writes to SQLite');
        assert.equal(run.state.players[id]?.credit, 500);
        assert.equal(await count(id, 6361), 0);
        assert(!Life.cachedState(id).inventory[6361]);
        assert(!worker.isFenced(id));
        const session = { accountId: 'bot_signs_hot', plan: 'shopping', dataSendToMe() {}, dataSendToOthers() {} };
        const template = Data.classTemplates.find(t => t.classId === 2);
        const actor = session.actor = new Actor(session, { ...utils.crushOb(template), ...hot, ...pos,
            level: 40, hp: 300, mp: 120, maxLoad: 50000, isOnline: true, items: [], paperdoll: {} });
        for (const row of await Database.fetchItems(hot.id)) actor.backpack.insertItem(row.id, row.selfId, row);
        session.playerAutopilot = true;
        await Visit.exchange(session, priest);
        assert(!run.state.players[hot.id]);
        session.playerAutopilot = false;
        session.plan = 'hunting';
        assert(Visit.tick(session, actor));
        await session.signsVisit.pending;
        assert.equal(session.plan, 'hunting');
        assert.equal(run.state.players[hot.id].credit, 500);
        assert.equal(await count(hot.id, 6361), 0);
        await Event.transact(run, state => { state.next = Date.now() - 16 * R.MIN; });
        await Event.tick(run);
        await run.pending;
        assert.equal(run.state.winner, R.DUSK);
        assert.equal(run.state.period, R.VALIDATE);
        assert.equal(await count(id, 5575), 500);
        assert(Visit.tick(session, actor, Date.now() + 6000));
        await session.signsVisit.pending;
        assert.equal(await count(hot.id, 5575), 500);
        const market = find(8092);
        actor.setLocXYZ({ locX: market.fetchLocX(), locY: market.fetchLocY(), locZ: market.fetchLocZ() });
        assert(Visit.tick(session, actor, Date.now() + 12000));
        await session.signsVisit.pending;
        await Bots.settle(run, [id], worker);
        await Bots.settle(run, [id], worker);
        for (const who of [id, hot.id]) {
            assert.equal(await count(who, 5575), 0);
            assert.equal(await count(who, 57), 500);
            assert.equal(run.state.players[who].credit, 0);
        }
        assert.equal(Life.cachedState(id).adena, 500);
        assert.equal(Life.cachedState(id).inventory[57].amount, 500);
        assert(worker.ready);
        console.log('PASS Seven Signs bot registration, eligibility, party access, worker settlement and town exchange');
    } finally {
        Event.stop(World);
        await worker.stop();
        await Database.close();
        for (const name of fs.readdirSync(directory)) fs.unlinkSync(path.join(directory, name));
        fs.rmdirSync(directory);
    }
}

main().catch(err => { console.error(err); process.exitCode = 1; });
