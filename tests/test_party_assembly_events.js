process.env.BOT_DEVELOPER_DIAGNOSTICS = 'true'; // This fixture inspects optional developer metrics.
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs'), os = require('node:os'), path = require('node:path');
const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'party-assembly-events-'));
const previousConfig = process.env.L2NODE_CONFIG_FILE;
process.env.L2NODE_CONFIG_FILE = path.join(directory, 'config.ini');
// These synchronous formation assertions require an idle writer. A timer-driven
// checkpoint legitimately defers an online player's pass on slower machines.
fs.writeFileSync(process.env.L2NODE_CONFIG_FILE, `[Database]\ncheckpointIntervalMs=600000\npath=${directory}/world.sqlite\nhistoryPath=${directory}/history.sqlite\n`);
require('../src/Global');
const DB = invoke('Database'), Life = invoke('GameServer/Bot/Population/BotLifeState');
const Parties = invoke('GameServer/Bot/Population/BackgroundPartyState');
const Population = invoke('GameServer/Bot/Population/PopulationService');
const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const Workshop = invoke('GameServer/Bot/Economy/CraftWorkshopService');
const Cache = require('../src/GameServer/Bot/Population/LifeStateCache');
const Jobs = invoke('GameServer/Bot/Population/BackgroundJobRegistry');
const { PartyAssemblyEvents, SAFETY_INTERVAL_MS } = require('../src/GameServer/Bot/Population/PartyAssemblyEvents');
const errors = [], disposers = [];
const flush = async () => { for (let turn = 0; turn < 4; turn++) await new Promise(resolve => setImmediate(resolve)); };
let sequence = 0;
async function seed(stats = {}) {
    const username = `bot_assembly_${++sequence}`;
    await DB.createAccount(username, 'fixture');
    const id = Number((await DB.createCharacter(username, { name: `Assembly${sequence}`, classId: 0,
        race: 0, sex: 0, face: 0, hair: 0, hairColor: 0, maxHp: 100, maxMp: 100,
        locX: 0, locY: 0, locZ: 0 })).insertId);
    await DB.execute(['UPDATE characters SET level=10,hp=100,mp=100 WHERE id=?', [id]]);
    return Life.upsertState({ characterId: id, name: `Assembly${sequence}`, accountName: username,
        phase: 'cold', activity: 'party_wait', level: 10, spotId: 'event-fixture',
        loc: { locX: 0, locY: 0, locZ: 0 }, inventory: {}, adena: 0,
        vitals: { hp: 100, maxHp: 100, mp: 100, maxMp: 100 }, timing: {},
        // Each bot holds its earning answer (forming skips a candidate with none).
        stats: { classId: 0, earning: { spotId: 'event-fixture', shots: true, income: 0, earning: 0, error: 0, at: 0 }, ...stats } }, 'assembly_fixture');
}
function registry(clock) {
    const result = Jobs.create({ now: () => clock.now, setInterval: () => ({ unref() {} }), clearInterval() {},
        onError: (kind, error) => errors.push(error) });
    result.start(clock.now); disposers.push(() => result.stop()); return result;
}
async function main() {
    DB.init(); invoke('GameServer/DataCache').init(); await Life.init(); await Parties.init();
    if (!process.argv.includes('--events-only')) {
    const packets = [];
    const unsubscribe = Life.subscribePublications(packet => packets.push(packet), { replay: true });
    const request = { status: 'open', priority: 'required', reason: 'shared_target', requestedAt: Date.now(),
        spotId: 'event-fixture', objectiveKey: 'event-fixture:1869', itemId: 1869, npcId: 20003 };
    const a = await seed({ partyRequest: request }), b = await seed({ partyRequest: request });
    await flush();
    assert(packets.some(packet => packet.state === a));
    assert(packets.some(packet => packet.state === b));
    const refreshed = await Life.upsertState({ ...a, loc: { locX: 1, locY: 0, locZ: 0 } }, 'assembly_move');
    assert(packets.some(packet => packet.state === refreshed && packet.previousState === a));
    unsubscribe();
    console.log('PASS actual Life publication/replay carries current original state and previous reference');

    // The production consumer invokes the unchanged native membership commit.
    // Only foreground/lag pressure is supplied: no server/Worker is started. A player
    // is online, as in real play: forming runs the one path it runs with none.
    const savedProfile = Population.playerActivityProfile;
    Population.playerActivityProfile = () => ({ protected: true, realPlayers: 1 });
    Population.started = true;
    const originalMin = Config.partyMinSize, originalMax = Config.partyMaxSize;
    Config.partyMinSize = 2; Config.partyMaxSize = 2;
    // Cold members' party goals come from the cold worker (absent here); answer
    // as the worker does so formation runs its real path to the commit.
    const Coordinator = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
    const GoalPolicy = require('../src/GameServer/Bot/Population/PartyGoalPolicy');
    const GoalCalculation = require('../src/GameServer/Bot/Population/PartyGoalCalculation');
    const originalPartyGoals = Coordinator.requestPartyGoals;
    // A ready worker with no commit queue (the player-online pass waits out a busy one).
    const originalSnapshot = Coordinator.snapshot;
    Coordinator.snapshot = () => ({ ready: true, snapshotsLoaded: true, queue: { depth: 0 } });
    // This event fixture has no world/spot atlas. Supply a reachable party
    // goal with no solo route; the economic policy has its own native tests.
    const Income = require('../src/GameServer/Bot/Population/PartyProgressComparison');
    const originalIncome = Income.compare;
    Income.compare = (_state, _peers, options) => ({ ...Income.evaluate({ solo: null, party: { income: 1000 }, cash: 5000 }),
        at: options.prepared.timestamp, soloSource: null, partySource: null });
    disposers.push(() => { Income.compare = originalIncome; });
    Coordinator.requestPartyGoals = async (party, selected) => ({ ok: true,
        sources: GoalCalculation.sources(selected), joint: party.stats.forming
        ? GoalPolicy.formingVerdict(selected, party.stats.forming.requested) : GoalPolicy.joint(party, selected) });
    const clock = { now: Date.now() }, jobs = registry(clock);
    const driver = new PartyAssemblyEvents({ registry: jobs, life: Life, parties: Parties,
        classify: state => Population.partyAssemblyInput(state),
        run: (rows, timestamp, help) => Population.runPartyAssemblyEvent(rows, timestamp, help),
        onError: error => errors.push(error) });
    disposers.push(() => driver.stop()); driver.start(); await flush();
    jobs.tick(clock.now); await flush();
    for (let turns = 0; driver.running && turns < 500; turns++) await flush();
    const joinedA = Life.cachedState(a.characterId), joinedB = Life.cachedState(b.characterId);
    assert(joinedA.party.partyId, 'event-driven native formation creates a real party');
    assert.equal(joinedA.party.partyId, joinedB.party.partyId);
    const [nativeParty] = await DB.execute(['SELECT * FROM bot_background_parties WHERE partyId=?', [joinedA.party.partyId]]);
    assert.deepEqual(JSON.parse(nativeParty.memberIdsJson).sort((x, y) => x - y), [a.characterId, b.characterId]);
    driver.stop();
    Config.partyMaxSize = 3;
    const material = { ...request, reason: 'craft_material', materialParty: true, strategy: 'craft',
        objectiveKey: 'craft-material:event-fixture', itemId: 4097, amount: 12, requiredTotal: 12, targetId: 5726 };
    const owners = [await seed({ classId: 8, role: 'dps', equipmentPlan: { target: { selfId: 5726 } }, partyRequest: material }),
        await seed({ classId: 8, role: 'dps', equipmentPlan: { target: { selfId: 5730 } },
            partyRequest: { ...material, itemId: 4098, npcId: 20004, targetId: 5730 } })];
    const support = await seed({ classId: 16, role: 'healer', persona: { traits: { sociability: 0 } } });
    const materialStates = [];
    for (const [index, member] of [...owners, support].entries()) {
        await DB.execute(['UPDATE characters SET level=65 WHERE id=?', [member.characterId]]);
        materialStates.push(await Life.upsertState({ ...member, level: 65, clanId: index + 1,
            activity: member === support ? 'hunting' : 'party_wait',
            spotId: member === support ? 'remote-support-camp' : 'event-fixture' }, 'material_assembly_fixture'));
    }
    const made = await Population.formBackgroundParties(materialStates);
    assert.equal(made.length, 1);
    const materialParty = made[0];
    assert.deepEqual(new Set(materialParty.memberIds), new Set(materialStates.map(member => member.characterId)),
        'native formation commits different material owners and a remote support to one mixed party');
    assert.equal(materialParty.stats.agreement.mode, 'need');
    assert.deepEqual(materialParty.stats.agreement.materialNeeds.map(goal => goal.itemId).sort(), [4097, 4098]);
    const [storedMaterial] = await DB.execute(['SELECT * FROM bot_background_parties WHERE partyId=?', [materialParty.partyId]]);
    assert.deepEqual(JSON.parse(storedMaterial.statsJson).agreement.materialNeeds.map(goal => goal.quota), [12, 12]);
    for (const member of materialStates) assert.equal(Life.cachedState(member.characterId).party.partyId, materialParty.partyId);
    console.log('PASS native material membership commit with two needs, different clans and a remote support');
    const Profiles = invoke('GameServer/Bot/Population/SpotProfiles');
    const savedCache = Profiles.cache;
    const limited = [];
    for (const stats of [
        { classId: 8, role: 'dps', equipmentPlan: { target: { selfId: 5726 } }, partyRequest: material },
        { classId: 8, role: 'dps', equipmentPlan: { target: { selfId: 5726 } }, partyRequest: material },
        { classId: 16, role: 'healer' }
    ]) {
        const member = await seed(stats);
        limited.push(await Life.upsertState({ ...member, level: 65,
            activity: 'hunting', spotId: 'event-fixture' }, 'limited_material_fixture'));
    }
    Profiles.cache = [{ id: 'event-fixture', capacity: 2, center: { locX: 0, locY: 0, locZ: 0 } }];
    try {
        const fitted = await Population.formBackgroundParties(limited);
        assert.equal(fitted.length, 1);
        // Room is checked at arrival (ARCH-08-a), not at formation: a spot of
        // capacity 2 does not cut the chosen support from the roster.
        assert.deepEqual(new Set(fitted[0].memberIds), new Set(limited.map(member => member.characterId)),
            'formation keeps every chosen member; the spot room is not a formation gate');
        assert(Life.cachedState(limited[2].characterId).party?.partyId);
    } finally { Profiles.cache = savedCache; }
    // Forming's no closes the refused roster's requests (their next build reopens them, a
    // move of its group); a closed request asks no retry.
    {
        // A busy worker gives no verdict: no request closes (the roster is asked again on its members' rows).
        Coordinator.requestPartyGoals = async () => ({ ok: false, reason: 'party_goal_busy' });
        Config.partyMaxSize = 2;
        const busyAsk = { ...request, objectiveKey: 'event-fixture:busy', requestedAt: Date.now() };
        const busyPair = [await seed({ partyRequest: busyAsk }), await seed({ partyRequest: busyAsk })];
        assert.deepEqual(await Population.formBackgroundParties(busyPair), []);
        assert(busyPair.every(state => Life.cachedState(state.characterId).stats.partyRequest.status === 'open'),
            'a busy worker closes no request');
        let asks = 0;
        Coordinator.requestPartyGoals = async (party, selected) => { asks++; return { ok: true,
            sources: GoalCalculation.sources(selected), joint: GoalPolicy.formingVerdict(selected, party.stats.forming.requested) }; };
        Income.compare = (_state, _peers, options) => ({ ...Income.evaluate({ solo: { income: 5000 }, party: { income: 10 }, cash: 5000 }),
            at: options.prepared.timestamp, soloSource: null, partySource: null });
        Config.partyMaxSize = 2;
        const refused = { ...request, objectiveKey: 'event-fixture:refused', requestedAt: Date.now() };
        const pair = [await seed({ partyRequest: refused }), await seed({ partyRequest: refused })];
        assert.deepEqual(await Population.formBackgroundParties(pair), []);
        assert.equal(asks, 1);
        assert(pair.every(state => Life.cachedState(state.characterId).stats.partyRequest.status === 'closed'
            && Life.cachedState(state.characterId).stats.partyRequest.lastReason === 'forming_refused'), 'forming\'s no closes both requests');
        const answer = await Population.runPartyAssemblyEvent(pair.map(state => Life.cachedState(state.characterId)), Date.now());
        assert.equal(asks, 1, 'a closed roster is not judged again on a move');
        assert(!answer.deferred, 'a refused roster asks no retry');
        // Their next builds reopen the requests.
        const fresh = [];
        for (const state of pair) {
            const current = Life.cachedState(state.characterId);
            fresh.push(await Life.upsertState({ ...current, stats: { ...current.stats,
                partyRequest: { ...current.stats.partyRequest, status: 'open' } } }, 'reopened_fixture'));
        }
        await Population.formBackgroundParties(fresh, { moved: new Set([999999]) });
        assert.equal(asks, 1, 'a roster none of whose members moved is not judged again');
        await Population.formBackgroundParties(fresh, { moved: new Set([Number(pair[0].characterId)]) });
        assert.equal(asks, 2, 'a roster with a moved member is judged');
        const closed = await Life.upsertState({ ...pair[1], stats: { ...pair[1].stats, partyRequest: { ...refused,
            status: 'closed', lastReason: 'party_assembly_timeout' } } }, 'closed_member_fixture');
        assert(!(await Population.runPartyAssemblyEvent([closed], Date.now())).deferred,
            'a closed request asks no retry: its next build wakes the group');
        Income.compare = (_state, _peers, options) => ({ ...Income.evaluate({ solo: null, party: { income: 1000 }, cash: 5000 }),
            at: options.prepared.timestamp, soloSource: null, partySource: null });
    }
    console.log('PASS forming\'s no closes a refused roster\'s requests; a closed request asks no retry');
    // An LFP is heard across its region and level band (C4 trade chat): a healer with no
    // solo ground asking at one spot meets a damage dealer asking at another, a player online.
    {
        const Profiles = invoke('GameServer/Bot/Population/SpotProfiles'), savedCache = Profiles.cache;
        Profiles.cache = [{ id: 'lfp-a', center: { locX: 10, locY: 0, locZ: 0 } }, { id: 'lfp-b', center: { locX: 9000, locY: 0, locZ: 0 } }];
        Coordinator.requestPartyGoals = async (party, selected) => ({ ok: true,
            sources: GoalCalculation.sources(selected), joint: party.stats.forming
            ? GoalPolicy.formingVerdict(selected, party.stats.forming.requested) : GoalPolicy.joint(party, selected) });
        try {
            const ask = (reason, spotId) => ({ status: 'open', priority: 'preferred', reason, spotId,
                objectiveKey: `spot:${spotId}`, requestedAt: Date.now() });
            const healer = await seed({ classId: 15, role: 'healer', partyRequest: ask('no_solo_ground', 'lfp-a') });
            const dealer = await seed({ partyRequest: ask('party_progress', 'lfp-b') });
            const lfp = [await Life.upsertState({ ...healer, spotId: 'lfp-a', activity: 'hunting' }, 'lfp_fixture'),
                await Life.upsertState({ ...dealer, spotId: 'lfp-b', activity: 'hunting' }, 'lfp_fixture')];
            const met = await Population.formBackgroundParties(lfp);
            assert.equal(met.length, 1, 'the two askers of one region and band form a party');
            assert.deepEqual(new Set(met[0].memberIds), new Set(lfp.map(state => state.characterId)));
        } finally { Profiles.cache = savedCache; }
    }
    console.log('PASS a player online: a healer\'s LFP meets a damage dealer asking at another spot');
    Population.started = false; Population.playerActivityProfile = savedProfile;
    Coordinator.requestPartyGoals = originalPartyGoals; Coordinator.snapshot = originalSnapshot;
    Income.compare = originalIncome;
    Config.partyMinSize = originalMin; Config.partyMaxSize = originalMax;
    console.log('PASS addressed publication group performs real native membership commit without formation timers');
    }

    // Member reads follow declared ids in the newest cache, with no query or publication.
    const cacheParties = [];
    for (let index = 0; index < 5; index++) {
        const partyId = `cache-party-${index}`, members = [await seed(), await seed()];
        for (const member of members) await Life.upsertState({ ...member, level: 11,
            activity: 'grouped', party: { partyId, leaderId: members[0].characterId } }, 'cache_party_fixture');
        cacheParties.push({ partyId, leaderId: members[0].characterId, memberIds: members.map(member => member.characterId),
            status: 'active', spotId: 'event-fixture', stats: {} });
    }
    const freshId = cacheParties[0].memberIds[0];
    await DB.execute(['UPDATE bot_life_state SET level=1 WHERE characterId=?', [freshId]]);
    const originalExecute = DB.execute, originalActive = Parties.active;
    let memberQueries = 0, publications = 0;
    const unpublish = Life.subscribePublications(() => publications++);
    DB.execute = function(statement) { if (/SELECT[\s\S]*bot_life_state/i.test(statement[0])) memberQueries++; return originalExecute.apply(this, arguments); };
    Parties.active = () => cacheParties;
    try {
        const readStarted = performance.now();
        for (let read = 0; read < 1000; read++) Life.cachedStatesForParties(cacheParties);
        const memberReadMs = (performance.now() - readStarted) / 10000;
        assert(memberReadMs <= 0.05, `cached member read ${memberReadMs}ms`);
        console.log(`CACHE_READ_MS_PER_MEMBER ${memberReadMs.toFixed(6)}`);
        const grouped = Life.cachedStatesForParties(cacheParties);
        assert.equal(grouped.size, 5); assert.equal(grouped.get('cache-party-0')[0].level, 11);
        await Population.recruitBackgroundMembers([]);
        assert.equal(memberQueries, 0, 'five-party recruitment reads no member DB rows');
        assert.equal(publications, 0, 'member reads publish nothing');
        assert.equal(Life.cachedState(freshId).level, 11, 'a stale DB row cannot overwrite the newer cache');
        // A party is due for its member plans only when its roster, its
        // objective or its pending recruits change, never on its own plan write.
        const due = Population.partyRequirementRefreshDue, base = cacheParties[0], id = base.partyId;
        due.clear();
        Population.markPartyRequirementsDue({ ...base, stats: { acquisitionGoal: { status: 'active' } } }, base);
        assert.equal(due.size, 0, 'the apply\'s own goal write marks nothing');
        Population.markPartyRequirementsDue({ ...base, memberIds: [...base.memberIds, 999] }, base);
        assert(due.has(id), 'a new member marks the party due');
        due.clear();
        Population.markPartyRequirementsDue({ ...base, stats: { objective: { objectiveKey: 'spot:B' } } }, base);
        assert(due.has(id), 'a new objective marks the party due');
        Population.markPartyRequirementsDue({ ...base, status: 'dissolved' }, base);
        assert.equal(due.size, 0, 'a dissolved party drops its mark');
    } finally { DB.execute = originalExecute; Parties.active = originalActive; unpublish(); Population.partyRequirementRefreshDue?.clear(); }
    console.log('PASS five-party cache reads, no publications, cache authority and addressed refresh marks');

    // The re-plan's own party write (its new objective, on the leader's party row) publishes
    // through the same subscription as any change; the apply that follows clears the mark
    // after its last write, so a re-plan never triggers the next one.
    {
        const owner = await seed(), other = await seed(), partyId = 'apply-own-write';
        for (const member of [owner, other]) await Life.upsertState({ ...member, activity: 'grouped',
            party: { partyId, leaderId: owner.characterId } }, 'apply_fixture');
        const row = { partyId, leaderId: owner.characterId, memberIds: [owner.characterId, other.characterId],
            status: 'active', spotId: 'event-fixture', stats: { objective: { objectiveKey: 'spot:old' } } };
        await Parties.createOrUpdate(row);
        const unsubscribe = Parties.subscribeChanges((party, previous) => Population.markPartyRequirementsDue(party, previous));
        try {
            Population.partyRequirementRefreshDue.clear();
            await Parties.createOrUpdate({ ...Parties.find(partyId), stats: { objective: null } });
            assert.equal(Population.partyRequirementRefreshDue.has(partyId), true, 'the leader\'s row with the new objective marks');
            await Population.applyWorkerPartyRequirements(Parties.find(partyId), { requirementRefreshedAt: true });
            assert.equal(Population.partyRequirementRefreshDue.has(partyId), false, 'the re-plan\'s own writes leave no mark');
        } finally { unsubscribe(); Population.partyRequirementRefreshDue.clear(); }
    }
    console.log('PASS the re-plan apply marks nothing by its own writes');

    const stampCache = new Cache(), stampTick = { now: Date.now() }, stampRegistry = registry(stampTick);
    let stampPartyListener;
    const stampLife = { cachedState: id => stampCache.get(id), subscribePublications: (...args) => stampCache.subscribePublications(...args) };
    const stampService = new PartyAssemblyEvents({ registry: stampRegistry, life: stampLife,
        parties: { subscribeChanges(fn) { stampPartyListener = fn; return () => {}; } },
        classify: state => Population.partyAssemblyInput(state, stampTick.now), run: () => {}, now: () => stampTick.now });
    for (const [id, spotId] of [[4001, 'A'], [4002, 'B']]) stampCache.set(id, { characterId: id, phase: 'cold',
        level: 30, activity: 'hunting', spotId, inventory: {}, adena: 0, stats: { classId: 0 } });
    stampService.start(); disposers.push(() => stampService.stop()); await flush(); stampService.dirty.clear();
    const startEvents = stampService.metrics.events;
    for (let loot = 0; loot < 100; loot++) {
        const before = stampCache.get(4001);
        stampCache.set(4001, { ...before, adena: before.adena + 900, inventory: { 1869: { amount: loot + 1 } } });
    }
    await flush();
    assert.equal(stampService.metrics.events, startEvents); assert.equal(stampService.dirty.size, 0, '100 loots enqueue nothing');
    const beforeRequest = stampCache.get(4001);
    stampCache.set(4001, { ...beforeRequest, stats: { ...beforeRequest.stats,
        partyRequest: { status: 'open', priority: 'required', spotId: 'A', requestedAt: stampTick.now } } });
    await flush();
    assert.equal(stampService.metrics.events, startEvents + 1); assert.deepEqual([...stampService.dirty], ['spot:A']);
    stampService.dirty.clear();
    stampPartyListener({ partyId: 'dissolved-A', status: 'dissolved', spotId: 'A', memberIds: [] },
        { status: 'active', spotId: 'A', memberIds: [] });
    assert.deepEqual([...stampService.dirty], ['spot:A'], 'dissolve wakes only its hunting spot');
    stampService.dirty.clear();
    // Only a bot that seeks a party (an open request) is a candidate at its moves: a willing
    // bot arriving wakes nothing; the seeker's level does; any member leaving a group that
    // holds a seeker wakes it; a roster refused at its commit wakes at its member's next row.
    stampCache.set(4003, { characterId: 4003, phase: 'cold', level: 30, activity: 'hunting', spotId: 'A', inventory: {}, adena: 0, stats: { classId: 0 } });
    await flush();
    assert.equal(stampService.dirty.size, 0, 'a willing bot\'s arrival wakes nothing');
    stampCache.set(4001, { ...stampCache.get(4001), level: 31 });
    await flush();
    assert.deepEqual([...stampService.dirty], ['spot:A'], 'the seeker\'s level moves its roster\'s range');
    stampService.dirty.clear();
    stampCache.set(4003, { ...stampCache.get(4003), activity: 'traveling' });
    await flush();
    assert.deepEqual([...stampService.dirty], ['spot:A'], 'a member leaving a seeker\'s group wakes it');
    assert(stampService.groups.get('spot:A').moved.has(4001), 'its seeker\'s rosters are judged');
    stampService.dirty.clear();
    stampCache.set(4002, { ...stampCache.get(4002), adena: 5 });
    await flush();
    assert.equal(stampService.dirty.size, 0, 'a willing bot\'s loot wakes nothing');
    stampService.rewakeOn([stampCache.get(4002)]);
    assert.equal(stampService.dirty.size, 0, 'a refused roster on unmoved rows waits for their next publication');
    stampCache.set(4002, { ...stampCache.get(4002), adena: 6 });
    await flush();
    assert.deepEqual([...stampService.dirty], ['spot:B'], 'a refused commit wakes at its member\'s next published row');
    stampService.dirty.clear();
    const judged = stampCache.get(4002);
    stampCache.set(4002, { ...judged, adena: 7 });
    await flush();
    assert.equal(stampService.dirty.size, 0);
    stampService.rewakeOn([judged]);
    assert.deepEqual([...stampService.dirty], ['spot:B'], 'a roster refused on a row that has moved since runs at once');
    stampService.dirty.clear();
    assert.equal(stampService.waitSlot([stampCache.get(4002)]), 1, 'a roster refused for want of a slot is one cap hit');
    assert.equal(stampService.waitSlot([stampCache.get(4002)]), 0, 'its next page or retry at the same revision is the same refusal');
    stampPartyListener({ partyId: 'dissolved-C', status: 'dissolved', spotId: 'C', memberIds: [] },
        { status: 'active', spotId: 'C', memberIds: [] });
    assert.deepEqual([...stampService.dirty], ['spot:B'], 'a roster refused for want of a slot runs when any party ends');
    assert.equal(stampService.waitSlot([stampCache.get(4002)]), 1, 'refused again after it ran on that end, it is a new hit');
    // Consecutive commit_refused refusals on the same roster back off exponentially
    // instead of spinning on every combat tick, while a structural move resets backoff.
    {
        const spinCache = new Cache(), spinTick = { now: 100000 }, spinRegistry = registry(spinTick);
        const spinRuns = [];
        const spinService = new PartyAssemblyEvents({ registry: spinRegistry, retryMs: 30000,
            life: { cachedState: id => spinCache.get(id), subscribePublications: (...args) => spinCache.subscribePublications(...args) },
            parties: { subscribeChanges() { return () => {}; } }, now: () => spinTick.now,
            classify: state => ({ key: `spot:${state.spotId}`, seeks: !!state.seeks, stamp: [state.level, state.seeks] }),
            run: (rows, ts, help, moved) => { spinRuns.push([...(moved || [])].sort((a, b) => a - b)); return {}; } });
        spinCache.set(6001, { characterId: 6001, spotId: 'S', level: 30, seeks: true, adena: 0 });
        spinCache.set(6002, { characterId: 6002, spotId: 'S', level: 30, seeks: false, adena: 0 });
        spinService.start(); disposers.push(() => spinService.stop()); await flush();
        spinRegistry.tick(spinTick.now); await flush();
        spinRuns.length = 0;
        const firstA = spinCache.get(6001), firstB = spinCache.get(6002);
        spinCache.set(6001, { ...firstA, adena: 1 }); await flush();
        spinService.dirty.clear();
        spinService.rewakeOn([firstA, firstB], 'commit_refused');
        assert.deepEqual([...spinService.dirty], ['spot:S'], 'first commit_refused on a moved row still wakes promptly');
        spinRegistry.tick(spinTick.now); await flush();
        assert.deepEqual(spinRuns, [[6001]], 'first refusal drains group.moved on next pulse');
        spinRuns.length = 0;
        const secondA = spinCache.get(6001);
        spinCache.set(6001, { ...secondA, adena: 2 }); await flush();
        spinService.dirty.clear();
        spinService.rewakeOn([secondA, firstB], 'commit_refused');
        assert.equal(spinService.dirty.size, 0, 'second consecutive commit_refused backs off instead of immediate spin');
        const pairEntry = spinService.groups.get('spot:S').refusals.get('6001,6002:commit_refused');
        assert(pairEntry && spinService.deadlines.has(pairEntry.timerKey), 'backoff arms a distinct per-roster deadline');
        assert(!spinService.deadlines.has(spinService.groups.get('spot:S')), 'roster backoff does not share the group enqueue deadline key');
        for (let tickCount = 0; tickCount < 10; tickCount++) {
            spinCache.set(6001, { ...spinCache.get(6001), adena: 10 + tickCount });
            await flush();
        }
        assert.equal(spinService.dirty.size, 0, 'combat ticks during backoff window do not re-enqueue the group');
        assert.equal(spinRuns.length, 0);
        // An unrelated seeker arriving in spot:S runs for itself without cancelling [6001, 6002]'s backoff timer.
        spinCache.set(6003, { characterId: 6003, spotId: 'S', level: 30, seeks: true, adena: 0 });
        await flush();
        spinRegistry.tick(spinTick.now); await flush();
        assert.deepEqual(spinRuns, [[6003]], 'unrelated seeker runs its own pulse without waking backed-off [6001, 6002]');
        assert(spinService.deadlines.has(pairEntry.timerKey), 'unrelated seeker enqueue must NOT cancel [6001, 6002] refusal timer');
        spinTick.now += 1999; spinRegistry.tick(spinTick.now); await flush();
        assert.equal(spinRuns.length, 1, 'backoff holds until its 2s deadline');
        spinTick.now += 1; spinRegistry.tick(spinTick.now); await flush();
        assert.deepEqual(spinRuns.at(-1), [6001, 6002], 'backed-off roster wakes on schedule and is never stranded');
        spinService.dirty.clear();
        // Two distinct sub-rosters [6001, 6002] and [6003, 6004] in the same spot group
        // independently back off without overwriting or resetting each other's streak.
        spinCache.set(6004, { characterId: 6004, spotId: 'S', level: 30, seeks: false, adena: 0 });
        await flush();
        spinService.dirty.clear();
        const thirdA = spinCache.get(6001), subC = spinCache.get(6003), subD = spinCache.get(6004);
        spinService.rewakeOn([thirdA, firstB], 'commit_refused');
        assert.equal(spinService.dirty.size, 0, 'third consecutive commit_refused on [6001, 6002] doubles backoff to 4s');
        spinService.rewakeOn([subC, subD], 'commit_refused');
        spinService.dirty.clear();
        spinService.rewakeOn([subC, subD], 'commit_refused');
        assert.equal(spinService.dirty.size, 0, 'second sub-roster [6003, 6004] backs off independently at 2s');
        assert.equal(spinService.groups.get('spot:S').refusals.get('6001,6002:commit_refused')?.count, 3,
            'second sub-roster refusal does not reset first sub-roster refusal count');
        assert.equal(spinService.groups.get('spot:S').refusals.get('6003,6004:commit_refused')?.count, 2,
            'second sub-roster tracks its own refusal count');
        const runsBeforeSub = spinRuns.length;
        spinTick.now += 2000; spinRegistry.tick(spinTick.now); await flush();
        assert.deepEqual(spinRuns.slice(runsBeforeSub), [[6003, 6004]], 'second sub-roster fires at 2s while first stays backed off until 4s');
        spinTick.now += 1999; spinRegistry.tick(spinTick.now); await flush();
        assert.equal(spinRuns.length, runsBeforeSub + 1, 'first sub-roster still waits until full 4s deadline');
        spinTick.now += 1; spinRegistry.tick(spinTick.now); await flush();
        assert.deepEqual(spinRuns.at(-1), [6001, 6002], 'first sub-roster 4s exponential backoff fires cleanly on schedule');
        spinService.dirty.clear();
        // Positive control: a structural change on a non-seeker fill member (6002) clears its
        // backed-off roster's timer and immediately wakes the roster instead of stranding it.
        spinService.rewakeOn([spinCache.get(6001), spinCache.get(6002)], 'commit_refused');
        const fillBacked = spinService.groups.get('spot:S').refusals.get('6001,6002:commit_refused');
        assert(fillBacked && spinService.deadlines.has(fillBacked.timerKey), 'fixture: [6001, 6002] armed on backoff');
        spinService.dirty.clear();
        spinCache.set(6002, { ...spinCache.get(6002), level: 31 }); await flush();
        assert(!spinService.deadlines.has(fillBacked.timerKey), 'non-seeker structural change cancels refusal timer');
        assert.deepEqual([...spinService.dirty], ['spot:S'], 'non-seeker structural change wakes backed-off roster immediately');
        spinService.dirty.clear();
        // A structural change clears the refusal streak so eligible bots form immediately.
        spinCache.set(6001, { ...spinCache.get(6001), level: 31 }); await flush();
        assert.deepEqual([...spinService.dirty], ['spot:S']);
        spinService.dirty.clear();
        const afterLevel = spinCache.get(6001), updatedB = spinCache.get(6002);
        spinCache.set(6001, { ...afterLevel, adena: 99 }); await flush();
        spinService.dirty.clear();
        spinService.rewakeOn([afterLevel, updatedB], 'commit_refused');
        assert.deepEqual([...spinService.dirty], ['spot:S'], 'after structural change, first refusal wakes promptly again');
        spinService.stop();
    }
    // partyAssemblyInput filters TradeMeetingService ineligibility and active
    // clan_operation_members reservations using pure in-memory state (0 SQLite reads).
    {
        const ClanReview = invoke('GameServer/Clan/ClanReviewEvents');
        const TradeMeetings = invoke('GameServer/AfkTrade/TradeMeetingService');
        const candidate = await seed({ partyRequest: { status: 'open', priority: 'required', reason: 'shared_target',
            requestedAt: Date.now(), spotId: 'event-fixture', objectiveKey: 'event-fixture:1869', itemId: 1869, npcId: 20003 } });
        assert(Population.partyAssemblyInput(candidate), 'positive control: eligible solo candidate enters party assembly');
        const inMeeting = await Life.upsertState({ ...candidate,
            stats: { ...candidate.stats, tradeMeeting: { id: 77, town: 'Giran' } } }, 'meeting_filter_fixture');
        assert.equal(Population.partyAssemblyInput(inMeeting), null,
            'bot in active tradeMeeting is filtered before entering PartyAssemblyEvents');
        const clearedMeeting = await Life.upsertState({ ...inMeeting,
            stats: { ...inMeeting.stats, tradeMeeting: null } }, 'meeting_cleared_fixture');
        assert(Population.partyAssemblyInput(clearedMeeting),
            'bot re-enters party assembly once tradeMeeting clears');
        const origCanJoin = TradeMeetings.canJoinParty;
        TradeMeetings.canJoinParty = id => Number(id) !== candidate.characterId;
        try {
            assert.equal(Population.partyAssemblyInput(candidate), null,
                'bot rejected by TradeMeetingService.canJoinParty is filtered out of partyAssemblyInput');
        } finally { TradeMeetings.canJoinParty = origCanJoin; }
        const observedChanges = [];
        const unsubRes = ClanReview.subscribeOperationReservations(ids => observedChanges.push(...ids));
        try {
            const clanInsert = await DB.execute(['INSERT INTO clans (name, leaderId) VALUES (?, ?)',
                ['headless-clan-1', candidate.characterId]]);
            const testClanId = Number(clanInsert.insertId);
            await DB.execute([`INSERT INTO clan_operations (clanId, operationKey, operationType, targetNpcId, leaderId, memberIdsJson, status, createdAt, updatedAt)
                VALUES (?, 'headless-op-1', 'farm', 0, ?, ?, 'active', 1, 1)`,
            [testClanId, candidate.characterId, JSON.stringify([candidate.characterId])]]);
            const [{ id: opId }] = await DB.execute(["SELECT id FROM clan_operations WHERE operationKey = 'headless-op-1'"]);
            await DB.execute([`INSERT INTO clan_operation_members (operationId, clanId, characterId, status, reservedAt)
                VALUES (?, ?, ?, 'active', 1)`, [opId, testClanId, candidate.characterId]]);
            assert(observedChanges.includes(candidate.characterId), 'active reservation notifies listeners on commit');
            const origExec = DB.execute;
            let queries = 0;
            DB.execute = function() { queries++; return origExec.apply(this, arguments); };
            try {
                assert.equal(Population.partyAssemblyInput(candidate), null,
                    'clan-operation reserved bot is filtered out of partyAssemblyInput');
                assert.equal(queries, 0, 'reservation filter performs zero SQLite queries');
            } finally { DB.execute = origExec; }
            observedChanges.length = 0;
            const otherCandidate = await seed({});
            const reassignedId = otherCandidate.characterId;
            await DB.execute(['UPDATE clan_operation_members SET characterId = ? WHERE operationId = ?', [reassignedId, opId]]);
            assert(observedChanges.includes(candidate.characterId) && observedChanges.includes(reassignedId),
                'characterId reassignment on active reservation notifies both old and new characters');
            assert.equal(ClanReview.isOperationReserved(candidate.characterId), false, 'old character reservation cleared on reassignment');
            assert.equal(ClanReview.isOperationReserved(reassignedId), true, 'new character reservation tracked on reassignment');
            observedChanges.length = 0;
            await DB.execute(["UPDATE clan_operation_members SET status = 'released', releasedAt = 2 WHERE operationId = ?", [opId]]);
            assert(observedChanges.includes(reassignedId), 'released reservation notifies listeners on commit');
            assert.equal(ClanReview.isOperationReserved(reassignedId), false, 'released reservation clears new character');
            assert(Population.partyAssemblyInput(candidate), 'released bot immediately re-enters partyAssemblyInput');
        } finally { unsubRes(); }
    }
    stampService.stop(); console.log('PASS waking stamp, 100 loot publications, request edge and one-spot dissolve');

    // A C4 LFP is heard across its region: a seeker's page takes the askers of its
    // region and level band from their own spots, not those of another band.
    {
        const meetCache = new Cache(), meetTick = { now: Date.now() }, meetRegistry = registry(meetTick), runs = [];
        const meetService = new PartyAssemblyEvents({ registry: meetRegistry,
            life: { cachedState: id => meetCache.get(id), subscribePublications: (...args) => meetCache.subscribePublications(...args) },
            parties: { subscribeChanges() { return () => {}; } }, now: () => meetTick.now,
            classify: state => ({ key: `spot:${state.spotId}`, seeks: !!state.meeting, meetingKey: state.meeting || null, stamp: [state.level] }),
            run(rows) { runs.push(rows.map(row => row.characterId).sort()); return {}; } });
        for (const [id, spotId, meeting] of [[5001, 'X', 'gludio:6'], [5002, 'Y', 'gludio:6'], [5003, 'Z', 'gludio:7'], [5004, 'X', null]])
            meetCache.set(id, { characterId: id, spotId, meeting, level: 30 });
        meetService.start(); disposers.push(() => meetService.stop()); await flush();
        meetService.dirty.clear(); meetService.wakeNow(5001);
        meetRegistry.tick(meetTick.now); await flush();
        assert.deepEqual(runs.at(-1), [5001, 5002, 5004], 'the seeker meets its spot and its band\'s askers in the region');
        meetCache.set(5002, { ...meetCache.get(5002), meeting: null }); await flush();
        meetService.dirty.clear(); meetService.wakeNow(5001);
        meetRegistry.tick(++meetTick.now); await flush();
        assert.deepEqual(runs.at(-1), [5001, 5004], 'a closed request leaves the region\'s askers');
        meetService.stop();
    }
    console.log('PASS a seeker meets the askers of its region and band');

    // Actual cache and common registry, controlled decision callback. Safety
    // uses pages of retained rows; no population iterator/planner is needed.
    const cache = new Cache(), tick = { now: 1000 }, queue = registry(tick);
    const sources = Array.from({ length: 200 }, (_, index) => ({ characterId: index + 1, phase: 'cold',
        activity: 'hunting', level: 10, updatedAt: 1, loc: { locX: index, locY: 0, locZ: 0 },
        stats: { request: index < 2 ? 'pair' : `solo${index}` }, timing: {} }));
    sources.forEach(row => cache.set(row.characterId, row));
    const pages = [], attempts = [], repairs = [];
    const life = { cachedState: id => cache.get(id), subscribePublications: (...args) => cache.subscribePublications(...args),
        async safetyPage({ afterId = 0, highWaterId = 200, limit }) {
            assert.equal(limit, 64); const ids = sources.map(row => row.characterId).filter(id => id > afterId && id <= highWaterId).slice(0, limit);
            pages.push(ids.length);
            return { rows: ids.map(characterId => ({ characterId })), cursor: { afterId: ids.at(-1) || highWaterId, highWaterId }, done: !ids.length || ids.at(-1) === highWaterId };
        } };
    let partyListener, defer = false;
    const service = new PartyAssemblyEvents({ registry: queue, life, parties: { subscribeChanges(fn) { partyListener = fn; return () => { partyListener = null; }; } },
        now: () => tick.now, retryMs: 100,
        classify: state => state.party?.partyId ? null : ({ key: state.stats.request, seeks: true, stamp: [state.level, null, null, state.stats.request, state.stats.status || null, null, null, null] }),
        run(rows, timestamp, help) { attempts.push({ rows, help }); return { deferred: defer }; },
        onRepair: () => repairs.push(1), onError: error => errors.push(error) });
    disposers.push(() => service.stop()); service.start(); await flush();
    const replayed = service.records.size; assert.equal(replayed, 200);
    queue.tick(tick.now); await flush();
    assert.equal(attempts.length, 1); assert.deepEqual(attempts[0].rows, sources.slice(0, 2));
    const calls = attempts.length;
    cache.set(1, { ...cache.get(1), loc: { locX: 900, locY: 0, locZ: 0 }, updatedAt: 2 });
    assert(!service.dirty.has('pair'), 'coordinate publication refreshes reference without re-running same decision');
    tick.now += 10; queue.tick(tick.now); await flush();
    assert.equal(attempts.length, calls + 1, 'one other dirty group runs per pulse');
    // Remove the other startup group edges to isolate address/retry controls.
    for (const group of service.groups.values()) { group.handled = group.revision; }
    service.dirty.clear();
    const previous = cache.get(1); const changed = { ...previous, level: 11, stats: { ...previous.stats, status: 'open' } };
    defer = true; cache.set(1, changed); queue.tick(tick.now); await flush();
    assert(attempts.at(-1).rows.includes(changed), 'changed current source is in the addressed group');
    assert(service.deadlines.has(service.groups.get('pair')));
    const pending = attempts.length;
    tick.now += 99; queue.tick(tick.now); await flush(); assert.equal(attempts.length, pending);
    defer = false; tick.now++; queue.tick(tick.now); await flush(); assert.equal(attempts.length, pending + 1);
    assert.equal(repairs.length, 0, 'normal busy/retry is not a missed event');
    // A group the running formation kept waiting (busy) sets no clock: it runs when that formation ends.
    let busy = true;
    const runBusy = service.run;
    service.run = (rows, timestamp, help) => { attempts.push({ rows, help }); return busy ? { busy: true } : {}; };
    for (const group of service.groups.values()) group.handled = group.revision;
    service.dirty.clear();
    cache.set(1, { ...cache.get(1), stats: { ...cache.get(1).stats, status: 'closed' } }); queue.tick(tick.now); await flush();
    const parked = attempts.length;
    assert(!service.deadlines.has(service.groups.get('pair')), 'a busy group arms no retry');
    tick.now += 1000; queue.tick(tick.now); await flush(); assert.equal(attempts.length, parked);
    busy = false; service.wakeParked(); queue.tick(tick.now); await flush();
    assert.equal(attempts.length, parked + 1, 'the formation\'s end runs the waiting group');
    service.run = runBusy;
    const latest = cache.get(1);
    service.observe({ characterId: 1, state: previous }); assert.equal(service.records.get(1).state, latest);
    partyListener({ partyId: 'real-membership-event', memberIds: [1], status: 'active' }, { memberIds: [], status: 'active' });
    service.wakeHelp(); queue.tick(tick.now); await flush(); assert.equal(attempts.at(-1).help, true);
    console.log('PASS bounded event/coalescing/current-ref, real retry deadline, membership/help and unchanged pulse controls');

    // Simulate one lost accepted publication, plus one lost queued edge.
    for (const group of service.groups.values()) group.handled = group.revision;
    service.dirty.clear(); service.cancel(service.groups.get('pair'));
    const removed = service.records.get(3); service.groups.get(removed.key).members.delete(3); service.records.delete(3);
    const pair = service.groups.get('pair'); pair.revision++; service.dirty.delete(pair.key);
    tick.now = 1000 + SAFETY_INTERVAL_MS - 1; queue.tick(tick.now); await flush(); assert.equal(pages.length, 0);
    tick.now++; queue.tick(tick.now); await flush();
    assert.equal(pages.length, 1); assert.equal(pages[0], 64); assert.equal(repairs.length, 2);
    for (let pulse = 0; service.cycle && pulse < 20; pulse++) { queue.tick(++tick.now); await flush(); }
    assert.equal(service.cycle, null); assert(pages.every(count => count <= 64));
    assert.equal(repairs.length, 2);
    tick.now += SAFETY_INTERVAL_MS; queue.tick(tick.now); await flush();
    for (let pulse = 0; service.cycle && pulse < 20; pulse++) { queue.tick(++tick.now); await flush(); }
    assert.equal(repairs.length, 2, 'repeated healthy safety passes do not recount repaired edges');
    const oldAttempts = attempts.length; service.stop(); queue.tick(tick.now + SAFETY_INTERVAL_MS); await flush();
    assert.equal(attempts.length, oldAttempts); assert.equal(service.records.size, 0); assert.equal(service.deadlines.size, 0);
    cache.clear();
    console.log('PASS first 30min page/cursor, lost-edge repair exactly once, healthy pass and stop fencing');

    assert.equal(Workshop.producerStatus, undefined);
    assert.equal(errors.length, 0, errors.map(error => error?.stack || String(error)).join('\n'));
    console.log('PASS producer rank removed');
}
main().catch(error => { console.error(error); process.exitCode = 1; }).finally(async () => {
    for (const dispose of disposers.reverse()) dispose();
    Population.stopPartyAssemblyEvents();
    await DB.close(); fs.rmSync(directory, { recursive: true, force: true });
    if (previousConfig === undefined) delete process.env.L2NODE_CONFIG_FILE; else process.env.L2NODE_CONFIG_FILE = previousConfig;
    console.log('CLEANUP', !fs.existsSync(directory));
});
