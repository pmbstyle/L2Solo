const Risk = require('./SpotRiskPolicy');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPopPartyRiskRosterKey', 'botPopPartyRiskRecordInputs', 'botPopPartyRiskHotInputs'
])();

function rosterKey(party) {
    return addon.botPopPartyRiskRosterKey((party?.memberIds || []).map(Number));
}
// The party's spot memory as a holder state: its rounds are its step counter
// (stats.stepCount), the clock of its marks. The risk window, the backoffs and its
// spot marks (a contest lost at its arrival, a round its spot admitted no fight)
// reset with a roster change (a member joined or left: the party it marked is
// another party); the rounds stay with the party id. Its marks outlast its spot
// answers, as a bot's last its outing.
function current(party) {
    const memory = party?.stats?.partySpotRisk;
    return memory?.partyId === party?.partyId && memory?.rosterKey === rosterKey(party) ? memory : {};
}
function state(party) {
    const mem = party?.stats?.partySpotRisk, now = current(party);
    return { spotId: party?.spotId, stats: { spotRisk: now.spotRisk, spotBackoffs: now.spotBackoffs,
        stepCount: mem?.partyId === party?.partyId ? Math.max(0, Number(mem.rounds) || 0) : 0, spotMarks: now.spotMarks } };
}
// The party's marks that hold (for its roster).
const marks = party => Risk.spotMarks({ spotMarks: current(party).spotMarks });
// The party row with spotId marked for reason (a party situation's name: contest_lost,
// spot_empty), read by the party step's diff (Situations.detectParty). One past the
// cap drops the oldest, counted (spot_mark:dropped).
let Situations = null;
function withMark(party, spotId, reason) {
    const now = state(party).stats;
    const spotMarks = Risk.withSpotMark(now, spotId, reason,
        () => (Situations ||= require('../Situations')).note('spot_mark:dropped'));
    return { ...party, stats: { ...party.stats, partySpotRisk: memory(party, { ...now, spotMarks }) } };
}
function memory(party, stats) {
    return { partyId: party.partyId, rosterKey: rosterKey(party),
        spotRisk: stats.spotRisk || null, spotBackoffs: stats.spotBackoffs || [],
        rounds: stats.stepCount || 0, ...(stats.spotMarks?.length ? { spotMarks: stats.spotMarks } : {}) };
}
function rounds(party) { return state(party).stats.stepCount; }
// One-time migration of a saved party row's wall-clock marks
// (SpotRiskPolicy.marksInSteps) on the party's own rounds.
function marksInSteps(stats, partyId, now) {
    const counter = rounds({ partyId, stats }), mem = stats?.partySpotRisk;
    Risk.marksInSteps(stats, now, counter);
    if (Array.isArray(mem?.spotBackoffs))
        stats.partySpotRisk = { ...mem, spotBackoffs: Risk.marksInSteps({ spotBackoffs: mem.spotBackoffs }, now, counter).spotBackoffs };
    return stats;
}
// The party's death window at its spot for its roster now ({ spotId, windowFights, windowDeaths }), or none.
function spotRisk(party) {
    const mem = party?.stats?.partySpotRisk;
    return mem && mem.partyId === party.partyId && mem.rosterKey === rosterKey(party) ? mem.spotRisk || null : null;
}
const excludedSpotIds = (party, timestamp) => Risk.excludedSpotIdsForStates([state(party)], timestamp);
const backoff = (party, spotId, timestamp) => Risk.backoffForStates([state(party)], spotId, timestamp);
function withBackoff(party, value, timestamp) {
    if (!value) return party;
    const next = Risk.withBackoff(state(party), value, timestamp);
    return { ...party, stats: { ...party.stats, partySpotRisk: memory(party, next.stats) } };
}
function record(party, result, timestamp) {
    if (result?.memberResults) result = { ...result, memberResults: result.memberResults.map(entry => ({
        ...entry, result: require('./ClanEquipmentPartyPolicy').recordOutcome(entry.state, entry.result, party?.stats?.objective, timestamp)
    })) };
    if (!party || !result) return result;
    // Every party resolve is one party step: the rounds move before the
    // early return of a resolve without fights or deaths.
    const previous = state(party).stats;
    const calc = addon.botPopPartyRiskRecordInputs(Number(result.debug?.fights || 0),
        Number(result.partyPatch?.stats?.deaths || 0), Number(party.stats?.deaths || 0), previous.stepCount);
    const spotRisk = !calc.shouldRecord ? previous.spotRisk : Risk.recordResolve(previous.spotRisk || {}, {
        spotId: result.debug?.spotId || party.spotId, timestamp, fights: calc.fights,
        wins: Number(result.debug?.wins || 0), deaths: calc.deaths });
    return { ...result, partyPatch: { ...result.partyPatch, stats: { ...result.partyPatch?.stats,
        partySpotRisk: memory(party, { ...previous, spotRisk, stepCount: calc.stepCount }) } } };
}
// Record a live hot-party PvE outcome (mob kill or member death) into the party's
// own spot risk window and escalate to a spot backoff on death pressure.
function recordHotFight(party, sample = {}) {
    const spotId = party?.partyId ? sample.spotId || party.spotId : null;
    if (!spotId) return party;
    const timestamp = Number(sample.timestamp || Date.now());
    const calc = addon.botPopPartyRiskHotInputs(Number(sample.fights ?? 1), Number(sample.wins || 0),
        Number(sample.deaths || 0), Number(party.stats?.deaths || 0), Number(party.stats?.fightsResolved || 0));
    if (calc == null) return party;
    const previous = state(party).stats;
    const spotRisk = Risk.recordResolve(previous.spotRisk || {}, {
        spotId, timestamp, fights: calc.fights, wins: calc.wins, deaths: calc.deaths });
    const after = { spotId, stats: { ...previous, spotRisk } };
    const spotBackoffs = Risk.deathPressure(after, spotId) && !Risk.activeBackoffs(state(party)).some(entry => entry.spotId === spotId)
        ? Risk.withBackoff(after, Risk.backoffForStates([after], spotId, timestamp), timestamp).stats.spotBackoffs
        : previous.spotBackoffs;
    return { ...party, stats: { ...(party.stats || {}), deaths: calc.totalDeaths, fightsResolved: calc.totalFights,
        partySpotRisk: memory(party, { ...previous, spotRisk, spotBackoffs }) } };
}
module.exports = { rosterKey, spotRisk, rounds, marksInSteps, excludedSpotIds, backoff, withBackoff, record, recordHotFight, marks, withMark };
