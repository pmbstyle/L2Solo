'use strict';

const Event = require('./index');
const R = require('./Rules');
const Policy = require('./BotPolicy');
const Errands = require('../../Bot/Population/BotErrands');
const InventoryLimits = require('../../Inventory/InventoryLimits');
const { isBotAccount } = require('../../AfkTrade/BoardRules');
const FailureLog = require('../../../FailureLog');

const life = () => invoke('GameServer/Bot/Population/BotLifeState');
const coordinator = () => invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
const busy = [...Errands.COLD_CLAIM, 'mammonReturn', 'pvpEncounter', 'tradeMeeting', 'siegeParty'];

function available(bot) {
    return bot?.phase === 'cold' && isBotAccount(bot.accountName) && bot.level >= 20
        && ['hunting', 'resting', 'grouped', 'shopping'].includes(bot.activity)
        && !bot.incomingPending && !bot.stats?.karma && !Errands.busyWith(bot, busy);
}

function bagSlots(bag) {
    return Object.values(bag || {}).reduce((sum, i) => sum + (i.stackable ? Number(i.amount > 0) : Number(i.amount || 0)), 0);
}

function order(state, cfg, bot, bag, now) {
    return Policy.order(state, cfg, {
        id: bot.characterId, account: bot.accountName, classId: bot.stats.classId, clanId: bot.stats.clanId,
        slots: bagSlots(bag), capacity: InventoryLimits.forState(bot),
        count: id => Number(bag[id]?.amount || 0)
    }, now);
}

function visit(state, cfg, now, row, bag) {
    const bot = life().cachedState(row.characterId);
    if (!available(bot) || bot.accountName !== row.accountName || row.simulationRevision !== bot.simulation.revision
        || row.activity !== bot.activity) return;
    const offer = order(state, cfg, bot, bag, now);
    if (!offer) return;
    const touched = new Set();
    for (const [id, n] of offer.take) {
        if (!bag[id] || bag[id].amount < n || bag[id].equipped || id === 57 && row.adena !== bag[id].amount) return;
        bag[id].amount -= n;
        touched.add(id);
    }
    for (const [id, n] of offer.give) {
        if (id === 57 && row.adena !== (bag[id]?.amount || 0)) return;
        if (!bag[id]) {
            if (bagSlots(bag) >= InventoryLimits.forState(bot)) return;
            bag[id] = life().inventorySummaryFromItems([{ selfId: id, amount: n }])[id];
        } else bag[id].amount += n;
        touched.add(id);
    }
    if (offer.participant) state.players[row.characterId] = offer.participant;
    return touched;
}

async function settle(run, ids, worker) {
    const leases = new Map();
    try {
        await Promise.all([...new Set(ids)].map(async id => {
            const lease = await worker.fenceBot(id);
            if (lease.ok) leases.set(id, lease);
        }));
        if (!leases.size || Event.current() !== run) return;
        const plan = await Event.transact(run, (state, cfg, now) => ({
            visit: (row, bag) => visit(state, cfg, now, row, bag)
        }), null, null, [...leases.keys()]);
        for (const row of plan.updated) life().acceptNewerLifecycleRow(row);
    } finally {
        for (const [id, lease] of leases) worker.releaseFence(id, undefined, lease);
    }
}

// Walk the population once per sweep in bounded chunks. The worker can
// finish its current step before the transaction rechecks the saved row.
function schedule(run, now) {
    const { state, cfg } = run;
    const worker = coordinator();
    // World startup precedes lifecycle repairs, market recovery and the worker.
    if (!worker.ready || worker.stopping) return;
    require('./Ground').publish(run, worker);
    if (!cfg.botParticipation || run.pending || ![R.COMPETE, R.VALIDATE].includes(state.period)) return;
    const phase = run.phase;
    if (phase !== run.sweepPhase || !run.queue?.length) {
        if (phase === run.sweepPhase && now < run.retry) return;
        run.sweepPhase = phase;
        // pop() serves members already in a dungeon first.
        const first = [], rest = [], ground = require('./Ground');
        for (const bot of life().populationSeedStates().filter(available)) {
            (bot.party?.partyId && ground.sealFor({ id: bot.spotId }) ? first : rest).push(bot.characterId);
        }
        run.queue = rest.concat(first);
        run.retry = run.queue.length ? now + (cfg.accelerated ? 5000 : 30000) : now;
    }
    const ids = [];
    for (let n = 0; n < 256 && run.queue.length && ids.length < 16; n++) {
        const id = run.queue.pop();
        const bot = life().cachedState(id);
        if (!available(bot) || worker.isFenced(id)) continue;
        if (order(state, cfg, bot, bot.inventory, now)) ids.push(id);
    }
    if (!ids.length) return;
    run.pending = settle(run, ids, worker).catch(error => {
        if (Event.current() === run) FailureLog.note('seven_signs.cold', error);
    }).finally(() => { run.pending = null; });
}

module.exports = { schedule, settle };
