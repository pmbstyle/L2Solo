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
console.log('PASS Seven Signs party forecast, recruitment, registration grace, held routes and worker prices');
