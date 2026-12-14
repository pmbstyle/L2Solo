const Config = require('../../Clan/ClanSimulationConfig');
const Risk = require('./SpotRiskPolicy');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPopClanEqPtyAbandonedRaid', 'botPopClanEqPtyAllowed',
    'botPopClanEqPtyNeedsReview', 'botPopClanEqPtyRecordOutcomePrep'
])();
let templates, levels = new Map();

const packHuntBackoffs = member => (member?.stats?.clanHuntBackoffs || []).map(e => ({
    spotId: String(e.spotId), untilStep: Number(e.untilStep), startedAt: Number(e.startedAt)
}));
const packSpotBackoffs = party => (party?.stats?.partySpotRisk?.spotBackoffs || []).map(e => ({
    spotId: String(e?.spotId || ''), deaths: Number(e?.deaths || 0), attempts: Number(e?.attempts || 0)
}));
const packMember = member => ({ level: Number(member?.level || 0), stepCount: Number(member?.stats?.stepCount || 0), huntBackoffs: packHuntBackoffs(member) });
const isRaidObj = objective => objective?.sourceKind === 'raid' || objective?.raidBoss === true;
const maxRaidLvl = (objective, level) => (isRaidObj(objective) && level ? require('../../RaidBoss/GrandBossRules').maxLevel(objective, level + 8) : Infinity);

function sourceLevel(objective) {
    const Data = invoke('GameServer/DataCache');
    if (templates !== Data.npcs) {
        templates = Data.npcs;
        levels = new Map((templates || []).map(npc => [Number(npc.selfId), Number(npc.template?.level || 0)]));
    }
    const npcId = Number(objective?.raidBossTemplateId || objective?.npcId || 0);
    return levels.get(npcId) || Number(objective?.sourceLevel || 0);
}
function raidLevelAllowed(member, objective) {
    if (!isRaidObj(objective)) return true;
    const level = sourceLevel(objective);
    return !level || Number(member?.level || 0) <= require('../../RaidBoss/GrandBossRules').maxLevel(objective, level + 8);
}
function applies(objective) {
    return objective?.clanOperation === 'equipment' && Number(objective.clanId) > 0;
}
function abandonedRaid(party) {
    const objective = party?.stats?.objective, enc = party?.stats?.raidEncounter;
    return isRaidObj(objective) && addon.botPopClanEqPtyAbandonedRaid(
        String(party?.spotId || ''), String(objective?.spotId || ''), true,
        packSpotBackoffs(party), Number(enc?.hp || 0), Number(enc?.maxHp || enc?.encounter?.mob?.maxHp || 0)
    );
}
function allowed(member, objective) {
    const isRaid = isRaidObj(objective);
    if (!isRaid && !applies(objective)) return true;
    const level = sourceLevel(objective);
    return addon.botPopClanEqPtyAllowed(
        packMember(member), String(objective?.spotId), objective?.clanOperation == null ? undefined : String(objective.clanOperation),
        Number(objective?.clanId), isRaid, level, maxRaidLvl(objective, level), Config.operationMaxTargetLevelGap
    );
}
function canSpoil(member) {
    const skills = invoke('GameServer/Clan/ClanCandidateCapabilities').learnedSkills(member);
    return [254, 42].every(id => skills.some(skill => Number(skill.selfId) === id && Number(skill.level) > 0));
}
function spoilProvidersFor(members) {
    return members.filter(canSpoil).map(member => ({ level: Number(member.level), stats: {
        stepCount: member.stats?.stepCount, clanHuntBackoffs: member.stats?.clanHuntBackoffs || []
    } }));
}
function spoilSourceAllowed(providers, source) {
    return source.kind !== 'spoil' || providers.some(member => allowed(member, { ...source, clanOperation: 'equipment', clanId: 1 }));
}
function needsReview(party, members) {
    const objective = party?.stats?.objective, enc = party?.stats?.raidEncounter;
    if (enc?.status === 'failed') return true;
    const isRaid = isRaidObj(objective), level = members.length && (isRaid || applies(objective)) ? sourceLevel(objective) : 0;
    return addon.botPopClanEqPtyNeedsReview({
        raidFailed: enc?.status === 'failed',
        raidActiveOrPrep: ['preparing', 'ready'].includes(party?.stats?.raidPreparation?.status) || enc?.status === 'active',
        partySpotId: String(party?.spotId || ''), objSpotId: String(objective?.spotId),
        objClanOp: objective?.clanOperation == null ? undefined : String(objective.clanOperation),
        objClanId: Number(objective?.clanId), isRaid, sourceLevel: level, grandBossMaxLevel: maxRaidLvl(objective, level),
        maxTargetLevelGap: Config.operationMaxTargetLevelGap, spotBackoffs: packSpotBackoffs(party),
        hp: Number(enc?.hp || 0), maxHp: Number(enc?.maxHp || enc?.encounter?.mob?.maxHp || 0), members: members.map(packMember)
    });
}
function recordOutcome(state, result, objective, timestamp) {
    if (!applies(objective) || !Number(result.debug?.fights) || isRaidObj(objective)) return result;
    const spotId = result.debug.spotId || objective.spotId;
    const prep = addon.botPopClanEqPtyRecordOutcomePrep({
        objClanOp: objective?.clanOperation == null ? undefined : String(objective.clanOperation),
        objClanId: Number(objective?.clanId), isRaid: false, fights: Number(result.debug.fights),
        afterDeaths: Number(result.patch?.deathCount ?? state.stats?.deaths ?? 0),
        beforeDeaths: Number(state.stats?.deaths ?? state.deathCount ?? 0),
        spotId: String(spotId), stepCount: Number(state.stats?.stepCount || 0),
        enteredAt: Number(state.stats?.clanHuntRisk?.enteredAt || 0), huntBackoffs: packHuntBackoffs(state)
    });
    if (!prep.shouldRecord) return result;
    const risk = Risk.recordResolve(prep.resetPreviousRisk ? {} : state.stats?.clanHuntRisk || {}, {
        spotId, timestamp, fights: result.debug.fights, wins: result.debug.wins, deaths: prep.deaths
    });
    const projected = { spotId, stats: { spotRisk: risk, spotBackoffs: state.stats?.clanHuntBackoffs || [], stepCount: Risk.stepCount(state) } };
    const backoff = Risk.backoffForStates([projected], spotId, timestamp);
    const remembered = backoff ? Risk.withBackoff(projected, backoff, timestamp) : projected;
    return { ...result, patch: { ...result.patch, stats: { ...result.patch?.stats,
        clanHuntRisk: risk, clanHuntBackoffs: remembered.stats.spotBackoffs } } };
}
module.exports = { sourceLevel, raidLevelAllowed, applies, abandonedRaid, allowed, canSpoil, spoilProvidersFor,
    spoilSourceAllowed, needsReview, recordOutcome };
