const assert = require('assert');

require('../src/Global');

const DataCache = invoke('GameServer/DataCache');
const World = invoke('GameServer/World/World');
const RestingState = invoke('GameServer/Bot/AI/States/RestingState');

DataCache.init();

// E71: a resting hot bot that is attacked takes the same danger moment as a
// hunting one (E70) instead of fleeing while its HP is under 0.95.
function item(selfId, amount, objectId = selfId + 100000) {
    return { fetchSelfId: () => selfId, fetchAmount: () => amount, fetchId: () => objectId };
}

function build({ potions = 0, mobHp = 10, mobPAtk = 1, economy = true } = {}) {
    let seated = true;
    const used = [];
    const bot = {
        effects: {}, moves: [],
        fetchId: () => 2000020, fetchName: () => 'resting', fetchClassId: () => 0, fetchLevel: () => 10,
        fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0,
        fetchHp: () => 50, fetchMaxHp: () => 100, fetchMp: () => 50, fetchMaxMp: () => 50,
        fetchPAtk: () => 100, fetchPDef: () => 100, fetchAtkSpd: () => 300, fetchMAtk: () => 10, fetchCastSpd: () => 333,
        fetchKarma: () => 0, fetchIsOnline: () => true,
        state: {
            fetchDead: () => false, fetchCasts: () => false, fetchHits: () => false, fetchTowards: () => false,
            fetchSeated: () => seated, setSeated: (value) => { seated = value; },
            fetchAnimated: () => false, setAnimated() {}
        },
        canUseSkill: () => true,
        backpack: {
            fetchItems: () => (potions ? [item(1060, potions)] : []),
            buildItemSkill: () => ({ fetchSelfId: () => 2031 }),
            useItem: (_session, objectId) => used.push(objectId)
        },
        select(data) { this.selected = data.id; },
        unselect() { this.selected = undefined; },
        moveTo(coords) { this.moves.push(coords); }
    };
    const mob = {
        fetchId: () => 7001, fetchName: () => 'angry mob', fetchAttackable: () => true, isDead: () => false,
        fetchHp: () => mobHp, fetchMaxHp: () => mobHp,
        fetchLocX: () => 120, fetchLocY: () => 0, fetchLocZ: () => 0,
        matchupTarget: { maxHp: mobHp, pAtk: mobPAtk, pDef: 100, atkSpd: 300, vulnerabilities: {} }
    };
    const session = {
        accountId: 'bot_resting_moment', actor: bot, plan: 'resting', recoveryLocked: true,
        incomingThreatId: mob.fetchId(), incomingThreatAt: Date.now(), dataSendToOthers() {}, dataSendToMeAndOthers() {}
    };
    // The decision the body received (DecisionEvents.receive: decided);
    // without one the price of death is unknown.
    session.heldEconomy = economy ? { decided: true, deathHours: 0.5, riskWeight: 1.5, moneyPrice: 1 / 10000, network: { activity: null } }
        : { deathHours: NaN, network: { activity: null } };
    World.user = { sessions: [session] };
    World.npc = { spawns: [mob] };
    World.fetchNpcsInRadius = () => [];
    const fights = [];
    const BotAI = { say() {}, executeCombat: (_session, _bot, npc) => fights.push(npc.fetchId()) };
    RestingState.tick(session, bot, {}, BotAI);
    return { session, bot, fights, used, seated: () => seated };
}

// A bot that wins the race stands up and fights the attacker.
let run = build();
assert.strictEqual(run.session.plan, 'hunting', 'a resting bot that wins the race fights back');
assert.deepStrictEqual(run.fights, [7001], 'it takes the attacker as its target');
assert.strictEqual(run.seated(), false, 'it stands up to fight');
assert.strictEqual(run.session.currentTargetId, 7001);

// A bot losing the race with a potion in the bag drinks it.
run = build({ potions: 3, mobHp: 100, mobPAtk: 80 });
assert.strictEqual(run.used.length, 1, 'a resting bot losing the race drinks a cheap potion');
assert.notStrictEqual(run.session.plan, 'fleeing', 'it does not run while it drinks');

// Losing without a potion: it flees as before.
run = build({ mobHp: 100, mobPAtk: 80 });
assert.strictEqual(run.session.plan, 'fleeing', 'a resting bot losing the race with no potion flees');
assert.deepStrictEqual(run.fights, []);

// No held economy: the author rule (flee while recovery is locked) stays.
run = build({ economy: false });
assert.strictEqual(run.session.plan, 'fleeing', 'without a price of death the author rule decides');

// Waiting on no_hunting_spot must not oscillate sit -> stand -> sit on full-HP/MP bots,
// while still waking promptly when a valid spot, occupation, or threat arrives.
{
    const BotDecisionService = invoke('GameServer/Bot/AI/BotDecisionService');
    const DecisionEvents = invoke('GameServer/Bot/AI/DecisionEvents');
    const SpotService = invoke('GameServer/Bot/AI/SpotService');
    const HuntingState = invoke('GameServer/Bot/AI/States/HuntingState');
    const BotAI = invoke('GameServer/Bot/BotAI');
    World.npc = World.npc || { spawns: [], grid: {} };

    const saved = {
        needSpot: DecisionEvents.needSpot,
        heldSpotId: DecisionEvents.heldSpotId,
        spotHeld: DecisionEvents.spotHeld,
        stop: DecisionEvents.stop,
        commandPending: DecisionEvents.commandPending,
        statsFor: DecisionEvents.statsFor,
        findSpot: SpotService.findById,
        say: BotAI.say,
        suggest: BotDecisionService.suggest
    };

    try {
        let heldSpot = 's1';
        let mockStats = {};
        let stopCalls = 0;
        DecisionEvents.needSpot = () => 'none';
        DecisionEvents.heldSpotId = () => heldSpot;
        DecisionEvents.spotHeld = () => {};
        DecisionEvents.stop = () => { stopCalls += 1; };
        DecisionEvents.commandPending = () => false;
        DecisionEvents.statsFor = () => mockStats;
        SpotService.findById = (id) => (id ? { id, center: { locX: 50000, locY: 50000, locZ: -3000 }, radius: 500 } : null);
        BotAI.say = () => {};
        World.npc = { spawns: [] };

        const bot = {
            hp: 1000, maxHp: 1000, mp: 1000, maxMp: 1000,
            effects: {},
            fetchId: () => 2000077,
            fetchName: () => 'headless-char-77',
            fetchLevel: () => 40,
            fetchClassId: () => 2,
            fetchKarma: () => 0,
            fetchIsOnline: () => true,
            fetchHp() { return this.hp; },
            fetchMaxHp() { return this.maxHp; },
            fetchMp() { return this.mp; },
            fetchMaxMp() { return this.maxMp; },
            fetchLocX: () => 83400, fetchLocY: () => 147943, fetchLocZ: () => -3404,
            isDead: () => false,
            skillset: { fetchSkills: () => [] },
            backpack: { fetchItems: () => [] },
            state: {
                seated: false,
                fetchSeated() { return this.seated; },
                setSeated(v) { this.seated = v; },
                fetchAnimated: () => false,
                setAnimated() {},
                fetchHits: () => false,
                fetchCasts: () => false,
                fetchTowards: () => false,
                fetchDead: () => false
            },
            automation: { abortAll() {}, replenishVitals() {} },
            attack: { clearTimers() {}, abortCast() {} },
            unselect() {}
        };
        const session = {
            actor: bot,
            accountId: 'bot_headless_77',
            botSession: true,
            plan: 'hunting',
            currentSpot: null,
            pendingFarmDepartureAnnouncement: true,
            heldEconomy: { decided: true, network: { decisionSeq: 1 } },
            dataSendToMe() {},
            dataSendToOthers() {},
            dataSendToMeAndOthers() {}
        };
        bot.session = session;

        const status = {
            available: true,
            mode: 'hunting',
            level: 40,
            blockers: [],
            location: { locX: 83400, locY: 147943, locZ: -3404 }
        };
        session.botStatus = status;

        // Positive control: when a valid held spot exists ('s1'), BotDecisionService returns move_to_spot.
        heldSpot = 's1';
        const withSpot = BotDecisionService.suggest(status, session);
        assert.strictEqual(withSpot.action, 'move_to_spot', 'positive control: bot with valid spot moves to spot');

        // BotDecisionService.suggest must stay pure with respect to session.noHuntingSpotWait
        // and return wait metadata for HuntingState to attach upon entering resting.
        heldSpot = null;
        const preview = BotDecisionService.suggest(status, session);
        assert.strictEqual(preview.action, 'rest');
        assert.strictEqual(preview.reason, 'no_hunting_spot');
        assert.deepStrictEqual(preview.wait, { activityKey: null, decisionSeq: 1 });
        assert.strictEqual(session.noHuntingSpotWait, undefined,
            'BotDecisionService.suggest must not mutate session.noHuntingSpotWait directly');

        // Full-HP/MP bot in town with no spot running HuntingState -> RestingState must not oscillate,
        // and flushes DecisionEvents.stop once while waiting so STOP-plane situations can wake.
        stopCalls = 0;
        let oscillations = 0;
        for (let cycle = 0; cycle < 4; cycle += 1) {
            if (session.plan === 'hunting') {
                session.botStatus = { ...status, mode: 'hunting' };
                HuntingState.tick(session, bot, {}, BotAI);
            }
            if (session.plan === 'resting') {
                RestingState.tick(session, bot, {}, BotAI);
                if (session.plan === 'hunting' && !bot.state.fetchSeated()) {
                    oscillations += 1;
                }
            }
        }
        assert.strictEqual(
            oscillations,
            0,
            `Full-HP/MP bot with no_hunting_spot must not oscillate sit/stand (oscillated ${oscillations} times)`
        );
        assert.strictEqual(session.plan, 'resting', 'bot stays in resting while no hunting spot is available');
        assert.strictEqual(bot.state.fetchSeated(), true, 'bot stays seated while waiting for a hunting spot');
        assert.strictEqual(stopCalls, 1, 'recovered waiter flushes DecisionEvents.stop once so STOP-plane situations wake');

        // Prompt wake control 1: once a valid hunting spot becomes available, the next RestingState tick stands up and resumes hunting.
        heldSpot = 's1';
        RestingState.tick(session, bot, {}, BotAI);
        assert.strictEqual(session.plan, 'hunting', 'bot wakes immediately when a valid hunting spot arrives');
        assert.strictEqual(bot.state.fetchSeated(), false, 'bot stands up when waking for a new hunting spot');
        assert.strictEqual(BotDecisionService.suggest({ ...status, mode: 'hunting' }, session).action, 'move_to_spot',
            'woken bot immediately routes to the newly available spot');

        const enterNoSpotRest = () => {
            heldSpot = null;
            mockStats = {};
            delete session.spotAsk;
            session.plan = 'hunting';
            bot.state.setSeated(false);
            session.botStatus = { ...status, mode: 'hunting' };
            HuntingState.tick(session, bot, {}, BotAI);
            assert.strictEqual(session.plan, 'resting');
            RestingState.tick(session, bot, {}, BotAI);
            assert.strictEqual(session.plan, 'resting');
        };

        // Prompt wake control 2: spotAsk.retryAt expiry wakes waiter to re-poll for newly freed spots.
        enterNoSpotRest();
        session.spotAsk = { at: 2, none: true, attempts: 1, retryAt: Date.now() + 60000 };
        RestingState.tick(session, bot, {}, BotAI);
        assert.strictEqual(session.plan, 'resting', 'unexpired spotAsk.retryAt keeps bot seated');
        session.spotAsk.retryAt = Date.now() - 1;
        RestingState.tick(session, bot, {}, BotAI);
        assert.strictEqual(session.plan, 'hunting', 'expired spotAsk.retryAt wakes bot to re-poll for spots');
        assert.strictEqual(bot.state.fetchSeated(), false);

        // Prompt wake control 3: TOWN-plane waiting (0x0100) must keep the bot seated with 0 oscillations,
        // while newly arriving STOP-plane waiting (0x01) flushes DecisionEvents.stop once in place without spamming.
        enterNoSpotRest();
        mockStats = { waiting: 0x0100, situationSeq: 1 };
        const stopsBeforeTownWait = stopCalls;
        let townWaitOscillations = 0;
        for (let cycle = 0; cycle < 4; cycle += 1) {
            if (session.plan === 'hunting') {
                session.botStatus = { ...status, mode: 'hunting' };
                HuntingState.tick(session, bot, {}, BotAI);
            }
            if (session.plan === 'resting') {
                RestingState.tick(session, bot, {}, BotAI);
                if (session.plan === 'hunting' && !bot.state.fetchSeated()) townWaitOscillations += 1;
            }
        }
        assert.strictEqual(townWaitOscillations, 0, 'TOWN-plane waiting bits must not cause sit-stand oscillations');
        assert.strictEqual(session.plan, 'resting', 'TOWN-plane waiting keeps no_hunting_spot waiter seated');
        assert.strictEqual(bot.state.fetchSeated(), true);
        assert.strictEqual(stopCalls, stopsBeforeTownWait, 'TOWN-plane bits alone must not re-flush DecisionEvents.stop');

        mockStats = { waiting: 1, situationSeq: 2 };
        RestingState.tick(session, bot, {}, BotAI);
        assert.strictEqual(session.plan, 'resting', 'STOP-plane flush happens while staying seated');
        assert.strictEqual(bot.state.fetchSeated(), true);
        assert.strictEqual(stopCalls, stopsBeforeTownWait + 1, 'new STOP-plane waiting flushes DecisionEvents.stop once');
        RestingState.tick(session, bot, {}, BotAI);
        assert.strictEqual(stopCalls, stopsBeforeTownWait + 1, 'unchanged STOP-plane waiting/seq does not spam DecisionEvents.stop');

        // Prompt wake control 4: same-occupationKey non-hunting leaf with a new decisionSeq wakes the waiter.
        const shopLeaf = { activity: 'shopping', town: 'Giran', kind: 'buy' };
        session.heldEconomy = { decided: true, network: { decisionSeq: 10, activity: shopLeaf } };
        enterNoSpotRest();
        session.heldEconomy = { decided: true, network: { decisionSeq: 11, activity: { ...shopLeaf } } };
        RestingState.tick(session, bot, {}, BotAI);
        assert.strictEqual(session.plan, 'hunting', 'new decisionSeq with identical occupationKey wakes no_hunting_spot waiter');
        assert.strictEqual(bot.state.fetchSeated(), false);
        session.heldEconomy = { decided: true, network: { decisionSeq: 12 } };

        // readyLook guard: a 100%-MP summoner whose maxMp cannot afford any summon skill must NOT
        // return ground_needs_rest (which would loop forever); it falls through to ground_unhuntable / spot_empty.
        const Matchup = invoke('GameServer/Bot/AI/BotTargetMatchup');
        const Tactics = invoke('GameServer/Bot/AI/SummonerTactics');
        const RestPolicy = invoke('GameServer/Bot/AI/RestPolicy');
        const Route = invoke('GameServer/Bot/Population/BotRoute');
        const savedLook = {
            actorProfiles: Matchup.actorProfiles,
            actorReadyProfiles: Matchup.actorReadyProfiles,
            spotShares: Matchup.spotShares,
            admitsNone: Matchup.admitsNone,
            petRestView: Tactics.petRestView,
            summonSkills: Tactics.summonSkills,
            summonSkill: Tactics.summonSkill,
            restWaitsForMana: RestPolicy.restWaitsForMana,
            physicalSpot: Route.physicalSpot,
            arrivedAt: Route.arrivedAt,
            replaceStats: DecisionEvents.replaceStats,
            raiseDecision: DecisionEvents.raiseDecision
        };
        try {
            const asIs = [{ as: 'is' }], ready = [{ as: 'ready' }];
            const groundSpot = { id: 's1', center: { locX: 50000, locY: 50000, locZ: -3000 }, radius: 500 };
            let raisedEmpty = 0;
            Matchup.actorProfiles = () => asIs;
            Matchup.actorReadyProfiles = () => ready;
            Matchup.spotShares = (profiles) => profiles;
            Matchup.admitsNone = (shares) => shares === asIs;
            Tactics.petRestView = () => null;
            Tactics.summonSkills = () => [{ fetchConsumedMp: () => 1200 }];
            Tactics.summonSkill = () => null;
            RestPolicy.restWaitsForMana = () => true;
            Route.physicalSpot = () => groundSpot;
            Route.arrivedAt = () => true;
            DecisionEvents.replaceStats = () => {};
            DecisionEvents.raiseDecision = (_s, name) => { if (name === 'spot_empty') raisedEmpty += 1; };

            heldSpot = 's1';
            mockStats = {};
            const fullMpSummoner = { ...bot, hp: 1000, maxHp: 1000, mp: 1000, maxMp: 1000, fetchClassId: () => 14 };
            const fullMpSession = {
                ...session,
                actor: fullMpSummoner,
                plan: 'hunting',
                noTargetTicks: 3,
                groundLookedAt: null,
                heldEconomy: { decided: true, network: { activity: { activity: 'hunting', spotId: 's1' } } }
            };
            const fullDecision = BotDecisionService.suggest({ ...status, mode: 'hunting' }, fullMpSession);
            assert.strictEqual(fullDecision.reason, 'ground_unhuntable',
                '100%-MP summoner unable to afford summon must raise spot_empty instead of looping in ground_needs_rest');
            assert.strictEqual(raisedEmpty, 1);
        } finally {
            Object.assign(Matchup, {
                actorProfiles: savedLook.actorProfiles,
                actorReadyProfiles: savedLook.actorReadyProfiles,
                spotShares: savedLook.spotShares,
                admitsNone: savedLook.admitsNone
            });
            Object.assign(Tactics, {
                petRestView: savedLook.petRestView,
                summonSkills: savedLook.summonSkills,
                summonSkill: savedLook.summonSkill
            });
            RestPolicy.restWaitsForMana = savedLook.restWaitsForMana;
            Route.physicalSpot = savedLook.physicalSpot;
            Route.arrivedAt = savedLook.arrivedAt;
            DecisionEvents.replaceStats = savedLook.replaceStats;
            DecisionEvents.raiseDecision = savedLook.raiseDecision;
        }

        // ground_needs_rest at >=95% MP (e.g. summoner waiting for full MP to summon) must set restWhole=true
        // so RestingState keeps the bot seated until full MP instead of standing up immediately.
        mockStats = {};
        const summoner = {
            ...bot,
            hp: 1000, maxHp: 1000, mp: 960, maxMp: 1000,
            fetchId: () => 2000078,
            fetchName: () => 'headless-char-78',
            fetchClassId: () => 14, // Warlock (mana-waiting summoner)
            fetchKarma: () => 0,
            fetchIsOnline: () => true,
            skillset: { fetchSkills: () => [] },
            backpack: { fetchItems: () => [] },
            state: {
                seated: false,
                fetchSeated() { return this.seated; },
                setSeated(v) { this.seated = v; },
                fetchAnimated: () => false,
                setAnimated() {},
                fetchHits: () => false,
                fetchCasts: () => false,
                fetchTowards: () => false,
                fetchDead: () => false
            }
        };
        const summonerSession = {
            actor: summoner,
            accountId: 'bot_headless_78',
            botSession: true,
            plan: 'hunting',
            currentSpot: null,
            heldEconomy: { decided: true, network: { activity: { activity: 'hunting', spotId: 's1' } } },
            botStatus: { ...status, mode: 'hunting' },
            dataSendToMe() {},
            dataSendToOthers() {},
            dataSendToMeAndOthers() {}
        };
        summoner.session = summonerSession;
        assert.strictEqual(RestingState.rested(summonerSession, summoner), true,
            'baseline: 96% MP is already >= normal rested threshold');
        BotDecisionService.suggest = () => ({ action: 'rest', reason: 'ground_needs_rest' });
        HuntingState.tick(summonerSession, summoner, {}, BotAI);
        assert.strictEqual(summonerSession.plan, 'resting', 'ground_needs_rest enters resting');
        assert.strictEqual(summonerSession.restWhole, true, 'ground_needs_rest above normal rest threshold must set restWhole=true');
        RestingState.tick(summonerSession, summoner, {}, BotAI);
        assert.strictEqual(summonerSession.plan, 'resting', 'bot stays resting at 96% MP until full MP bar is reached');
        summoner.mp = 1000;
        RestingState.tick(summonerSession, summoner, {}, BotAI);
        assert.strictEqual(summonerSession.plan, 'hunting', 'bot stands up and resumes hunting once MP reaches 100%');
        assert.strictEqual(summonerSession.restWhole, false);
    } finally {
        DecisionEvents.needSpot = saved.needSpot;
        DecisionEvents.heldSpotId = saved.heldSpotId;
        DecisionEvents.spotHeld = saved.spotHeld;
        DecisionEvents.stop = saved.stop;
        DecisionEvents.commandPending = saved.commandPending;
        DecisionEvents.statsFor = saved.statsFor;
        SpotService.findById = saved.findSpot;
        BotAI.say = saved.say;
        BotDecisionService.suggest = saved.suggest;
    }
}

console.log('Bot resting danger moment tests passed');
