'use strict';

// C4 Lisvus fdc7e33 and Mobius 6674a607. Arrays are indexed by client IDs.
const NONE = 0, DUSK = 1, DAWN = 2;
const PREPARE = 0, COMPETE = 1, RESULTS = 2, VALIDATE = 3;
const AVARICE = 1, GNOSIS = 2, STRIFE = 3;
const sides = ['None', 'Dusk', 'Dawn'];
const seals = ['Closed', 'Avarice', 'Gnosis', 'Strife'];
const periods = ['Preparation', 'Competition', 'Results', 'Seal validation'];
const stones = [6360, 6361, 6362];
const values = [3, 5, 10];
const levels = [31, 42, 53, 64, 99];
const points = [60, 70, 100, 120, 150];
const MIN = 60000;

function settings(raw = global.options?.default?.SevenSigns || {}) {
    const flag = (key, fallback) => String(raw[key] ?? fallback).toLowerCase() === 'true';
    const number = (key, fallback, min, max) => {
        const n = Number(raw[key] ?? fallback);
        if (!Number.isInteger(n) || n < min || n > max) throw Error('Invalid SevenSigns.' + key);
        return n;
    };
    return {
        enabled: flag('enabled', true), botParticipation: flag('botParticipation', true), restrictDungeons: flag('restrictDungeons', true),
        castleRules: flag('castleRules', true),
        hour: number('changeHour', 18, 0, 23), fee: number('dawnFee', 50000, 0, 100000000),
        limit: number('maxContribution', 1000000, 10, 100000000),
        minimum: number('festivalMinPlayers', 5, 1, 9),
        rotation: number('mammonMinutes', 30, 1, 1440) * MIN,
        accelerated: number('phaseMinutes', 0, 0, 10080) * MIN
    };
}

function permanentSmith() {
    return !settings().enabled;
}

function monday(now, hour) {
    const date = new Date(now);
    date.setDate(date.getDate() - (date.getDay() + 6) % 7);
    date.setHours(hour, 0, 0, 0);
    if (+date > now) date.setDate(date.getDate() - 7);
    return +date;
}

function nextWeek(start, cfg) {
    if (cfg.accelerated) return start + cfg.accelerated;
    const date = new Date(start);
    date.setDate(date.getDate() + 7);
    date.setHours(cfg.hour, 0, 0, 0);
    return +date;
}

function initial(now, cfg) {
    const start = cfg.accelerated ? now : monday(now, cfg.hour);
    return { cycle: 1, period: PREPARE, start, next: start + pause(cfg), winner: NONE,
        owners: [0, 0, 0, 0], players: {}, records: {}, pots: {}, certificates: {}, runs: {} };
}

function pause(cfg) {
    return cfg.accelerated ? Math.min(15 * MIN, cfg.accelerated / 20) : 15 * MIN;
}

function standings(state) {
    const blank = () => ({ members: 0, votes: [0, 0, 0, 0], raw: 0, festival: 0 });
    const teams = [null, blank(), blank()];
    for (const p of Object.values(state.players)) {
        if (!p.side) continue;
        const team = teams[p.side];
        team.members++;
        team.votes[p.seal]++;
        team.raw += p.contribution;
    }
    for (const [index, record] of Object.entries(state.records)) teams[record.side].festival += points[index];
    for (const team of teams.slice(1)) {
        team.stones = Math.round(500 * team.raw / (teams[1].raw + teams[2].raw || 1));
        team.total = team.stones + team.festival;
        team.percent = team.votes.map(n => Math.round(100 * n / (team.members || 1)));
    }
    const winner = teams[1].total === teams[2].total ? NONE : teams[1].total > teams[2].total ? DUSK : DAWN;
    const owners = state.owners.map((old, seal) => {
        if (!seal || !winner) return NONE;
        return teams[winner].percent[seal] >= (old === winner ? 10 : 35) ? winner : NONE;
    });
    return { teams, winner, owners };
}

function advance(state, now, cfg) {
    while (now >= state.next) {
        if (state.period === PREPARE || state.period === RESULTS) {
            state.period++;
            state.next = nextWeek(state.start, cfg);
            continue;
        }
        state.start = state.next;
        state.next += pause(cfg);
        if (state.period === COMPETE) {
            const { winner, owners } = standings(state);
            Object.assign(state, { period: RESULTS, winner, previousOwners: [...state.owners], owners, runs: {} });
            for (const [index, record] of Object.entries(state.records)) {
                if (record.side !== winner) continue;
                const share = Math.floor(state.pots[index] / record.members.length);
                for (const id of record.members) {
                    const p = state.players[id];
                    if (p) p.bonus = (p.bonus || 0) + share;
                }
                state.pots[index] -= share * record.members.length;
            }
        } else {
            const players = {};
            for (const [id, p] of Object.entries(state.players)) {
                if (p.credit || p.bonus) players[id] = { credit: p.credit, count: p.count || 0, bonus: p.bonus || 0 };
            }
            Object.assign(state, { period: PREPARE, cycle: state.cycle + 1, winner: NONE,
                players, records: {}, best: {}, certificates: {} });
            delete state.previousOwners;
        }
    }
    return state;
}

function controls(state, seal) {
    return state.period === VALIDATE && !!state.winner && state.owners[seal] === state.winner;
}

function accessible(state, id, seal) {
    const side = state.players[id]?.side;
    if (!side) return false;
    if (state.period !== VALIDATE) return true;
    // C4 desc_9.htm explicitly permits both registered teams in a draw.
    return !state.winner || (side === state.winner && controls(state, seal));
}

function check(condition, message = 'This action is unavailable.') {
    if (!condition) throw Error(message);
}

function amount(value) {
    const n = Number(value);
    check(Number.isSafeInteger(n) && n > 0 && n <= 2147483647, 'Enter a positive whole number.');
    return n;
}

function join(state, cfg, id, side, seal, { rank, castle, certificate }) {
    check(state.period === COMPETE && !state.players[id]?.side && [1, 2].includes(side) && [1, 2, 3].includes(seal));
    check(rank >= 1, 'Complete your first class transfer.');
    const take = [];
    if (cfg.castleRules && rank >= 2) {
        check(!castle || side === DAWN, 'Castle clans and their allies must join Dawn.');
        if (!castle && side === DAWN && cfg.fee) take.push(certificate ? [6388, 1] : [57, cfg.fee]);
    }
    state.players[id] = { credit: 0, ...state.players[id], side, seal, contribution: 0 };
    return { take };
}

function canIssueCertificates(state, cfg, siege) {
    return state?.period === COMPETE && cfg.castleRules && !siege.active()
        && (state.certificates[siege.definition.id] || 0) + 10 <= 300;
}

function marketOpen(state) {
    return state.period === RESULTS || state.period === VALIDATE;
}

function cash(count) {
    return { take: [[5575, amount(count)]], give: [[57, amount(count)]] };
}

function exchange(state, cfg, id, side, action, item, count) {
    const p = state.players[id];
    check(p?.side === side && !!side);
    const won = state.period === VALIDATE && state.winner === side;
    if (action === 'claim') {
        check(won, 'Only the winners can collect rewards during seal validation.');
        const award = amount(p.credit + (p.bonus || 0));
        p.credit = p.bonus = p.count = 0;
        return { give: [[5575, award]] };
    }
    const value = values[stones.indexOf(item)];
    check(value);
    const take = [[item, amount(count)]];
    const reward = amount(value * count);
    if (action === 'convert') {
        check(won);
        return { take, give: [[5575, reward]] };
    }
    check(action === 'contribute' && state.period === COMPETE);
    check(p.contribution + reward <= cfg.limit, 'Contribution limit exceeded.');
    p.count = (p.count || 0) + Number(count);
    p.contribution += reward;
    p.credit = amount(p.credit + reward);
    return { take };
}

module.exports = { NONE, DUSK, DAWN, PREPARE, COMPETE, RESULTS, VALIDATE, AVARICE, GNOSIS, STRIFE,
    sides, seals, periods, stones, values, levels, points, MIN, settings, permanentSmith, initial, advance, standings,
    pause, nextWeek, controls, accessible, check, amount, join, exchange, cash, marketOpen, canIssueCertificates };
