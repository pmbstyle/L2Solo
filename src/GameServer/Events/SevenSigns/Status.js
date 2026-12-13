'use strict';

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
    const SendPacket = invoke('Packet/Send');
    const packet = new SendPacket(0xf5);
    packet.writeC(page).writeC(state.period);
    if (page === 2) {
        packet.writeH(1).writeC(5);
        R.points.forEach((pts, i) => {
            packet.writeC(i + 1).writeD(pts);
            for (const side of [R.DUSK, R.DAWN]) {
                const record = state.best?.[side + '-' + i];
                packet.writeD(record?.score || 0).writeC(record?.names.length || 0);
                for (const name of record?.names || []) packet.writeS(name);
            }
        });
    } else if (page === 3) {
        packet.writeC(10).writeC(35).writeC(3);
        for (let i = 1; i <= 3; i++) {
            packet.writeC(i).writeC(state.owners[i]).writeC(dusk.percent[i]).writeC(dawn.percent[i]);
        }
    } else {
        const decided = state.period >= R.RESULTS;
        const outcomeWinner = decided ? state.winner : winner;
        const outcomeOwners = decided ? state.owners : owners;
        const priorOwners = decided && Array.isArray(state.previousOwners) ? state.previousOwners : state.owners;
        packet.writeC(outcomeWinner).writeC(3);
        for (let i = 1; i <= 3; i++) {
            const kept = priorOwners[i] === outcomeWinner;
            const message = !outcomeWinner ? 1294 : outcomeOwners[i] === outcomeWinner ? kept ? 1289 : 1290 : kept ? 1291 : 1292;
            packet.writeC(i).writeC(outcomeOwners[i]).writeH(message).writeH(0);
        }
    }
    return packet.fetchBuffer();
};
