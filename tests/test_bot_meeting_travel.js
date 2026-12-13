'use strict';
const assert = require('node:assert/strict');
require('../src/Global');
const Travel = invoke('GameServer/Bot/AI/BotTownTravel');
const Routes = require('../src/GameServer/Bot/Travel/TravelRoutes');
const NativeTeleport = invoke('GameServer/Actor/Generics/TeleportTo');
const originalInvoke = global.invoke, originalBetween = Routes.between, originalTimeout = global.setTimeout;
let nativeMode = false;
let x = 0, karma = 0, casting = false, paid = [], acknowledgements = [], teleports = [], moves = [], cancelled = [], published = [];
// The meeting's other side is a far (cold) bot: every meeting write fences its row too.
const far = { characterId: 2, phase: 'cold', simulationRevision: 7 };
const actor = { fetchId: () => 1, isDead: () => false, fetchHp: () => 100,
    fetchLocX: () => x, fetchLocY: () => 0, fetchLocZ: () => 0,
    fetchKarma: () => karma,
    state: { fetchHits: () => false, fetchCasts: () => casting, setCasts: value => { casting = value; } },
    moveTo: movement => moves.push(movement) };
const session = { actor, tradeMeetingPresence: {} };
const meeting = { id: 1, state: 'accepted', locX: 2000, locY: 0, locZ: 0,
    routeA: JSON.stringify({ fee: 300, scroll: false }), routeReserveA: 300, nextLegA: 1, legA: null };
const database = { fetchTradeMeeting: async () => ({ ...meeting }), fetchItems: async () => [],
    payTradeMeetingLeg: async (_id, side, sequence, legId, fee, scroll) => {
        assert.equal(side, 0);
        if (meeting.legA) assert.deepEqual(JSON.parse(meeting.legA), { sequence, legId, fee, scroll });
        else { paid.push(fee); meeting.routeReserveA -= fee; meeting.legA = JSON.stringify({ sequence, legId, fee, scroll }); meeting.nextLegA++; }
        return { coldLifeRows: { 2: far } };
    }, acknowledgeTradeMeetingLeg: async (_id, side, sequence) => {
        assert.equal(side, 0); assert.equal(JSON.parse(meeting.legA).sequence, sequence);
        acknowledgements.push(sequence); meeting.legA = null;
    }, cancelTradeMeeting: async (id, reason) => { cancelled.push({ id, reason }); return { coldLifeRows: { 2: far } }; } };
global.invoke = name => {
    if (nativeMode && name === path.actor) return { updatePosition: (_session, _actor, point) => { x = point.locX; } };
    if (nativeMode && name === 'GameServer/Pets/PetTravel') return { begin: () => [], finish() {} };
    if (name === 'Database') return database;
    if (name === 'GameServer/Bot/Population/BotLifeState') return { acceptLifecycleRow: row => ({ ...row }) };
    if (name === 'GameServer/Bot/Population/ColdSimulationCoordinator') return { notifyState: state => { published.push(state.characterId); } };
    if (name === 'GameServer/AfkTrade/AfkTradeService') return { syncOnlineInventory: async () => {} };
    if (name === 'GameServer/World/World') return { notifyUserStateChanged() {}, npc: { spawns: [{
        fetchSelfId: () => 1, fetchLocX: () => x < 1000 ? 0 : 1400, fetchLocY: () => 0, fetchLocZ: () => 0 }] } };
    if (name === 'GameServer/Actor/Generics/TeleportTo') return (_session, _actor, point, options) => {
        teleports.push({ point, arrive: options.onArrival }); return true;
    };
    return originalInvoke(name);
};
Routes.between = position => ({ start: { locX: position.locX < 1000 ? 0 : 1400, locY: 0 }, route: {
    fee: position.locX >= 2000 ? 0 : position.locX < 1000 ? 300 : 200, steps: position.locX >= 2000 ? [] : [{
    npcId: 1, locX: position.locX < 1000 ? 1000 : 2000, locY: 0, locZ: 0,
    fee: position.locX < 1000 ? 100 : 200 }] } });
(async () => {
    try {
        await Travel.requestMeeting(session, actor, meeting, 0);
        assert.deepEqual(paid, [100], 'reserve is paid one performed hop at a time');
        assert.deepEqual(published, [2], 'the hop\'s fence reaches the far side\'s worker row');
        assert.deepEqual(acknowledgements, [], 'departure is not physical arrival');
        await Travel.requestMeeting(session, actor, meeting, 0);
        assert.equal(teleports.length, 1, 'one active physical departure');
        x = 1000; await teleports[0].arrive();
        assert.deepEqual(acknowledgements, [1]);
        assert.deepEqual(paid, [100], 'walking to next gatekeeper pays no fare');
        assert.equal(moves.at(-1).to.locX, 1400);
        x = 1400; await Travel.requestMeeting(session, actor, meeting, 0);
        assert.deepEqual(paid, [100, 200]);
        // A restart loses the in-memory callback after the physical teleport.
        x = 2000; session.meetingTravel = undefined;
        await Travel.requestMeeting(session, actor, meeting, 0);
        assert.deepEqual(acknowledgements, [1, 2]);
        assert.deepEqual(paid, [100, 200], 'a delivered but unacknowledged hop never pays again');
        assert.equal(moves.at(-1).to.locX, 2000);
        meeting.routeA = JSON.stringify({ fee: 0, scroll: false, method: 'walk' });
        x = 0; session.meetingTravel = undefined;
        const departures = teleports.length;
        await Travel.requestMeeting(session, actor, meeting, 0);
        assert.equal(teleports.length, departures, 'explicitly agreed walking does not buy a teleport');
        assert.equal(moves.at(-1).to.locX, 2000);
        for (const method of ['soe_gatekeeper', 'meeting:99']) {
            meeting.routeA = JSON.stringify({ fee: 0, scroll: false, method });
            const walks = moves.length;
            await Travel.requestMeeting(session, actor, meeting, 0);
            assert.deepEqual(cancelled.at(-1), { id: 1, reason: 'route_unfunded' });
            assert.equal(published.at(-1), 2, 'the far side\'s worker learns the meeting ended (else it waits on it for good)');
            published.length = 0;
            assert.equal(moves.length, walks, 'an unfunded native/shared route never becomes a cross-town walk');
            assert.equal(teleports.length, departures);
        }
        nativeMode = true;
        const timers = [];
        global.setTimeout = callback => { timers.push(callback); return 0; };
        meeting.town = 'Floran Village';
        meeting.routeA = JSON.stringify({ fee: 300, scroll: true, method: 'soe_gatekeeper' });
        meeting.routeReserveA = 300;
        meeting.nextLegA = 1;
        await Travel.requestMeeting(session, actor, meeting, 0);
        assert.equal(casting, true, 'a clean bot begins the agreed cast');
        karma = 240;
        timers.shift()();
        assert.equal(casting, false, 'karma acquired during the cast stops departure');
        assert.equal(x, 0);
        assert.equal(teleports.length, departures);
        await Travel.requestMeeting(session, actor, meeting, 0);
        assert.deepEqual(cancelled.at(-1), { id: 1, reason: 'karma_blocks_route' });
        karma = 0;
        actor.clearDestId = () => {};
        actor.automation = { abortAll() {} };
        session.accountId = 'bot_meeting_test';
        session.dataSendToMeAndOthers = () => {};
        let completed = 0;
        const afterArrival = () => { assert.equal(x, 3000); assert.equal(session.pendingActorTeleport, undefined); completed++; };
        assert(NativeTeleport(session, actor, { locX: 3000, locY: 0, locZ: 0 }, { onArrival: afterArrival }));
        assert.equal(completed, 0);
        timers.shift()(); await Promise.resolve();
        assert.equal(completed, 1, 'native receipt delivery runs after physical position and teleport ownership clear');
        NativeTeleport(session, actor, { locX: 4000, locY: 0, locZ: 0 }, { onArrival: () => completed++ });
        actor.teleportSequence++;
        timers.shift()(); await Promise.resolve();
        assert.equal(completed, 1, 'superseded physical teleport acknowledges no arrival');
    } finally { global.invoke = originalInvoke; Routes.between = originalBetween; global.setTimeout = originalTimeout; }

    await verifySeatedRealMoveTo();
    console.log('Hot meeting route: native arrival acknowledgement, per-hop fare, gatekeeper walk, seated MoveTo/Posture recovery and lost callback recovery passed');
})().catch(error => { console.error(error); process.exitCode = 1; });

async function verifySeatedRealMoveTo() {
    const StateModel = invoke('GameServer/Model/State');
    const Attack = invoke('GameServer/Actor/Attack');
    const Generics = invoke(path.actor);
    const EffectStore = invoke('GameServer/Effects/EffectStore');
    const Meetings = invoke('GameServer/AfkTrade/TradeMeetingService');
    const World = invoke('GameServer/World/World');
    const Geodata = invoke('GameServer/Geodata/GeodataEngine');
    const originalWorldUser = World.user;
    const originalWorldNpc = World.npc;
    const originalGetHeight = Geodata.getHeight;
    const originalCanWalk = Geodata.canWalkStraight;
    const originalBetweenFn = Routes.between;
    const originalInvokeFn = global.invoke;
    const originalSetTimeoutFn = global.setTimeout;
    const originalClearTimeoutFn = global.clearTimeout;
    const startPoint = { locX: 43799, locY: -47727, locZ: -798 };
    const meetPoint = { locX: 44140, locY: -48039, locZ: -797 };
    const gatePoint = { locX: 44100, locY: -48000, locZ: -797 };
    const timers = new Map();
    let nextTimerId = 1;
    let presenceTransitions = 0;

    function makeRealActor(id, initialLoc, seated) {
        const loc = { ...initialLoc };
        const state = new StateModel();
        state.setSeated(seated);
        const attack = new Attack();
        const broadcasts = [];
        const session = {
            accountId: `bot_headless_${id}`,
            plan: 'hunting',
            dataSendToMe() {},
            dataSendToMeAndOthers(packet) { broadcasts.push(packet); },
            tradeMeetingPresence: {
                id: 2245,
                actorId: id,
                locX: meetPoint.locX,
                locY: meetPoint.locY,
                locZ: meetPoint.locZ,
                present: false,
                atWaypoint: null
            }
        };
        const realActor = {
            session,
            state,
            attack,
            automation: { abortAll() {} },
            backpack: { fetchItemFromSelfId: () => null },
            clearDestId() {},
            fetchId: () => id,
            fetchName: () => `headless-char-${id}`,
            fetchHp: () => 100,
            fetchKarma: () => 0,
            fetchIsOnline: () => true,
            fetchLocX: () => loc.locX,
            fetchLocY: () => loc.locY,
            fetchLocZ: () => loc.locZ,
            setLocXYZ(coords) {
                loc.locX = coords.locX;
                loc.locY = coords.locY;
                loc.locZ = coords.locZ;
                const prevPresent = session.tradeMeetingPresence.present;
                const prevWaypoint = session.tradeMeetingPresence.atWaypoint;
                Meetings.presenceChanged(session);
                if (session.tradeMeetingPresence.present !== prevPresent
                    || session.tradeMeetingPresence.atWaypoint !== prevWaypoint) {
                    presenceTransitions++;
                }
            },
            isDead: () => state.fetchDead(),
            isBlocked: () => state.isBlocked(),
            moveTo(coords) { return Generics.moveTo(session, realActor, coords); }
        };
        session.actor = realActor;
        return { session, actor: realActor, loc, state, attack, broadcasts };
    }

    function flushTimers() {
        const pending = [...timers.entries()];
        timers.clear();
        for (const [, entry] of pending) entry.fn();
    }

    function runNextTimer(predicate) {
        for (const [id, entry] of timers.entries()) {
            if (!predicate || predicate(entry)) {
                timers.delete(id);
                entry.fn();
                return entry;
            }
        }
        return null;
    }

    World.user = { sessions: [] };
    World.npc = {
        spawns: [{
            fetchSelfId: () => 7134,
            fetchLocX: () => gatePoint.locX,
            fetchLocY: () => gatePoint.locY,
            fetchLocZ: () => gatePoint.locZ
        }]
    };
    Geodata.getHeight = (_x, _y, z) => z;
    Geodata.canWalkStraight = () => true;
    global.setTimeout = (fn, delay = 0) => {
        const id = nextTimerId++;
        timers.set(id, { fn, delay });
        return id;
    };
    global.clearTimeout = (id) => { timers.delete(id); };

    try {
        // 1. Positive control: standing actor walks immediately through real MoveTo and fires presenceChanged.
        const standing = makeRealActor(2000101, startPoint, false);
        const directMeeting = {
            id: 2245,
            state: 'accepted',
            town: 'Rune',
            locX: meetPoint.locX,
            locY: meetPoint.locY,
            locZ: meetPoint.locZ,
            routeA: JSON.stringify({ method: 'walk', scroll: false, fee: 0 }),
            routeReserveA: 0,
            nextLegA: 3,
            legA: null
        };
        presenceTransitions = 0;
        await Travel.requestMeeting(standing.session, standing.actor, directMeeting, 0);
        assert.equal(Math.hypot(standing.loc.locX - meetPoint.locX, standing.loc.locY - meetPoint.locY), 0,
            'positive control: standing actor reaches meeting point immediately');
        assert.equal(standing.session.lastPathfinding?.routeUsable, true);
        assert.equal(standing.session.tradeMeetingPresence.present, true);
        assert.equal(presenceTransitions, 1);

        // 2. Regression: seated actor stands up via real Posture, queues move behind stand-up animation,
        //    and reaches meeting point once Posture.settle dequeues the move into real MoveTo.
        const seated = makeRealActor(2000102, startPoint, true);
        presenceTransitions = 0;
        await Travel.requestMeeting(seated.session, seated.actor, directMeeting, 0);
        assert.equal(seated.state.fetchSeated(), false, 'requestMeeting stands up seated actor');
        assert.equal(seated.state.fetchAnimated(), true, 'Posture starts stand-up animation');
        assert.equal(seated.attack.queue.name, 'move', 'real MoveTo queues the meeting walk behind stand-up');
        assert.equal(seated.broadcasts.length, 1, 'sitAndStand packet is broadcast');
        assert.equal(timers.size, 1, 'Posture schedules stand-up settle timer');
        assert.equal(seated.session.tradeMeetingPresence.present, false, 'actor waits for stand-up before moving');
        flushTimers();
        assert.equal(seated.state.fetchAnimated(), false, 'Posture settle clears stand-up animation');
        assert.equal(seated.attack.queue.name, undefined, 'queued move is dequeued on settle');
        assert.equal(Math.hypot(seated.loc.locX - meetPoint.locX, seated.loc.locY - meetPoint.locY), 0,
            'seated actor reaches meeting point after stand-up settles');
        assert.equal(seated.session.lastPathfinding?.routeUsable, true);
        assert.equal(seated.session.tradeMeetingPresence.present, true);
        assert.equal(presenceTransitions, 1, 'native presenceChanged transitions present on arrival');

        // 3. Regression: seated actor walking to a gatekeeper (>200u) stands up and arrives at waypoint.
        const gkActor = makeRealActor(2000103, startPoint, true);
        const gkMeeting = {
            ...directMeeting,
            id: 2246,
            routeA: JSON.stringify({ method: 'soe_gatekeeper', scroll: false, fee: 500 }),
            routeReserveA: 500,
            nextLegA: 2
        };
        gkActor.session.tradeMeetingPresence.id = 2246;
        const gkDb = { fetchTradeMeeting: async () => ({ ...gkMeeting }) };
        global.invoke = name => (name === 'Database' ? gkDb : originalInvokeFn(name));
        Routes.between = () => ({
            start: { locX: gatePoint.locX, locY: gatePoint.locY, locZ: gatePoint.locZ },
            route: { fee: 500, steps: [{ npcId: 7134, locX: 83400, locY: 148600, locZ: -3400, fee: 500 }] }
        });
        presenceTransitions = 0;
        await Travel.requestMeeting(gkActor.session, gkActor.actor, gkMeeting, 0);
        assert.equal(gkActor.state.fetchSeated(), false, 'gatekeeper approach stands up seated actor');
        assert.equal(gkActor.attack.queue.name, 'move', 'gatekeeper walk queues behind stand-up');
        assert.equal(gkActor.session.tradeMeetingPresence.atWaypoint, false);
        flushTimers();
        assert.equal(Math.hypot(gkActor.loc.locX - gatePoint.locX, gkActor.loc.locY - gatePoint.locY), 0,
            'seated actor reaches gatekeeper waypoint after stand-up settles');
        assert.equal(gkActor.session.tradeMeetingPresence.atWaypoint, true);
        assert.equal(presenceTransitions, 1);

        // 4. Regression: BotTownTravel.request walking fallback also stands up seated actors before real MoveTo.
        global.invoke = originalInvokeFn;
        const walker = makeRealActor(2000104, startPoint, true);
        const walkResult = Travel.request(walker.session, walker.actor, {
            getClosestTown: () => ({ name: 'Rune', x: meetPoint.locX, y: meetPoint.locY, z: meetPoint.locZ })
        }, 'Restocking.', { announce: false });
        assert.equal(walkResult, 'walk');
        assert.equal(walker.state.fetchSeated(), false, 'BotTownTravel.request stands up seated walker');
        assert.equal(walker.attack.queue.name, 'move');
        flushTimers();
        assert.equal(Math.hypot(walker.loc.locX - meetPoint.locX, walker.loc.locY - meetPoint.locY), 0,
            'seated town walker reaches destination after stand-up settles');
        assert.equal(walker.session.lastPathfinding?.routeUsable, true);

        // 5. Negative controls for standUp guard: sleeping/disabled, fakeDeath, dead, or missing broadcast helper.
        const sleeping = makeRealActor(2000105, startPoint, true);
        EffectStore.apply(sleeping.actor, { id: 1069, key: 'sleep', type: 'debuff', category: 'sleep', durationMs: 10000 });
        await Travel.requestMeeting(sleeping.session, sleeping.actor, directMeeting, 0);
        assert.equal(sleeping.state.fetchSeated(), true, 'sleeping actor must not stand up');
        assert.equal(sleeping.broadcasts.length, 0);
        assert.equal(Math.hypot(sleeping.loc.locX - startPoint.locX, sleeping.loc.locY - startPoint.locY), 0);

        const deadActor = makeRealActor(2000110, startPoint, true);
        deadActor.state.setDead(true);
        Travel.request(deadActor.session, deadActor.actor, {
            getClosestTown: () => ({ name: 'Rune', x: meetPoint.locX, y: meetPoint.locY, z: meetPoint.locZ })
        }, 'Restocking.', { announce: false });
        assert.equal(deadActor.state.fetchSeated(), true, 'dead actor must not stand up');
        assert.equal(deadActor.broadcasts.length, 0);

        const faking = makeRealActor(2000106, startPoint, true);
        faking.actor.fakeDeath = true;
        await Travel.requestMeeting(faking.session, faking.actor, directMeeting, 0);
        assert.equal(faking.state.fetchSeated(), true, 'fake-death actor must not stand up');
        assert.equal(faking.broadcasts.length, 0);

        const noBroadcast = makeRealActor(2000107, startPoint, true);
        delete noBroadcast.session.dataSendToMeAndOthers;
        await Travel.requestMeeting(noBroadcast.session, noBroadcast.actor, directMeeting, 0);
        assert.equal(noBroadcast.state.fetchSeated(), true, 'missing broadcast helper returns cleanly without throwing');

        // 6. Seated beginEscape (SoE): stands up before casting SoE, posture settles while casting, then SoE arrives and walks.
        const soeActor = makeRealActor(2000108, { locX: 10000, locY: 10000, locZ: -1000 }, true);
        const soeMeeting = {
            ...directMeeting,
            id: 2247,
            routeA: JSON.stringify({ method: 'soe_gatekeeper', scroll: true, fee: 0 }),
            routeReserveA: 0,
            nextLegA: 1,
            legA: null
        };
        soeActor.session.tradeMeetingPresence.id = 2247;
        const soeDb = {
            fetchTradeMeeting: async () => ({ ...soeMeeting }),
            fetchItems: async () => [],
            payTradeMeetingLeg: async (_id, _side, sequence, legId, fee, scroll) => {
                soeMeeting.legA = JSON.stringify({ sequence, legId, fee, scroll });
                soeMeeting.nextLegA++;
                return {};
            },
            acknowledgeTradeMeetingLeg: async () => { soeMeeting.legA = null; }
        };
        global.invoke = name => {
            if (name === 'Database') return soeDb;
            if (name === 'GameServer/AfkTrade/AfkTradeService') return { syncOnlineInventory: async () => {} };
            if (name === 'GameServer/Pets/PetTravel') return { begin: () => [], finish() {} };
            if (name === 'GameServer/Bot/AI/BotEventJournal') return { record() {} };
            if (name === path.actor) {
                return {
                    ...Generics,
                    updatePosition: (_session, actorRef, point) => { actorRef.setLocXYZ(point); }
                };
            }
            return originalInvokeFn(name);
        };
        Routes.between = () => ({
            start: { name: 'Rune', locX: startPoint.locX, locY: startPoint.locY, locZ: startPoint.locZ },
            route: { fee: 0, steps: [] }
        });
        presenceTransitions = 0;
        await Travel.requestMeeting(soeActor.session, soeActor.actor, soeMeeting, 0);
        assert.equal(soeActor.state.fetchSeated(), false, 'seated beginEscape stands actor up before SoE');
        assert.equal(soeActor.state.fetchAnimated(), true, 'stand-up animation starts alongside SoE cast');
        assert.equal(soeActor.state.fetchCasts(), true, 'SoE cast begins');
        assert(runNextTimer(entry => entry.delay === 2500), 'stand-up settle timer fires during SoE cast');
        assert.equal(soeActor.state.fetchAnimated(), false, 'stand-up finishes while SoE continues');
        assert.equal(soeActor.state.fetchCasts(), true, 'SoE cast remains active');
        assert(runNextTimer(entry => entry.delay === Travel.SOE_CAST_MS), 'SoE cast completes and starts TeleportTo');
        assert(runNextTimer(entry => entry.delay === 1000), 'TeleportTo arrives at Rune');
        await new Promise(resolve => setImmediate(resolve));
        await new Promise(resolve => setImmediate(resolve));
        assert.equal(Math.hypot(soeActor.loc.locX - meetPoint.locX, soeActor.loc.locY - meetPoint.locY), 0,
            'after SoE teleport, standing actor walks straight to meeting point');
        assert.equal(soeActor.session.tradeMeetingPresence.present, true);
        assert.equal(presenceTransitions, 1);

        // 7. Seated gatekeeper TeleportTo: actor starts seated at gatekeeper (<=200u), stands up,
        //    TeleportTo lands at 1000ms while stand-up animation is still playing, final walk queues
        //    and executes when Posture.settle fires at 2500ms.
        const gkTpActor = makeRealActor(2000109, gatePoint, true);
        const gkTpMeeting = {
            ...directMeeting,
            id: 2248,
            routeA: JSON.stringify({ method: 'soe_gatekeeper', scroll: false, fee: 500 }),
            routeReserveA: 500,
            nextLegA: 2,
            legA: null
        };
        gkTpActor.session.tradeMeetingPresence.id = 2248;
        const gkTpDb = {
            fetchTradeMeeting: async () => ({ ...gkTpMeeting }),
            fetchItems: async () => [],
            payTradeMeetingLeg: async (_id, _side, sequence, legId, fee, scroll) => {
                gkTpMeeting.routeReserveA -= fee;
                gkTpMeeting.legA = JSON.stringify({ sequence, legId, fee, scroll });
                gkTpMeeting.nextLegA++;
                return {};
            },
            acknowledgeTradeMeetingLeg: async () => { gkTpMeeting.legA = null; }
        };
        global.invoke = name => {
            if (name === 'Database') return gkTpDb;
            if (name === 'GameServer/AfkTrade/AfkTradeService') return { syncOnlineInventory: async () => {} };
            if (name === 'GameServer/Pets/PetTravel') return { begin: () => [], finish() {} };
            if (name === path.actor) {
                return {
                    ...Generics,
                    updatePosition: (_session, actorRef, point) => { actorRef.setLocXYZ(point); }
                };
            }
            return originalInvokeFn(name);
        };
        Routes.between = pos => (pos.locX === startPoint.locX
            ? { start: startPoint, route: { fee: 0, steps: [] } }
            : {
                start: gatePoint,
                route: { fee: 500, steps: [{ npcId: 7134, locX: startPoint.locX, locY: startPoint.locY, locZ: startPoint.locZ, fee: 500 }] }
            });
        presenceTransitions = 0;
        await Travel.requestMeeting(gkTpActor.session, gkTpActor.actor, gkTpMeeting, 0);
        assert.equal(gkTpActor.state.fetchSeated(), false, 'gatekeeper teleport stands up seated actor');
        assert.equal(gkTpActor.state.fetchAnimated(), true, 'stand-up animation is still running during 1s teleport');
        assert(runNextTimer(entry => entry.delay === 1000), 'TeleportTo lands at 1000ms before 2500ms Posture.settle');
        await new Promise(resolve => setImmediate(resolve));
        await new Promise(resolve => setImmediate(resolve));
        assert.equal(gkTpActor.loc.locX, startPoint.locX, 'actor landed at teleport destination');
        assert.equal(gkTpActor.state.fetchAnimated(), true, 'still finishing stand-up animation');
        assert.equal(gkTpActor.attack.queue.name, 'move', 'post-teleport final walk queues behind remaining stand-up');
        assert(runNextTimer(entry => entry.delay === 2500), 'Posture.settle fires at 2500ms and dequeues final walk');
        assert.equal(gkTpActor.state.fetchAnimated(), false);
        assert.equal(Math.hypot(gkTpActor.loc.locX - meetPoint.locX, gkTpActor.loc.locY - meetPoint.locY), 0,
            'dequeued post-teleport walk reaches meeting point');
        assert.equal(gkTpActor.session.tradeMeetingPresence.present, true);
        assert.equal(presenceTransitions, 1);
    } finally {
        flushTimers();
        global.setTimeout = originalSetTimeoutFn;
        global.clearTimeout = originalClearTimeoutFn;
        global.invoke = originalInvokeFn;
        Routes.between = originalBetweenFn;
        Geodata.getHeight = originalGetHeight;
        Geodata.canWalkStraight = originalCanWalk;
        World.user = originalWorldUser;
        World.npc = originalWorldNpc;
    }
}
