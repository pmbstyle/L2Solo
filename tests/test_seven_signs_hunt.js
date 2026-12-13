'use strict';

const assert = require('node:assert/strict');
require('../src/Global');
const { profiles: spots } = require('../scripts/generate-spot-table').buildCatalogue();
require('./helpers/progressionRate').useRate('x50');
const R = require('../src/GameServer/Events/SevenSigns/Rules');
const Ground = require('../src/GameServer/Events/SevenSigns/Ground');
const bot = name => invoke('GameServer/Bot/' + name);
const Hunt = bot('Population/SevenSignsHunt');
const Goals = bot('Population/PartyGoalPolicy');
const Progress = bot('Population/PartyProgressComparison');
const Protocol = bot('Population/ColdSimulationProtocol');
const Resolver = bot('Population/BackgroundPartyResolver');
const { ColdSimulationKernel } = bot('Population/ColdSimulationKernel');
const now = 1800000000000;
const cfg = R.settings({});
const state = { ...R.initial(now, cfg), period: R.COMPETE };
const run = { state, cfg, phase: '1/1' };
Ground.set(run);
const field = spots.find(s => s.id === '11_-14');
const members = [43, 30, 52, 21, 34].map((classId, index) => {
    const member = bot('AI/HuntCycle').referenceState(classId, 72);
    const characterId = 1000 + index;
    state.players[characterId] = { side: R.DUSK, seal: R.STRIFE, contribution: 0 };
    return { ...member, characterId, name: 'Member' + index, spotId: field.id, loc: field.center,
        stats: { ...member.stats, clanId: 12, earning: { spotId: null } } };
});
const options = { timestamp: now, mode: 'party', capacityStates: members };
const request = { reason: 'party_progress', priority: 'preferred', spotId: field.id };
const dungeon = Hunt.choose(members[0], null, spots, options);

assert(dungeon && Ground.sealFor(dungeon));
const spotId = dungeon.id, roster = members.map(m => m.characterId);
assert.equal(bot('AI/SpotValueTable').value(spotId, 'dps', 72, true), null);
const price = Ground.price(members);
assert.deepEqual(price, { exchange: 0.5, interest: 1 });
const hour = Hunt.forecast(dungeon, members, now, price);
assert(hour.exp > 0 && hour.stones > 0);
const noExchange = Hunt.forecast(dungeon, members, now, { exchange: 0 });
assert(Math.abs(hour.loot - noExchange.loot - hour.stones / 2) < 0.001);
assert(Hunt.gain(hour, hour, price) > Hunt.gain(hour, hour, { interest: 0 }));
assert.equal(Hunt.choose(members[0], field, [field, dungeon], { ...options, excludedSpotIds: new Set([spotId]) }), null);
assert.equal(Hunt.choose(members[0], field, spots, { ...options, capacityStates: [members[0]] }), null);
assert.equal(Hunt.formation(members, { ...request, reason: 'gear_acquisition' }, spots, now), null);
const verdict = Goals.formingVerdict(members, request, { spots, timestamp: now });
assert.deepEqual(verdict, { formingAccepted: roster, formingSpotId: spotId });
const prepare = () => Progress.prepare(members, { objective: { spotId }, spots, timestamp: now });
const rows = prepare().rows;
assert.equal(rows.size, roster.length);
assert([...rows.values()].every(r => r.exp > 0 && r.loot > 0 && r.source === 'seven_signs_party'));

// Seekers from unrelated fields share one level band. They don't need
// a viable solo table row or any exchange value to ask for a training run.
const Planner = bot('Population/PartyRequestPlanner');
const Population = bot('Population/PopulationService');
const seekers = members.map((member, i) => {
    const state = { ...member, phase: 'cold', activity: 'hunting', spotId: 'field_' + i };
    const partyRequest = Planner.partyRequestForPlan(state, null, now, { spots });
    return { ...state, stats: { ...state.stats, partyRequest } };
}).filter(m => m.stats.partyRequest?.reason === Hunt.LEVELING);
assert(seekers.length >= 2);
const ask = seekers[0].stats.partyRequest;
assert.equal(ask.priority, 'preferred');
assert(Planner.meetsAtSpot(ask));
assert(seekers.every(m => Population.partyAssemblyInput(m).key === ask.objectiveKey));
assert.equal(Population.groupPartyCandidatesByObjective(seekers).length, 1);
assert.equal(Planner.partyRequestForPlan(seekers[0], { status: 'active', partyNeed: 'required',
    next: { spotId: field.id } }, now, { spots }).reason, 'gear_acquisition');
const training = Goals.formingVerdict(members, ask, { spots, timestamp: now });
assert.deepEqual(training.formingAccepted, roster);
const room = spots.find(s => s.id === training.formingSpotId);
assert(Ground.sealFor(room));
const destination = { ...ask, spotId: room.id, objectiveKey: 'spot:' + room.id };
const joined = members.map(m => ({ ...m, phase: 'cold', activity: 'grouped', party: { partyId: 'training' } }));
const trip = bot('Population/BotRoute').choose(joined[0], field, { partyId: 'training', memberIds: roster,
    leaderId: roster[0], spotId: room.id, stats: { objective: destination } }, joined, { spots, timestamp: now });
assert.equal(trip?.spotId, room.id);
assert(!trip.objectiveEnded);
assert.deepEqual(Goals.joint({ stats: { objective: destination } }, members).objective, destination);
assert.deepEqual(bot('Population/PartyRequirementRefresh').partyObjective(members, destination).objective, destination);
assert.deepEqual(Goals.formingVerdict(members, ask, { spots: [field], timestamp: now }), { formingAccepted: [] });
run.state = { ...state, period: R.VALIDATE, winner: 0 };
assert.deepEqual(Ground.trainingPrice(members), { exchange: 0, interest: 0 });
assert.equal(Goals.formingVerdict(members, ask, { spots, timestamp: now }).formingSpotId, room.id);
run.state = state;

let searches = 0;
const kernel = new ColdSimulationKernel({ resolveSolo: assert.fail, partyRoute: ({ held }) => {
    if (held) return {};
    searches++;
    return { answer: { spotId: field.id } };
} });
const party = { partyId: 'test', leaderId: roster[0], memberIds: roster, spotId: field.id, stats: {} };
const step = previous => kernel.partySpot({ party: previous, members, spot: field }, now).party;
const saved = state.players[1004];
delete state.players[1004];
assert.deepEqual(Goals.formingVerdict(members, ask, { spots, timestamp: now }), { formingAccepted: [] });
assert.equal(prepare().rows.size, 0);
assert.equal(Hunt.formation(members, request, spots, now), null);
const held = step(step(party));
assert.equal(searches, 1);
const wait = Resolver.resolve({ party, members, spot: dungeon, timestamp: now });
assert.equal(wait.debug.reason, 'seven_signs_registration');
assert.equal(wait.partyPatch.status, undefined);
assert(wait.nextResolveAt > now && wait.memberResults.every(m => m.result.materialize.exp === 0
    && !m.result.materialize.items.length));
assert.equal(Resolver.resolve({ party: { ...party, stats: wait.partyPatch.stats },
    members, spot: dungeon, timestamp: now + 120000 }).partyPatch.status, 'dissolved');
state.players[1004] = saved;
const renewed = step(step(held));
assert.equal(searches, 2, 'last registration wakes a held answer once');

const packets = [];
const sink = { ready: true, workerEpoch: 'test', post(type, payload) {
    assert(Protocol.validateEnvelope(Protocol.envelope(type, 'test', payload), 'main').ok);
    packets.push(payload);
    return true;
} };
Ground.publish(run, sink);
run.state = { ...state, players: { ...state.players, 1004: { ...saved, contribution: 100 } } };
Ground.publish(run, sink);
assert.deepEqual(packets[1].entries, [], 'price-only update');
assert(Ground.price(members).exchange > 0.5);
step(renewed);
assert.equal(searches, 2, 'deposits do not wake every party');
run.state = { ...run.state, period: R.VALIDATE, winner: R.DAWN };
run.phase = '1/3';
Ground.publish(run, sink);
assert.equal(Resolver.resolve({ party, members, spot: dungeon, timestamp: now }).debug.reason, 'seven_signs_access');
step(renewed);
assert.equal(searches, 3, 'loss revokes the competition answer');
Ground.set(null);
Ground.accept(packets[0]);
assert.deepEqual(Ground.price(members), price);
Ground.accept(packets[1]);
assert(Ground.price(members).exchange > 0.5);
Ground.accept(packets[2]);
assert.equal(Ground.price(members), null);
assert.equal(Ground.verdict(Ground.sealFor(dungeon), members[0], members), false);

// Regression: COMPETE -> RESULTS -> VALIDATE (losing cabal) and draw VALIDATE -> PREPARE
// must wake ColdSimulationKernel.partySpot so a dungeon party re-routes instead of dissolving.
{
    const cataMembers = [1, 2, 3, 4, 5].map((id) => ({ characterId: id, level: 45, stats: {} }));
    const catacombSpot = { id: '13_13:catacomb_of_the_apostate', name: 'Catacomb of the Apostate', area: { tags: ['catacomb', 'dungeon'] } };
    const openSpot = { id: '16_20:plains', name: 'Plains', area: { tags: [] } };
    const makeRun = (period, winner, owners, cycle = 1, players = null) => ({
        cfg: R.settings({ enabled: true, botParticipation: true, restrictDungeons: true }),
        state: {
            cycle,
            period,
            winner,
            owners,
            players: players || Object.fromEntries(cataMembers.map((m) => [m.characterId, { side: R.DUSK, seal: R.GNOSIS, contribution: 100, credit: 0 }]))
        }
    });

    const routeKernel = Object.create(ColdSimulationKernel.prototype);
    let routeSearches = 0;
    routeKernel.partyRoute = ({ spot, held }) => {
        if (held) return null;
        routeSearches += 1;
        const allowed = Ground.verdict(Ground.sealFor(spot), cataMembers[0], cataMembers) !== false;
        const chosen = allowed ? spot : openSpot;
        return {
            answer: { spotId: chosen.id, levelBand: '40-49' },
            route: { spot: chosen }
        };
    };

    try {
        let cataParty = { partyId: 'party-ssq-transition', leaderId: 1, spotId: catacombSpot.id, stats: {} };

        // Positive control: COMPETE stamps partySpot.sevenSigns = '1/1'
        Ground.set(makeRun(R.COMPETE, R.NONE, [0, 0, 0, 0]));
        let res = routeKernel.partySpot({ party: cataParty, spot: catacombSpot, members: cataMembers }, 1000);
        cataParty = res.party;
        assert.equal(routeSearches, 1, 'COMPETE initial search runs once');
        assert.equal(cataParty.stats.partySpot?.sevenSigns, '1/1');
        assert.equal(res.evacuate, false);

        // COMPETE -> RESULTS keeps dungeon accessible while routeKey becomes null
        Ground.set(makeRun(R.RESULTS, R.DAWN, [0, R.DAWN, R.DAWN, R.DAWN]));
        res = routeKernel.partySpot({ party: cataParty, spot: catacombSpot, members: cataMembers }, 2000);
        cataParty = res.party;
        assert.equal(routeSearches, 2, 'COMPETE -> RESULTS wakes partySpot and keeps dungeon');
        assert.equal(cataParty.stats.partySpot?.spotId, catacombSpot.id);
        assert.equal(res.evacuate, false);

        // RESULTS -> VALIDATE revokes losing Dusk access even though routeKey stays null
        Ground.set(makeRun(R.VALIDATE, R.DAWN, [0, R.DAWN, R.DAWN, R.DAWN]));
        assert.equal(Ground.verdict(Ground.sealFor(catacombSpot), cataMembers[0], cataMembers), false);
        res = routeKernel.partySpot({ party: cataParty, spot: catacombSpot, members: cataMembers }, 3000);
        assert.equal(routeSearches, 3, 'RESULTS -> VALIDATE loss must wake partySpot and re-route');
        assert.equal(res.party.stats.partySpot?.spotId, openSpot.id);
        assert.equal(res.evacuate, true);

        // Draw VALIDATE -> PREPARE clears registrations while routeKey stays null
        let drawParty = { partyId: 'party-ssq-draw', leaderId: 1, spotId: catacombSpot.id, stats: {} };
        routeSearches = 0;
        Ground.set(makeRun(R.VALIDATE, R.NONE, [0, 0, 0, 0]));
        res = routeKernel.partySpot({ party: drawParty, spot: catacombSpot, members: cataMembers }, 4000);
        drawParty = res.party;
        assert.equal(routeSearches, 1, 'Draw VALIDATE initial search keeps dungeon');
        assert.equal(drawParty.stats.partySpot?.spotId, catacombSpot.id);

        Ground.set(makeRun(R.PREPARE, R.NONE, [0, 0, 0, 0], 2, {}));
        assert.equal(Ground.verdict(Ground.sealFor(catacombSpot), cataMembers[0], cataMembers), false);
        res = routeKernel.partySpot({ party: drawParty, spot: catacombSpot, members: cataMembers }, 5000);
        assert.equal(routeSearches, 2, 'Draw VALIDATE -> PREPARE must wake partySpot and re-route');
        assert.equal(res.party.stats.partySpot?.spotId, openSpot.id);
    } finally {
        Ground.set(null);
    }
}

// Regression: resting, fighting (active pveEncounter), and dead/rescuing cold dungeon parties
// must evacuate or finish recovery cleanly instead of dissolving with seven_signs_access.
(async () => {
    const BotRoute = bot('Population/BotRoute');
    const PveEncounter = bot('Population/ColdPveEncounter');
    const stepNow = now + 50000;
    const stepMembers = members.map((m, i) => ({
        ...m,
        phase: 'cold',
        activity: 'resting',
        spotId: dungeon.id,
        loc: { ...dungeon.center },
        vitals: { hp: 500, maxHp: 1000, mp: 200, maxMp: 800 },
        timing: { lastResolvedAt: stepNow - 5000, nextResolveAt: stepNow },
        simulation: { revision: 1 },
        party: { partyId: 'party-ssq-evac', leaderId: members[0].characterId, role: i === 0 ? 'dps' : 'support' },
        stats: { ...m.stats, restUntil: stepNow + 30000 }
    }));
    const baseParty = {
        partyId: 'party-ssq-evac',
        leaderId: members[0].characterId,
        memberIds: members.map((m) => m.characterId),
        spotId: dungeon.id,
        status: 'cold',
        revision: 1,
        nextResolveAt: stepNow,
        stats: { restUntil: stepNow + 30000 }
    };

    try {
        Ground.set({
            cfg: R.settings({ enabled: true, botParticipation: true, restrictDungeons: true }),
            state: {
                ...state,
                period: R.VALIDATE,
                winner: R.DAWN,
                owners: [0, R.DAWN, R.DAWN, R.DAWN]
            }
        });
        assert.equal(Ground.verdict(Ground.sealFor(dungeon), stepMembers[0], stepMembers), false);

        // Positive control: BotRoute.route refuses resting party when evacuate=false, allows when evacuate=true
        const blockedRestRoute = BotRoute.route(stepMembers[0], dungeon, baseParty, stepMembers,
            { spots, timestamp: stepNow, evacuate: false });
        assert.equal(blockedRestRoute, null, 'ordinary party route still skips resting parties');
        const evacOut = {};
        const evacRestRoute = BotRoute.route(stepMembers[0], dungeon, baseParty, stepMembers,
            { spots, timestamp: stepNow, out: evacOut, evacuate: true });
        assert.equal(evacRestRoute?.needed, true, 'evacuation route wakes resting dungeon party');
        assert.notEqual(evacRestRoute?.spotId, dungeon.id);
        const openField = spots.find((s) => s.id === evacRestRoute.spotId);
        assert.ok(openField && !Ground.sealFor(openField), 'evacuation chooses an open non-dungeon spot');

        // Full resolvePartyStep: resting dungeon party transitions to party_spot_replan travel (not dissolved!)
        const runStep = async (partyRow, memberRows, { allowAccess = false } = {}) => {
            if (allowAccess) {
                Ground.set({
                    cfg: R.settings({ enabled: true, botParticipation: true, restrictDungeons: true }),
                    state: { ...state, period: R.COMPETE, winner: R.NONE, owners: [0, 0, 0, 0] }
                });
            } else {
                Ground.set({
                    cfg: R.settings({ enabled: true, botParticipation: true, restrictDungeons: true }),
                    state: { ...state, period: R.VALIDATE, winner: R.DAWN, owners: [0, R.DAWN, R.DAWN, R.DAWN] }
                });
            }
            const published = [];
            let resolveCalls = 0;
            const k = new ColdSimulationKernel({
                now: () => stepNow,
                resolveSolo: assert.fail,
                resolveParty: () => {
                    resolveCalls += 1;
                    return {
                        atomic: true,
                        events: [],
                        nextResolveAt: stepNow + 5000,
                        partyPatch: { stats: { lastResolveAt: stepNow } },
                        memberResults: memberRows.map((s) => ({
                            state: s,
                            result: { patch: {}, events: [], materialize: { exp: 0, sp: 0, adena: 0, items: [] }, nextResolveAt: stepNow + 5000 }
                        })),
                        debug: { reason: 'fight_held_trip', fights: 1, wins: 0 }
                    };
                },
                partyRoute: ({ leader, party: p, members: ms, spot, timestamp, held, evacuate }) => {
                    const out = {};
                    const route = BotRoute.route(leader, spot, p, ms, { spots, timestamp, held, out, evacuate });
                    return { route, answer: out.answer };
                },
                spotOf: () => dungeon
            });
            k.flush = () => {
                for (const prop of k.dirty.values()) published.push(prop);
                k.dirty.clear();
            };
            const sources = memberRows.map((s) => {
                const id = Number(s.characterId);
                const entry = { state: s, version: 1 };
                const active = { state: s, version: 1, startedAt: stepNow, dueAt: stepNow };
                k.states.set(id, entry);
                k.inFlight.set(id, active);
                return { id, active };
            });
            const run = { party: partyRow, members: memberRows, spot: dungeon, dueAt: stepNow, startedAt: stepNow };
            k.partyRuns.set(String(partyRow.partyId), run);
            await k.resolvePartyStep(partyRow.partyId, { run, sources });
            const leaderProp = published.find((p) => p.partyResolution);
            return { leaderProp, published, resolveCalls };
        };

        const restingRes = await runStep(baseParty, stepMembers);
        assert.equal(restingRes.resolveCalls, 0, 'resting dungeon party evacuates before BackgroundPartyResolver');
        assert.equal(restingRes.leaderProp?.partyResolution?.party?.status, 'cold');
        assert.equal(restingRes.leaderProp?.partyResolution?.party?.spotId, openField.id);
        assert.equal(restingRes.leaderProp?.partyResolution?.party?.stats?.travel?.reason, 'party_spot_replan');
        assert.equal(restingRes.leaderProp?.partyResolution?.party?.stats?.restUntil, null);

        // Active pveEncounter: evacuation bypasses PveEncounter.holdsTrip, while positive control (allowed access) holds the trip
        const fightingMembers = stepMembers.map((m) => ({ ...m, activity: 'grouped', stats: { ...m.stats, restUntil: null } }));
        const enc = PveEncounter.save(null, `party:${baseParty.partyId}`, { npcId: 1173, level: 70 }, 500, stepNow - 1000, {});
        const fightingParty = { ...baseParty, stats: { pveEncounter: enc } };
        const evacFight = await runStep(fightingParty, fightingMembers, { allowAccess: false });
        assert.equal(evacFight.resolveCalls, 0, 'evacuating active pveEncounter bypasses holdsTrip instead of dissolving');
        assert.equal(evacFight.leaderProp?.partyResolution?.party?.spotId, openField.id);
        assert.equal(evacFight.leaderProp?.partyResolution?.party?.stats?.travel?.reason, 'party_spot_replan');

        // Positive control: non-evacuation route change with active pveEncounter still holds the trip for lastFight
        const heldFightParty = { ...fightingParty, stats: { pveEncounter: enc, partySpot: { spotId: openField.id, at: stepNow - 5000, sevenSigns: '1/1' } } };
        const heldFight = await runStep(heldFightParty, fightingMembers, { allowAccess: true });
        assert.equal(heldFight.resolveCalls, 1, 'positive control: non-evacuation pveEncounter still holds trip');

        // Dead/rescuing dungeon party: BackgroundPartyResolver defers seven_signs_access during death recovery (no dissolution, 0 fights)
        Ground.set({
            cfg: R.settings({ enabled: true, botParticipation: true, restrictDungeons: true }),
            state: { ...state, period: R.VALIDATE, winner: R.DAWN, owners: [0, R.DAWN, R.DAWN, R.DAWN] }
        });
        const rescuingMembers = fightingMembers.map((m, idx) => (idx === 0 ? { ...m, vitals: { ...m.vitals, hp: 0 } } : m));
        const rescueRes = Resolver.resolve({ party: baseParty, members: rescuingMembers, spot: dungeon, timestamp: stepNow });
        assert.notEqual(rescueRes.partyPatch?.status, 'dissolved', 'dead/rescuing dungeon party must not dissolve before revival/recovery');
        assert.equal(rescueRes.debug?.fights || 0, 0, 'deferred seven_signs_access must never start dungeon fights');
    } finally {
        Ground.set(null);
    }
    console.log('PASS Seven Signs party forecast, recruitment, registration grace, held routes and worker prices');
})().catch((err) => { console.error(err); process.exitCode = 1; });
