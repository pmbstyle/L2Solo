const Config = require('./PopulationConfig');

// The physical roster can include a player character while the simulated
// roster and its persistent activity continue to belong to the bots.
const guests = new Map();

function acceptsGuests(party) {
    if (!Config.enabled || !Config.backgroundPartyEnabled || !['active', 'hot'].includes(party?.status)) return false;
    const stats = party.stats || {}, objective = stats.objective || {};
    return party.memberIds.length >= Config.partyMinSize && !stats.travel && !stats.warOperation &&
        !stats.clanOperation && !stats.pvpEncounter && !stats.raidEncounter && !stats.playerPartyTakeover &&
        !objective.fullRoster && !objective.clanGoalKey && !objective.clanOperation && !objective.opportunisticRaid &&
        objective.sourceKind !== 'raid' && !objective.raidBoss && !objective.raidBossTemplateId &&
        !objective.helpDeal && !objective.materialParty;
}

function members(party) {
    const roster = guests.get(party?.partyId);
    if (!roster || party.status !== 'hot' || !acceptsGuests(party)) return [];
    return [...roster].filter(session => session.autopilotPermissions?.joinParty &&
        session.hotBackgroundPartyId === party.partyId && !session.characterLeaving && session.actor?.fetchIsOnline());
}

function attach(party, session) {
    if (party?.status !== 'hot' || !acceptsGuests(party) || !session.playerAutopilot || !session.autopilotPermissions?.joinParty ||
        session.characterLeaving || session.hotBackgroundPartyId || !session.actor?.fetchIsOnline()) return false;
    const roster = guests.get(party.partyId) || new Set();
    if (party.memberIds.length + roster.size >= Math.min(9, Config.partyMaxSize)) return false;
    roster.add(session);
    guests.set(party.partyId, roster);
    session.hotBackgroundPartyId = party.partyId;
    return true;
}

function detach(session) {
    if (!session?.playerAutopilot || !session.hotBackgroundPartyId) return false;
    const partyId = session.hotBackgroundPartyId, roster = guests.get(partyId);
    if (!roster?.delete(session)) return false;
    if (!roster.size) guests.delete(partyId);
    session.hotBackgroundPartyId = null;
    session.backgroundPartyReturn = null;
    return true;
}

module.exports = { acceptsGuests, members, attach, detach };
