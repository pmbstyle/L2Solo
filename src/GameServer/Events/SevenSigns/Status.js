'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');
const R = require('./Rules');

module.exports = function status(state, id, page) {
    const response = invoke('GameServer/Network/Response');
    if (!state) return response.ssqStatus();
    const p = state.players[id] || {};
    const { teams, winner, owners } = R.standings(state);
    const [, dusk, dawn] = teams;
    const total = dusk.total + dawn.total;
    if (page === 1) {
        const duskPercent = total ? Math.round(100 * dusk.total / total) : 50;
        return response.ssqStatus({
            period: state.period, cycle: state.cycle, periodMessage: [1183, 1176, 1184, 1177][state.period],
            remainingMessage: new Date(state.next).toDateString() === new Date().toDateString() ? 1287 : 1286,
            playerCabal: p.side, playerSeal: p.seal, playerStoneContrib: p.count, playerAdenaCollect: (p.credit || 0) + (p.bonus || 0),
            duskStoneScore: dusk.stones, duskFestivalScore: dusk.festival, duskTotalScore: dusk.total, duskPercent,
            dawnStoneScore: dawn.stones, dawnFestivalScore: dawn.festival, dawnTotalScore: dawn.total, dawnPercent: 100 - duskPercent
        });
    }
    if (page === 2) {
        const points = Int32Array.from(R.points);
        const scores = new Int32Array(10);
        const nameCounts = new Uint8Array(10);
        const names = [];
        for (let i = 0; i < 5; i += 1) {
            const sides = [R.DUSK, R.DAWN];
            for (let s = 0; s < 2; s += 1) {
                const slot = i * 2 + s;
                const record = state.best?.[sides[s] + '-' + i];
                scores[slot] = Number(record?.score) || 0;
                const recNames = Array.isArray(record?.names) ? record.names : [];
                const count = Math.min(recNames.length, 255);
                nameCounts[slot] = count;
                for (let k = 0; k < count; k += 1) names.push(String(recNames[k]));
            }
        }
        return C4ProtocolNative.encodeSsqStatusPage2(state.period, points, scores, nameCounts, names);
    }
    if (page === 3) {
        const sealOwners = new Int32Array([state.owners[1] || 0, state.owners[2] || 0, state.owners[3] || 0]);
        const duskPct = new Int32Array([dusk.percent[1] || 0, dusk.percent[2] || 0, dusk.percent[3] || 0]);
        const dawnPct = new Int32Array([dawn.percent[1] || 0, dawn.percent[2] || 0, dawn.percent[3] || 0]);
        return C4ProtocolNative.encodeSsqStatusPage3(state.period, sealOwners, duskPct, dawnPct);
    }
    const decided = state.period >= R.RESULTS;
    const outcomeWinner = decided ? state.winner : winner;
    const outcomeOwners = decided ? state.owners : owners;
    const priorOwners = decided && Array.isArray(state.previousOwners) ? state.previousOwners : state.owners;
    const sealOwners = new Int32Array(3);
    const sealMessages = new Int32Array(3);
    for (let i = 1; i <= 3; i += 1) {
        const kept = priorOwners[i] === outcomeWinner;
        const message = !outcomeWinner ? 1294 : outcomeOwners[i] === outcomeWinner ? kept ? 1289 : 1290 : kept ? 1291 : 1292;
        sealOwners[i - 1] = Number(outcomeOwners[i]) || 0;
        sealMessages[i - 1] = message;
    }
    return C4ProtocolNative.encodeSsqStatusPage4(page, state.period, outcomeWinner, sealOwners, sealMessages);
};
