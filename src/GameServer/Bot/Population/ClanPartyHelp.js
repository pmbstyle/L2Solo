const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const ClanService = invoke('GameServer/Clan/ClanService');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const Parties = invoke('GameServer/Bot/Population/BackgroundPartyState');
const Composition = invoke('GameServer/Bot/Population/BackgroundPartyComposition');
const Spots = invoke('GameServer/Bot/Population/SpotProfiles');
const Identity = invoke('GameServer/Bot/AI/BotServiceIdentity');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'BotPopPsHelpStore', 'botPopPsHelpAvailable', 'botPopPsHelpRankCandidates'
])();

const TTL_MS = 10 * 60000;
const MAX_TRIES = 16;
const store = new addon.BotPopPsHelpStore();
const pendingListeners = new Set();
const duties = new Map();
let counts = { pendingCount: 0, dutyCount: 0, anyDue: false };
let pendingClans = new Set(), pendingRequesters = new Set(), pendingFreeIds = new Set();
const sync = next => {
    counts = next;
    pendingClans = new Set(next.pendingClanIds);
    pendingRequesters = new Set(next.requesterIds);
    pendingFreeIds = new Set(next.freeIds);
    if (duties.size) {
        const active = new Set(next.activeSeqs);
        for (const seq of duties.keys()) if (!active.has(seq)) duties.delete(seq);
    }
    return next;
};
const clanOf = state => Number(state?.stats?.clanId ?? state?.clanId ?? 0);

const packBot = state => ({
    characterId: Number(state?.characterId || 0), level: Number(state?.level || 0), phase: String(state?.phase || ''),
    isStaticService: Boolean(Identity.isStaticService(state)), activity: String(state?.activity || ''), hp: Number(state?.vitals?.hp || 0),
    hasCompetitionWait: Boolean(state?.stats?.coldCompetition?.wait), hasPvpEncounter: Boolean(state?.stats?.pvpEncounter),
    hasTravel: Boolean(state?.stats?.travel), requiresParty: state?.stats?.equipmentPlan?.requiresParty === true,
    partyNeedRequired: state?.stats?.equipmentPlan?.partyNeed === 'required',
    hasClanPartyObjective: Boolean(state?.stats?.clanPartyObjective?.clanGoalKey),
    hasEquipmentClanGoal: Boolean(state?.stats?.equipmentPlan?.clanGoal),
    hasPartyRequestClanGoal: Boolean(state?.stats?.partyRequest?.clanGoalKey),
    partyRequestRequired: state?.stats?.partyRequest?.priority === 'required',
    hasParty: Boolean(state?.party?.partyId || state?.partyId)
});
const available = (state, grouped = false, requestingHelp = false) =>
    Boolean(state) && addon.botPopPsHelpAvailable(packBot(state), Boolean(grouped), Boolean(requestingHelp));
const openHelpParty = party => party?.status === 'active'
    && party.memberIds.length < Number(Config.partyMaxSize || 5)
    && !party.stats?.objective?.clanGoalKey && !party.stats?.travel && !party.stats?.acquisitionGoal?.clanGoal;
function notify() {
    for (const listener of pendingListeners) {
        try { listener(); } catch (error) { invoke('FailureLog').note('clan.help_listener', error); }
    }
}
function listeners(clanId) {
    return (invoke('GameServer/World/World').user?.sessions || []).some(session =>
        session.accountId && !String(session.accountId).startsWith('bot_')
        && session.socket && typeof session.socket.write === 'function'
        && session.actor?.fetchIsOnline?.() !== false && Number(session.actor?.fetchClanId?.()) === Number(clanId));
}
function request(characterId, clanId, now = Date.now()) {
    if (!listeners(clanId) || Config.clanChatEnabled === false) return false;
    const out = store.request(Number(characterId), Number(clanId), Number(now));
    sync(out.counts);
    if (out.added) notify();
    return out.added;
}
function safeSpot(members, spotId, now, party = null) {
    const spot = Spots.findById(spotId);
    if (!spot || party && require('./PartySpotRiskPolicy').backoff(party, spotId, now)) return false;
    return members.every(m => Number(spot.minLevel) <= Number(m.level) && Number(spot.maxLevel) >= Number(m.level) - 4);
}
function dutyOf(requester, clanId) {
    const duty = require('./ClanPartyDuty').objective(requester) || Parties.find(requester?.party?.partyId)?.stats?.objective;
    return duty?.clanGoalKey && Number(duty.clanId) === Number(clanId) ? duty : null;
}
function observe(characterId, state, now = Date.now()) {
    if (!counts.pendingCount) return false;
    const id = Number(characterId), clanId = clanOf(state);
    if (!pendingClans.has(clanId) && !pendingRequesters.has(id) && !pendingFreeIds.has(id)) return false;
    const partyId = state ? (state.party?.partyId || state.partyId) : null;
    const party = partyId && pendingClans.has(clanId) ? Parties.find(partyId) : null;
    const rawDutyObj = state && pendingRequesters.has(id)
        ? (require('./ClanPartyDuty').objective(state) || Parties.find(state?.party?.partyId)?.stats?.objective) : null;
    const rawDuty = rawDutyObj?.clanGoalKey ? {
        clanId: Number(rawDutyObj.clanId), clanGoalKey: String(rawDutyObj.clanGoalKey),
        eligible: Boolean(require('./ClanPartyRescue').eligible(state, rawDutyObj))
    } : undefined;
    const dutyEvals = [];
    if (state && duties.size) {
        const Rescue = require('./ClanPartyRescue');
        const seen = new Set();
        for (const d of duties.values()) {
            const dk = `${d.clanId}:${d.clanGoalKey}`;
            if (!seen.has(dk)) {
                seen.add(dk);
                dutyEvals.push({ clanId: Number(d.clanId), clanGoalKey: String(d.clanGoalKey), eligible: Boolean(Rescue.eligible(state, d)) });
            }
        }
    }
    const out = store.observe(id, clanId, Number(now), state ? packBot(state) : undefined, openHelpParty(party), rawDuty, dutyEvals);
    sync(out.counts);
    if (out.woke) notify();
    return out.woke;
}
function observeParty(party, now = Date.now()) {
    if (!counts.pendingCount || !party) return false;
    let woke = false;
    for (const memberId of party.memberIds || []) woke = observe(memberId, LifeState.cachedState(memberId), now) || woke;
    return woke;
}
async function processOne(writers, now = Date.now()) {
    if (!counts.pendingCount) return null;
    const listened = [...pendingClans].filter(listeners);
    const began = store.beginProcessOne(Number(now), listened, Config.clanChatEnabled !== false);
    sync(began.counts);
    if (began.entry == null) return null;
    const entry = began.entry;
    const helped = await tryPlea(entry, writers, now);
    const done = store.completePlea(entry.seq, Boolean(helped));
    sync(done.counts);
    if (done.droppedForMaxTries) invoke('FailureLog').note('clan.help_tries', new Error(`clan plea of ${entry.characterId} dropped after ${MAX_TRIES} tries`));
    return helped;
}
async function tryPlea(entry, { commit, create, release }, now) {
    const clan = ClanService.findById(entry.clanId);
    const ids = new Set((clan?.members || []).map(member => Number(member.id)));
    if (!ids.has(entry.characterId)) { sync(store.dropEntry(entry.seq)); return null; }
    const rows = await LifeState.statesByIds([entry.characterId, ...[...ids].filter(id => id !== entry.characterId)], { excludeReserved: true });
    const requester = rows.find(state => Number(state.characterId) === entry.characterId);
    const duty = dutyOf(requester, entry.clanId);
    if (duty) duties.set(entry.seq, duty); else duties.delete(entry.seq);
    const Rescue = duty ? require('./ClanPartyRescue') : null;
    const freeIds = [];
    for (const id of ids) {
        if (id === entry.characterId) continue;
        const s = LifeState.cachedState(id);
        if (s && (duty ? Rescue.eligible(s, duty) : (available(s) || available(s, true) && openHelpParty(Parties.find(s.party?.partyId || s.partyId))))) freeIds.push(id);
    }
    const readyStr = requester ? `${duty?.clanGoalKey || ''}:${duty ? Rescue.eligible(requester, duty) : available(requester, false, true)}` : undefined;
    sync(store.setPleaContext(entry.seq, duty?.clanGoalKey || undefined, duty ? Number(duty.clanId) : undefined, freeIds, readyStr));
    if (duty) {
        const rescueEntry = { seq: entry.seq, characterId: entry.characterId, clanId: entry.clanId,
            expiresAt: entry.expiresAt, tries: entry.tries, duty, free: new Set(freeIds), ready: readyStr ?? null };
        return Rescue.rescue({ requester, objective: duty, rows, entry: rescueEntry, commit, create, release, listeners, now });
    }
    if (!available(requester, false, true)) return null;
    const stillValid = members => listeners(entry.clanId) && members.every(state =>
        ClanService.findById(entry.clanId)?.members?.some(member => Number(member.id) === Number(state.characterId)));
    const finish = (party, helper) => {
        if (!party?.memberIds?.map(Number).includes(entry.characterId)) return null;
        invoke('GameServer/Bot/AI/BotClanChat').onPartyHelp(helper, requester, party, entry.clanId);
        return party;
    };
    const parties = Parties.activeByLeaders(ids, 'clan_party_help').filter(party => openHelpParty(party)
        && party.memberIds.every(id => ids.has(Number(id)))).slice(0, 8);
    for (const party of parties) {
        const members = await LifeState.statesForParty(party.partyId);
        if (members.length !== party.memberIds.length || !members.every(member =>
            available(member, true) && member.party?.partyId === party.partyId && party.memberIds.map(Number).includes(Number(member.characterId)))) continue;
        if (!Composition.selectRecruits(members, [requester], { maxSize: Config.partyMaxSize }).length
            || !safeSpot([...members, requester], party.spotId, now, party) || !stillValid([...members, requester])) continue;
        const next = { ...party, memberIds: [...party.memberIds, requester.characterId], roleCoverage: Composition.roleCoverage([...members, requester]) };
        const result = await commit(next, [...members, requester], {
            characterId: party.leaderId, eventType: 'party_recruit', summary: `Clan party helped ${requester.name}`,
            meta: { partyId: party.partyId, recruitIds: [requester.characterId], reason: 'clan_help' }, weight: 2, createdAt: now
        });
        return result?.party && !result.failed?.length
            ? finish(result.party, members.find(member => Number(member.characterId) === Number(party.leaderId))) : null;
    }
    const helpers = addon.botPopPsHelpRankCandidates(Number(requester.characterId), Number(requester.level), rows.map(packBot)).map(i => rows[i]);
    for (const helper of helpers) {
        const members = [helper, requester];
        if (!Composition.selectRecruits([helper], [requester], { maxSize: 2 }).length) continue;
        const spotId = [helper.spotId, requester.spotId].find(id => safeSpot(members, id, now));
        if (!spotId || !stillValid(members)) continue;
        const party = await create(members, { status: 'open', priority: 'preferred',
            reason: 'clan_help', objectiveKey: `clan_help:${entry.clanId}:${spotId}`, spotId, clanId: entry.clanId });
        return finish(party, helper);
    }
    return null;
}
module.exports = { request, processOne, observe, observeParty, hasDue: () => counts.anyDue,
    subscribePending(listener) { if (typeof listener !== 'function') throw new TypeError('invalid_party_help_listener'); pendingListeners.add(listener); return () => pendingListeners.delete(listener); },
    reset() { duties.clear(); sync(store.reset()); }, TTL_MS, MAX_TRIES };
