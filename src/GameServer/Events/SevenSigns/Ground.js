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

// Only send the worker admission bits, never the event ledger. The first
// page replaces the previous snapshot, including after a worker restart.
function publish(run, worker) {
    if (!worker.ready) return;
    const { state, cfg } = run;
    const reset = run.sentPhase !== run.phase || run.epoch !== worker.workerEpoch;
    if (!reset && !run.newMembers?.size) return;
    const ids = reset ? Object.keys(state.players).map(Number) : [...run.newMembers];
    for (let i = 0; i < ids.length || !i; i += 4096) {
        const entries = ids.slice(i, i + 4096).map(id => [id,
            (R.accessible(state, id, R.AVARICE) ? 1 : 0) | (R.accessible(state, id, R.GNOSIS) ? 2 : 0)
            | (cfg.botParticipation && profitable(state, id) ? 4 : 0)]);
        if (!worker.post('seven_signs', { entries, reset: reset && !i, restrict: cfg.restrictDungeons })) return;
    }
    run.sentPhase = run.phase;
    run.newMembers?.clear();
    run.epoch = worker.workerEpoch;
}

function accept({ entries, reset, restrict }) {
    if (reset) remote = { restrict, access: new Map() };
    for (const [id, mask] of entries) remote.access.set(id, mask);
}

module.exports = { sealFor, verdict, publish, accept, set: run => { local = run; } };
