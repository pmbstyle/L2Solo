'use strict';

const R = require('./Rules');
let local = null;
let remote = null;

function sealFor(spot) {
    const tags = spot.area?.tags || spot.tags || [];
    if (tags.includes('necropolis')) return R.AVARICE;
    const name = [spot.id, spot.name, spot.area?.id, spot.area?.name].join(' ');
    if (/necropolis/i.test(name)) return R.AVARICE;
    return /catacomb/i.test(name) || tags.includes('catacomb') && tags.includes('dungeon') ? R.GNOSIS : 0;
}

function verdict(seal, state, members) {
    if (!seal || !local && !remote) return null;
    const id = Number(state.characterId);
    const permitted = who => local
        ? !local.cfg.restrictDungeons || R.accessible(local.state, who, seal)
        : !remote.restrict || !!(remote.access.get(Number(who)) & seal);
    if (!permitted(id) || members?.some(bot => !permitted(bot.characterId))) return false;
    const farming = local ? local.cfg.botParticipation && profitable(local.state, id) : remote.access.get(id) & 4;
    return farming ? true : null;
}

function profitable(state, id) {
    const side = state.players[id]?.side;
    return !!side && (state.period === R.COMPETE || state.period === R.VALIDATE && state.winner === side);
}

// Keep standings off the decision path. A half contest of neutral points
// smooths the opening score, when a single deposit can give a side 500:0.
const odds = new WeakMap();
function chance(state) {
    if (state.period === R.VALIDATE) return state.winner === R.DUSK ? 1 : 0;
    if (!odds.has(state)) {
        const { teams } = R.standings(state);
        odds.set(state, (250 + teams[R.DUSK].total) / (500 + teams[R.DUSK].total + teams[R.DAWN].total));
    }
    return odds.get(state);
}

function phase() {
    if (local) return local.cfg.botParticipation ? local.state : null;
    return remote?.event;
}

// Reconsider a held route once when the last member registers or a phase
// changes. Deposits update prices for the next search without waking everyone.
function routeKey(members) {
    const event = phase();
    if (!event || !members.length || !members.every(member => local
        ? profitable(event, member.characterId) : remote.access.get(Number(member.characterId)) & 4)) return null;
    return event.cycle + '/' + event.period;
}

function price(members) {
    if (!routeKey(members)) return null;
    const event = phase(), dusk = local ? chance(event) : event.dusk;
    let exchange = 0, interest = 0;
    for (const member of members) {
        const id = Number(member.characterId);
        const p = local ? event.players[id] : remote.votes.get(id);
        if (!p?.side) return null;
        exchange += p.side === R.DUSK ? dusk : 1 - dusk;
        // A clan's Strife vote concerns its castle even when its side trails.
        if (event.period === R.COMPETE && member.stats?.clanId && p.seal === R.STRIFE) interest++;
    }
    return { exchange: exchange / members.length, interest: interest / members.length };
}

// Registered parties can train in an open dungeon even when a stone
// exchange is worth nothing (e.g. a draw). Admission is checked per seal.
function trainingPrice(members) {
    const event = phase();
    if (!event || !members.length || !members.every(m => local
        ? event.players[m.characterId]?.side : remote.votes.get(Number(m.characterId))?.side)) return null;
    return price(members) || { exchange: 0, interest: 0 };
}

function registering(party, spot, members, now) {
    if (phase()?.period !== R.COMPETE || !spot || !members.length
        || verdict(sealFor(spot), members[0], members) !== false) return false;
    const since = party.stats?.signsWaitAt ?? now;
    return now - since < 120000;
}

// Send admission masks, votes and the shared price, never the ledger. The first
// page replaces the previous snapshot, including after a worker restart.
function publish(run, worker) {
    if (!worker.ready) return;
    const { state, cfg } = run;
    const reset = run.sentPhase !== run.phase || run.epoch !== worker.workerEpoch;
    const dusk = cfg.botParticipation ? chance(state) : null;
    if (!reset && !run.newMembers?.size && dusk === run.sentDusk) return;
    const event = cfg.botParticipation ? { cycle: state.cycle, period: state.period, dusk } : null;
    const ids = reset ? Object.keys(state.players).map(Number) : [...(run.newMembers || [])];
    for (let i = 0; i < ids.length || !i; i += 4096) {
        const page = ids.slice(i, i + 4096);
        const votes = page.map(id => [state.players[id].side || 0, state.players[id].seal || 0]);
        const entries = page.map(id => [id,
            (R.accessible(state, id, R.AVARICE) ? 1 : 0) | (R.accessible(state, id, R.GNOSIS) ? 2 : 0)
            | (cfg.botParticipation && profitable(state, id) ? 4 : 0)]);
        if (!worker.post('seven_signs', { entries, votes, event, reset: reset && !i, restrict: cfg.restrictDungeons })) return;
    }
    run.sentDusk = dusk;
    run.sentPhase = run.phase;
    run.newMembers?.clear();
    run.epoch = worker.workerEpoch;
}

function accept({ entries, reset, restrict, votes, event }) {
    if (reset) remote = { restrict, access: new Map(), votes: new Map() };
    remote.event = event;
    entries.forEach(([id, mask], index) => {
        remote.access.set(id, mask);
        if (votes) remote.votes.set(id, { side: votes[index][0], seal: votes[index][1] });
    });
}

module.exports = { sealFor, verdict, publish, accept, routeKey, price, trainingPrice, registering, set: run => { local = run; } };
