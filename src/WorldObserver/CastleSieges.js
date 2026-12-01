const Runtime = require('../GameServer/Siege/Runtime');
const Rules = require('../GameServer/Siege/Rules');

const registrationSides = new Set(['attacker', 'defender', 'pending']);

function roster(siege, active, clan) {
    const { state } = siege;
    const clanIds = new Set(Object.keys(state.registrations).map(Number));
    if (active) {
        if (state.owner) clanIds.add(state.owner);
        for (const id of state.battle.formerOwners) clanIds.add(id);
    }

    const entries = [];
    for (const id of clanIds) {
        const registeredSide = state.registrations[id];
        const side = active ? Rules.side(state, id) ?? registeredSide : registeredSide;
        if (!registrationSides.has(side)) continue;
        const identity = clan(id);
        if (active && (!identity.name || (side === 'attacker' && siege.ownsAnotherCastle(id)))) continue;
        entries.push({ ...identity, side });
    }
    return entries;
}

function snapshot() {
    const serverTime = Date.now();
    const income = new Map(Runtime.taxIncome24h(serverTime).map(row => [row.castleId, row.amount]));
    const clans = invoke('GameServer/Clan/ClanService');
    const clan = id => ({ id, name: clans.findById(id)?.name || null });
    const castles = [];

    for (const { id, name } of Rules.CASTLES) {
        const siege = Runtime.battlefield(id);
        if (!siege) continue;
        const { owner, residence } = siege.state;
        const { startsAt, endsAt, nextSiegeAt, active, registrationOpen } = siege.schedule();
        castles.push({
            id, name, startsAt, endsAt, nextSiegeAt, active, registrationOpen,
            owner: owner ? clan(owner) : null,
            taxRate: owner ? residence?.tax ?? 0 : 0,
            treasury: owner ? residence?.treasury ?? 0 : 0,
            taxIncome24h: income.get(id) || 0,
            registrations: roster(siege, active, clan)
        });
    }

    castles.sort((a, b) => Number(b.active) - Number(a.active) || a.startsAt - b.startsAt || a.id - b.id);
    return { enabled: castles.length > 0, serverTime, castles };
}

module.exports = { snapshot };
