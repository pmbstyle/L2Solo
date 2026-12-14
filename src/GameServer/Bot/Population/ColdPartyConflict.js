'use strict';
const Validation = require('./ColdCompetitionValidation');
const InventorySummary = require('./InventorySummary');
const Episode = require('./ColdCompetitionEpisode');
const EncounterBudget = require('./PvpEncounterBudget');
const Journal = require('../../../PvpJournal');
const BotPvpMemory = require('../AI/BotPvpMemory');
const BotErrands = require('./BotErrands');
const ColdClock = require('./ColdClock');
const Config = require('./PopulationConfig');
const { seeded } = require('../AI/TendencyRoll');
const { coldPair } = require('../../Social/PvpAggression');
const EnemyMet = require('./EnemyMet');
const ColdPvpResolver = require('./ColdPvpResolver');
const RelationshipContext = require('../../Social/RelationshipContext');
const ClanSocialEvidence = require('../../Clan/ClanSocialEvidence');

const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botPartyConflictReaction',
    'botPartyConflictSelectRoles',
    'botPartyConflictNearby',
    'botPartyConflictRevengeAllowed',
    'botPartyConflictScoreAndPlan',
    'botPartyConflictBuildEvents'
]);
const addon = loadNative();
const partyIdOf = state => state?.party?.partyId || state?.partyId || null;
const packTraits = p => { const t = p?.traits || {}; return { sociability: t.sociability ?? undefined, commitment: t.commitment ?? undefined, caution: t.caution ?? undefined, ambition: t.ambition ?? undefined, assertiveness: t.assertiveness ?? undefined, empathy: t.empathy ?? undefined, resilience: t.resilience ?? undefined }; };
const packRel = rel => { const f = rel?.effective || rel?.personal; return { ready: Boolean(rel?.ready), affinity: Number(f?.affinity || 0), trust: Number(f?.trust || 0), hostility: Number(f?.hostility || 0), affiliation: String(rel?.affiliation || 'stranger'), individualDisciplineStage: String(rel?.clanSocial?.individual?.discipline?.stage || '') }; };
const coord = s => ({ x: Number(s.loc?.locX), y: Number(s.loc?.locY), z: Number(s.loc?.locZ) });
const aggressionOf = () => (Config.pvpAggression == null ? 0.5 : Number(Config.pvpAggression));

function reaction(state, principal, opponent, memory, personaFor, rng, now) {
    const tp = memory.assess({ id: state.characterId }, { id: principal.characterId }, {}, now);
    const to = memory.assess({ id: state.characterId }, { id: opponent.characterId }, {}, now);
    return addon.botPartyConflictReaction(packTraits(personaFor(state)), packRel(tp), packRel(to), state.canParticipate !== false, rng);
}

async function apply({ event, life, owner, memory, parties, personaFor, participantAllowed,
    contestContextAllowed, onState, now, waitMs, pvpEnabled = () => false,
    incrementalPvp = false, resume = null, onEncounter = () => {}, rng = seeded(event.key) }) {
    if (!parties) return { ok: false, reason: 'party_conflicts_unavailable' };
    const timestamp = now();
    const war = (resume?.reason || event.action) === 'clan_war';
    const revenge = war || (resume?.reason || event.action) === 'revenge';
    const sides = [];
    for (const participant of [event.actor, event.peer]) {
        const principal = life.cachedState(participant.id);
        const validation = { resume, revenge, at: timestamp, memory, participantAllowed, contestContextAllowed };
        const principalFailure = Validation.principal(principal, participant, memory);
        if (principalFailure) return principalFailure;
        const party = participant.partyId ? parties.find(participant.partyId) : null;
        const partyFailure = Validation.party(party, participant, event, { ...validation, leader: party ? life.cachedState(party.leaderId) : null });
        if (partyFailure) return partyFailure;
        const memberIds = party ? party.memberIds : [participant.id];
        const members = memberIds.map(id => life.cachedState(id));
        for (let i = 0; i < members.length; i++) {
            const failure = Validation.member(members[i], memberIds[i], participant, event, { ...validation, party });
            if (failure) return failure;
        }
        sides.push({ principal, party, members });
    }
    const states = sides.flatMap(side => side.members);
    if (new Set(states.map(s => s.characterId)).size !== states.length || states.length > 18) return { ok: false, reason: 'overlapping_sides' };
    const nearby = (a, b) => addon.botPartyConflictNearby(Number(a.loc?.locX), Number(a.loc?.locY), Number(a.loc?.locZ), Number(b.loc?.locX), Number(b.loc?.locY), Number(b.loc?.locZ));
    const checkRevenge = () => {
        if (war) return memory.assess({ id: sides[0].principal.characterId }, { id: sides[1].principal.characterId }, {}, timestamp).war?.mutual === true;
        if (!revenge || resume) return true;
        const [a, b] = sides.map(s => s.principal), curNow = now();
        const relation = memory.assess({ id: a.characterId, clanId: Number(a.stats?.clanId || 0), partyId: partyIdOf(a) }, { id: b.characterId, clanId: Number(b.stats?.clanId || 0), partyId: partyIdOf(b) }, {}, curNow);
        const st = coldPair(a, b, curNow, relation.war?.mutual === true), rp = relation?.personal, re = relation?.effective;
        return addon.botPartyConflictRevengeAllowed({
            war: false, revenge: true, hasResume: false, warMutual: false,
            relationReady: Boolean(relation?.ready), relationAffiliation: String(relation?.affiliation || 'stranger'),
            hasPersonal: Boolean(rp), personalAffinity: Number(rp?.affinity), personalTrust: Number(rp?.trust), personalHostility: Number(rp?.hostility), personalFear: Number(rp?.fear),
            hasEffective: Boolean(re), effectiveAffinity: Number(re?.affinity), effectiveTrust: Number(re?.trust), effectiveHostility: Number(re?.hostility), effectiveFear: Number(re?.fear),
            selfDisciplineStage: String(relation?.clanSocial?.selfDiscipline?.stage || ''), relationWarMutual: relation?.war?.mutual === true,
            traits: packTraits(personaFor(a)), ownKarma: Number(st.ownKarma || 0), targetKarma: Number(st.targetKarma || 0), targetFlagged: Boolean(st.targetFlagged),
            pvpAggression: aggressionOf(), revengeRoll: Number(event.revengeRoll),
            allAvailable: states.every(s => EnemyMet.available(s, now())), side0MayStart: sides[0].members.every(s => EnemyMet.mayStart(s, memory.clanWars)),
            sameSpot: a.spotId === b.spotId, side0Principal: coord(a), side0Members: sides[0].members.map(coord), side1Principal: coord(b), side1Members: sides[1].members.map(coord)
        });
    };
    if (!checkRevenge()) return { ok: false, reason: 'revenge_no_longer_wanted' };
    if (resume && (!ColdPvpResolver.allowed(sides, war) || (resume.materialized
        && (!nearby(sides[0].principal, sides[1].principal) || sides.some(side => side.members.some(s => !nearby(s, side.principal))))))) {
        return { ok: false, reason: 'encounter_separated_or_protected' };
    }
    const selection = resume ? { roles: new Map(resume.roles), deescalated: false } : (() => {
        const sel = addon.botPartyConflictSelectRoles(
            sides.map(side => ({ principalId: side.principal.characterId, partyLeaderId: side.party ? side.party.leaderId : undefined, memberIds: side.members.map(m => m.characterId) })),
            war,
            (sideIdx, memberId) => {
                if (war) return [memory.assess({ id: memberId }, { id: sides[1 - sideIdx].principal.characterId }, {}, timestamp).war?.mutual === true];
                const state = sides[sideIdx].members.find(m => m.characterId === memberId);
                const tp = memory.assess({ id: memberId }, { id: sides[sideIdx].principal.characterId }, {}, timestamp);
                const to = memory.assess({ id: memberId }, { id: sides[1 - sideIdx].principal.characterId }, {}, timestamp);
                const t = personaFor(state)?.traits || {}, tf = tp?.effective || tp?.personal, of = to?.effective || to?.personal;
                return [
                    t.sociability ?? undefined, t.commitment ?? undefined, t.caution ?? undefined, t.ambition ?? undefined,
                    t.assertiveness ?? undefined, t.empathy ?? undefined, t.resilience ?? undefined,
                    Boolean(tp?.ready), Number(tf?.affinity || 0), Number(tf?.trust || 0), Number(tf?.hostility || 0),
                    String(tp?.affiliation || 'stranger'), String(tp?.clanSocial?.individual?.discipline?.stage || ''),
                    Boolean(to?.ready), Number(of?.affinity || 0), Number(of?.trust || 0), Number(of?.hostility || 0),
                    state.canParticipate !== false
                ];
            },
            rng
        );
        return { roles: new Map(sel.roles.map(r => [r.id, r.role])), deescalated: sel.deescalated };
    })();
    const { roles, deescalated } = selection;
    const step = incrementalPvp ? { resuming: !!resume, seen: resume?.seen || [], until: timestamp,
        expiresAt: resume?.expiresAt || timestamp + EncounterBudget.INITIAL_MS,
        maxActions: Math.max(0, EncounterBudget.MAX_ACTIONS - (resume?.actions || 0)) } : null;
    const willing = event.willing || [];
    const combatAt = resume ? Math.max(resume.stepAt, timestamp - 1000) : timestamp;
    const pvp = !deescalated && event.pvpIntent === true && pvpEnabled()
        ? ColdPvpResolver.resolve({ sides, roles, timestamp: combatAt, rng, personaFor, step, openingSide: revenge ? 0 : 1, key: event.key, wars: memory.clanWars, war }) : null;
    if (revenge && !pvp?.started) return { ok: false, reason: deescalated ? 'revenge_deescalated' : pvp?.reason || 'pvp_disabled' };
    const encounterSides = sides.map(s => ({ principalId: s.principal.characterId, memberIds: s.members.map(m => m.characterId), partyId: s.party?.partyId || null }));
    const pvpParticipants = pvp?.started ? BotPvpMemory.coldParticipants(resume, pvp) : [];
    const encounter = pvp?.ongoing ? EncounterBudget.extend({ key: event.key, startedAt: resume?.startedAt || timestamp,
        expiresAt: step.expiresAt, stepAt: timestamp, sequence: (resume?.sequence || 0) + 1, actions: (resume?.actions || 0) + pvp.actions,
        extensions: Number(resume?.extensions || 0), materialized: resume?.materialized === true,
        ...(revenge ? { reason: war ? 'clan_war' : 'revenge' } : {}), spotId: event.spotId, npcId: event.npcId,
        sides: encounterSides, pvpParticipants, roles: [...roles], seen: [...(resume?.seen || [])], willing }, pvp, timestamp) : null;
    const plan = addon.botPartyConflictScoreAndPlan({
        eventAt: Number(event.at || timestamp), timestamp, waitMs: Number(waitMs || 0), revenge, deescalated,
        willing0: Boolean(willing[0]), willing1: Boolean(willing[1]), pvpStarted: Boolean(pvp?.started), pvpOngoing: Boolean(pvp?.ongoing),
        pvpOutcome: String(pvp?.outcome || ''), pvpLosingSide: Number(pvp?.losingSide || 0), pvpUntil: Number(pvp?.until || 0),
        pvpDurationMs: Number(pvp?.durationMs || 0), combatAt, hasStepExpiresAt: Boolean(step), stepExpiresAt: Number(step?.expiresAt || 0),
        hasEncounterExpiresAt: Boolean(encounter), encounterExpiresAt: Number(encounter?.expiresAt || 0), resumeStartedAt: resume?.startedAt ?? undefined,
        side0HasParty: Boolean(sides[0].party), side1HasParty: Boolean(sides[1].party),
        side0PartyNextResolveAt: Number(sides[0].party?.nextResolveAt || 0), side1PartyNextResolveAt: Number(sides[1].party?.nextResolveAt || 0)
    }, rng);
    const episode = { key: event.key, at: plan.episodeAt, action: plan.episodeAction, npcId: event.npcId, outcome: plan.outcome };
    const wait = { start: plan.waitStart, until: plan.waitUntil, ...(plan.waitCombat ? { combat: true } : {}) };
    const partyDelayed = [plan.partyDelayed0, plan.partyDelayed1];
    const partyNextResolve = [plan.partyNextResolveAt0, plan.partyNextResolveAt1];
    const preparedParties = sides.map((side, index) => {
        if (!side.party) return null;
        const prepared = parties.prepareCommit({ ...side.party, nextResolveAt: partyNextResolve[index],
            stats: { ...side.party.stats, coldCompetition: Episode.begin(side.party.stats?.coldCompetition, { ...episode, peerId: sides[1 - index].principal.characterId,
                ...(partyDelayed[index] ? { wait } : {}) }) } });
        prepared.row.updatedAt = Math.max(prepared.row.updatedAt, side.party.updatedAt + 1);
        return prepared;
    });
    const next = sides.flatMap((side, index) => side.members.map(state => {
        const delayed = partyDelayed[index];
        const result = pvp?.updates?.get(state.characterId) || state;
        return { ...result, stats: { ...result.stats,
            ...(war && pvp?.started && BotErrands.staleWarMarketReturn(state, side.party) ? { marketReturn: null } : {}),
            ...(incrementalPvp ? { pvpEncounter: encounter } : {}), coldCompetition: Episode.begin(state.stats?.coldCompetition, { ...episode,
            peerId: sides[1 - index].principal.characterId, role: roles.get(state.characterId), ...(delayed ? { wait } : {}) }) },
        timing: delayed ? { ...state.timing, ...(pvp?.started ? { lastResolvedAt: ColdClock.handedAt(state, timestamp) } : {}),
            nextResolveAt: preparedParties[index]?.row.nextResolveAt
                || (pvp?.started ? Math.max(wait.until, Number(state.timing?.nextResolveAt || 0))
                    : Math.max(timestamp, Number(state.timing?.nextResolveAt || 0)) + waitMs) } : state.timing };
    }));
    const involvedIds = side => side.members.filter(s => s.characterId === side.principal.characterId || roles.get(s.characterId) === 'support').map(s => s.characterId);
    const allHelps = [...(pvp?.help || []), ...(pvp?.opponentAid || [])];
    const built = addon.botPartyConflictBuildEvents({
        eventKey: event.key, timestamp, resumeStartedAt: resume?.startedAt ?? undefined, hasResume: Boolean(resume),
        revenge, deescalated, pvpStarted: Boolean(pvp?.started), side0PrincipalId: sides[0].principal.characterId, side1PrincipalId: sides[1].principal.characterId,
        side0InvolvedIds: involvedIds(sides[0]), side1InvolvedIds: involvedIds(sides[1]),
        side0AllIds: sides[0].members.map(s => s.characterId), side1AllIds: sides[1].members.map(s => s.characterId),
        incidents: pvp?.started ? pvp.incidents.map(i => ({ sourceId: i.sourceId, targetId: i.targetId, killed: Boolean(i.killed) })) : [],
        helps: allHelps.map(h => ({ sourceId: h.sourceId, targetId: h.targetId, helpType: h.type })), resumeSeen: resume?.seen || []
    });
    if (encounter && built.pushedSeen.length) encounter.seen.push(...built.pushedSeen);
    const events = built.events.map(ev => {
        const raw = ev.helpIdx !== undefined ? { ...allHelps[ev.helpIdx], key: ev.key, kind: 'character', at: ev.at }
            : { key: ev.key, sourceId: ev.sourceId, targetId: ev.targetId, kind: 'character', type: ev.eventType, at: ev.at };
        const enriched = RelationshipContext.enrich(raw, states.find(s => s.characterId === ev.sourceId));
        const rel = memory.assess({ id: enriched.sourceId }, { id: enriched.targetId }, {}, timestamp);
        return ClanSocialEvidence.attach(enriched,
            rel.sourceClanId !== undefined ? { clanId: rel.sourceClanId } : states.find(s => s.characterId === enriched.sourceId),
            rel.targetClanId !== undefined ? { clanId: rel.targetClanId } : states.find(s => s.characterId === enriched.targetId),
            event.key, ev.perspective, ev.positiveOrAided);
    });
    const warState = war ? memory.assess({ id: sides[0].principal.characterId }, { id: sides[1].principal.characterId }, {}, timestamp) : null;
    const kills = pvp?.started ? pvp.fighters.flatMap(f => f.kills.map(k => ({ ...k, killerId: f.id }))) : [];
    const pvpMemory = pvp?.started && !encounter ? BotPvpMemory.coldOutcome({ key: event.key, sides: encounterSides, pvpParticipants }, plan.outcome, timestamp, pvp.losingSide, kills) : null;
    const group = { id: event.key, memberIds: states.map(s => s.characterId),
        ...(pvpMemory ? { pvpMemory } : {}),
        ...(war ? { warContext: { fromClanId: warState.sourceClanId, toClanId: warState.targetClanId, revision: warState.war.revision } } : {}),
        ...(pvp?.started ? { pvpContext: sides.map(side => side.members.map(s => ({ id: s.characterId, clanId: Number(s.stats?.clanId || s.clanId || 0), karma: Number(s.stats?.karma || 0) }))) } : {}),
        partyChanges: preparedParties.flatMap((prepared, index) => prepared ? [{
            partyId: prepared.row.partyId, expectedPartyRevision: sides[index].party.revision, memberIds: sides[index].party.memberIds,
            nextResolveAt: prepared.row.nextResolveAt, statsJson: prepared.row.statsJson, updatedAt: prepared.row.updatedAt }] : []) };
    const results = await owner.commitBatch(next.map((state, index) => ({
        revision: Number(states[index].simulation?.revision || 0), nextState: state, atomicGroup: group,
        options: { allowParty: true, allowLifecycle: true }, proposal: {
            ...InventorySummary.bagChange(states[index].inventory, state.inventory),
            ...(pvp?.started ? { durable: { pvpKills: pvp.fighters.find(f => f.id === state.characterId)?.kills || [] } } : {}),
            result: { memoryEvents: events.filter(e => e.sourceId === state.characterId) } }
    })), { timestamp: now(), journalReason: pvp?.started ? 'pvp' : 'party_conflict' });
    if (results.length !== states.length || results.some(r => !r.ok)) return { ok: false, reason: 'commit_rejected' };
    preparedParties.filter(Boolean).forEach(prepared => parties.acceptRow(results.find(r => r.partyRow?.partyId === prepared.row.partyId).partyRow));
    states.forEach(s => onState(s.characterId));
    if (encounter) onEncounter(encounter);
    const partyIds = sides.map(s => s.party?.partyId);
    if (!encounter) Journal.coldConflict({ key: event.key, revenge, reason: pvp?.reason || event.action,
        spotId: event.spotId, npcId: event.npcId, partyIds, sideSizes: sides.map(s => s.members.length),
        outcome: plan.outcome, fought: Boolean(pvp?.started), principals: sides.map(s => s.principal), combatants: states, personaFor, at: timestamp,
        ...(pvp?.started ? { losingSide: pvp.losingSide, kills, durationMs: plan.durationMs, actions: (resume?.actions || 0) + pvp.actions } : {}) });
    return { ok: true, deescalated, outcome: plan.outcome, pvp: Boolean(pvp?.started),
        ...(pvp ? { pvpReason: pvp.reason || plan.outcome } : {}),
        ...(pvp?.started ? { encounter, extensionMs: plan.extensionMs, combat: { durationMs: pvp.durationMs, actions: pvp.actions, fighters: pvp.fighters } } : {}),
        matchup: plan.matchup,
        affectedIds: deescalated ? [] : pvp?.started ? [...pvp.updates.keys()] : sides[plan.losingIndex].members.map(s => s.characterId),
        participants: [...roles].map(([id, role]) => ({ id, role })), memoryEvents: events.length,
        ...(deescalated ? {} : { waitUntil: wait.until, victimId: sides[1].principal.characterId }) };
}

module.exports = { apply, reaction };
