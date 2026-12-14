'use strict';
const Config = require('./PopulationConfig');
const PvpAggression = require('../../Social/PvpAggression');
const TendencyRoll = require('../AI/TendencyRoll');
const Situations = require('../Situations');
const Trace = require('../DecisionTrace');

const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botEnemyMetPlayer',
    'botEnemyMetMeet',
    'botEnemyMetEventKey',
    'botEnemyMetHotCommand'
]);
const addon = loadNative();
const defaultRoll = TendencyRoll.roll;

const MAX_STANDING = 36;
const partyIdOf = state => state?.party?.partyId || state?.partyId || null;
const identity = state => ({ id: Number(state.characterId), clanId: Number(state.stats?.clanId || 0), partyId: partyIdOf(state) });

function available(state, at) {
    return state?.phase === 'cold' && (state.activity === 'hunting' || state.activity === 'grouped') && Number(state.vitals?.hp) > 0
        && Boolean(state.spotId) && !state.stats?.travel && !state.stats?.coldCompetition?.wait
        && !state.stats?.supplyErrand && !state.stats?.warehouseWorkflow && !state.stats?.marketReturn
        && !(Number(state.stats?.pvpEncounter?.expiresAt || 0) > at);
}

function mayStart(state, wars) {
    return wars?.hasMutual?.(Number(state?.stats?.clanId || 0)) === true || !(Number(state?.stats?.karma || 0) > 0);
}

const takesPart = (state, at) => state?.phase === 'hot' || available(state, at);

function packBot(state, memory) {
    const id = Number(state.characterId), clanId = Number(state.stats?.clanId || 0), partyId = partyIdOf(state);
    const ids = memory.views?.get(id)?.characterIds;
    return {
        characterId: id, phase: String(state.phase || ''), activity: String(state.activity || ''),
        hp: Number(state.vitals?.hp || 0), hasSpotId: Boolean(state.spotId),
        hasTravel: Boolean(state.stats?.travel), hasWait: Boolean(state.stats?.coldCompetition?.wait),
        hasSupplyErrand: Boolean(state.stats?.supplyErrand), hasWarehouseWorkflow: Boolean(state.stats?.warehouseWorkflow),
        hasMarketReturn: Boolean(state.stats?.marketReturn), pvpExpiresAt: Number(state.stats?.pvpEncounter?.expiresAt || 0),
        clanId, partyId: partyId ? String(partyId) : undefined,
        karma: Number(state.stats?.karma || 0), flagUntil: Number(state.stats?.coldPvp?.flagUntil || 0),
        hasMutualWar: memory.clanWars?.hasMutual?.(clanId) === true,
        rememberedIds: ids ? Array.from(ids, Number) : []
    };
}

function meet({ arriving = [], standing = [], spotId, at, step, memory, personaFor }) {
    if (!arriving.length || !standing.length) return null;
    const eligibleArriving = arriving.filter(s => takesPart(s, at));
    if (!eligibleArriving.length) return null;
    const eligibleStanding = standing.filter(s => takesPart(s, at));
    if (!eligibleStanding.length) return null;
    const pick = (isArr, idx) => (isArr ? eligibleArriving[idx] : eligibleStanding[idx]);
    const wars = memory.clanWars;
    const out = addon.botEnemyMetMeet(
        eligibleArriving.map(s => packBot(s, memory)), eligibleStanding.map(s => packBot(s, memory)),
        String(spotId), Number(at), Number(step),
        PvpAggression.normalize(Config.pvpAggression),
        wars ? (c1, c2) => wars.between?.(c1, c2)?.mutual === true : undefined,
        (hArr, hIdx, pArr, pIdx) => {
            const r = memory.assess(identity(pick(hArr, hIdx)), identity(pick(pArr, pIdx)), {}, at);
            const p = r?.personal, e = r?.effective;
            return [
                Boolean(r?.ready), String(r?.affiliation || 'stranger'),
                Boolean(p), Number(p?.affinity || 0), Number(p?.trust || 0), Number(p?.hostility || 0), Number(p?.fear || 0),
                Boolean(e), Number(e?.affinity || 0), Number(e?.trust || 0), Number(e?.hostility || 0), Number(e?.fear || 0),
                String(r?.clanSocial?.selfDiscipline?.stage || ''), r?.war?.mutual === true,
                Number(r?.sourceClanId || 0), Number(r?.targetClanId || 0)
            ];
        },
        (hArr, hIdx) => {
            const p = personaFor(pick(hArr, hIdx));
            if (!p) return null;
            const t = p.traits || {};
            return [t.sociability ?? undefined, t.commitment ?? undefined, t.caution ?? undefined,
                t.ambition ?? undefined, t.assertiveness ?? undefined, t.empathy ?? undefined, t.resilience ?? undefined];
        },
        TendencyRoll.roll === defaultRoll ? undefined : (...parts) => TendencyRoll.roll(...parts)
    );
    if (Trace.on()) {
        for (const t of out.traces) {
            Trace.record({ kind: 'raise', name: 'enemy_met', spot: spotId == null ? undefined : String(spotId),
                bot: t.holderId, target: t.peerId, reason: t.reason, outcome: t.outcome });
        }
    }
    for (const note of out.notes) Situations.note(note);
    if (!out.meeting) return null;
    const m = out.meeting;
    return { meeting: { holder: pick(m.holderIsArriving, m.holderIdx), peer: pick(m.peerIsArriving, m.peerIdx), reason: m.reason, roll: m.roll, chance: m.chance }, kind: m.kind };
}

function coldEvent({ meeting, spotId, at, step, partyOf, memoryRevision }) {
    const participant = state => {
        const party = partyIdOf(state) ? partyOf(Number(state.characterId)) : null;
        return { id: Number(state.characterId), name: state.name, partyId: party?.partyId || null, size: party?.memberIds?.length || 1,
            partyRevision: party?.revision, revision: Number(state.simulation?.revision || 0), memoryRevision: memoryRevision(Number(state.characterId)) };
    };
    return { key: addon.botEnemyMetEventKey(String(spotId), Number(meeting.holder.characterId), Number(meeting.peer.characterId), Number(step)), at,
        action: meeting.reason, reason: meeting.reason, spotId, npcId: 0, contextVersion: 1, pvpIntent: true,
        revengeRoll: meeting.roll, chance: meeting.chance, actor: participant(meeting.holder), peer: participant(meeting.peer) };
}

function hotCommand({ meeting, spotId, at, step }) {
    return addon.botEnemyMetHotCommand(String(spotId), Number(at), Number(step), String(meeting.reason),
        Number(meeting.holder.characterId), Number(meeting.peer.characterId), Number(meeting.roll), Number(meeting.chance));
}

function player({ botId, playerId, stay, social }) {
    const rollFn = TendencyRoll.roll === defaultRoll ? undefined : (...parts) => TendencyRoll.roll(...parts);
    return addon.botEnemyMetPlayer(Number(botId), Number(playerId), Number(stay) || 0, Number(social?.chance || 0), String(social?.reason || ''), rollFn) ?? null;
}

module.exports = { meet, coldEvent, hotCommand, player, available, mayStart, MAX_STANDING };
