const BotPersona = invoke('GameServer/Bot/AI/BotPersona');
const PartyAffinity = invoke('GameServer/Bot/Population/BackgroundPartyAffinity');
const PartyRequestPlanner = require('./PartyRequestPlanner');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPopPersonaPtyBaseScore', 'botPopPersonaPtyBackgroundIntent', 'botPopPersonaPtyPreference'
])();

function baseScore(persona) {
    const t = persona.traits;
    return addon.botPopPersonaPtyBaseScore(
        String(persona.primaryDrive || ''), Number(t.sociability), Number(t.commitment), Number(t.empathy)
    );
}

function backgroundIntent(state = {}) {
    const persona = BotPersona.of(state);
    if (!persona) return { accept: true, reason: 'no_persona', score: null, persona: null };
    const t = persona.traits, bond = Object.values(state.stats?.partyHistory || {}).some(e => Number(e?.runs || 0) >= 3);
    const seed2 = state.stats?.partyRequest?.requestedAt || state.spotId || state.updatedAt;
    const res = addon.botPopPersonaPtyBackgroundIntent({
        drive: String(persona.primaryDrive || ''),
        sociability: Number(t.sociability), commitment: Number(t.commitment), empathy: Number(t.empathy),
        goalRequired: state.activity === 'party_wait' || state.stats?.partyRequest?.priority === 'required',
        seeksParty: Boolean(PartyRequestPlanner.seeksParty(state)),
        seeksProgress: Boolean(PartyRequestPlanner.seeksProgress(state)),
        progressReason: PartyRequestPlanner.PARTY_PROGRESS,
        establishedBond: bond,
        charIdPart: state.characterId == null ? undefined : String(state.characterId),
        seedPart: seed2 == null ? undefined : String(seed2)
    });
    return { accept: res.accept, reason: res.reason, score: res.score, persona };
}

function preference(state, peers = [], coverage = {}) {
    const persona = BotPersona.of(state);
    if (!persona) return { score: 0, reasons: [] };
    const t = persona.traits;
    const res = addon.botPopPersonaPtyPreference({
        sociability: Number(t.sociability), commitment: Number(t.commitment),
        caution: Number(t.caution), ambition: Number(t.ambition), empathy: Number(t.empathy),
        familiarity: Number(PartyAffinity.affinity(state, peers)),
        tankCount: Number(coverage.tank || 0), healerCount: Number(coverage.healer || 0), bufferCount: Number(coverage.buffer || 0)
    });
    return { score: res.score, reasons: res.reasons, persona };
}

module.exports = { baseScore, backgroundIntent, preference };
