const addon = require('../../NativeAddon').createRequiredLoader([
    'clanRaidOpsExactIds', 'clanRaidOpsMarkerIdentity', 'clanRaidOpsMarkerSame', 'clanRaidOpsMarkerValid',
    'clanRaidOpsPartyAdmitted', 'clanRaidOpsPartyHeld', 'clanRaidOpsNativeHotStarted',
    'clanRaidOpsSelectMemberIndices', 'clanRaidOpsAdmissionPrecheck', 'clanRaidOpsAdmissionPostcheck',
    'clanRaidOpsCancelReasons', 'clanRaidOpsIsCancelReason'
])();
const loadNative = () => addon;
const Demand = require('./ClanRosterDemand');
const ReviewEvents = require('./ClanReviewEvents');
const nativeImpact = Symbol('native-raid-offensive-impact');
const isNativeImpact = (value) => value === nativeImpact;
const id = (member) => Number(member?.characterId ?? member?.id);
const numOrUndef = (v) => (v == null ? undefined : Number(v));
const strOrUndef = (v) => (v == null ? undefined : String(v));
const numArr = (v) => (Array.isArray(v) ? v.map(Number) : []);

const packMarker = (m) => (m ? {
    clanId: numOrUndef(m.clanId), ownerSection: strOrUndef(m.ownerSection),
    goalKey: strOrUndef(m.goalKey), goalKeyTruthy: Boolean(m.goalKey),
    generation: strOrUndef(m.generation), generationTruthy: Boolean(m.generation),
    sourceId: strOrUndef(m.sourceId), sourceIdTruthy: Boolean(m.sourceId),
    npcId: numOrUndef(m.npcId), raidInstanceId: strOrUndef(m.raidInstanceId), raidInstanceIdTruthy: Boolean(m.raidInstanceId),
    minPartySize: numOrUndef(m.minPartySize), maxPartySize: numOrUndef(m.maxPartySize),
    memberIdsIsArray: Array.isArray(m.memberIds), memberIds: numArr(m.memberIds),
    hasCoreMemberIds: Boolean(m.coreMemberIds), coreMemberIdsIsArray: Array.isArray(m.coreMemberIds), coreMemberIds: numArr(m.coreMemberIds),
    unchargedIsUndefined: m.unchargedHelperIds === undefined, unchargedIsArray: Array.isArray(m.unchargedHelperIds),
    unchargedHelperIds: numArr(m.unchargedHelperIds)
} : undefined);
const packSpot = (s) => (s ? { id: strOrUndef(s.id), raidBossTemplateId: Number(s.raidBossTemplateId),
    raidInstanceId: strOrUndef(s.raidInstanceId), raidWorldAvailable: s.raidWorldAvailable !== false } : undefined);
const packProof = (p) => (p ? {
    partyId: strOrUndef(p.partyId), openedAt: Number(p.openedAt), startedAt: numOrUndef(p.startedAt), marker: packMarker(p.marker),
    memberRowsValid: Array.isArray(p.members) && p.members.every((r) => Array.isArray(r) && r.length === 4 && Number.isSafeInteger(r[0])),
    memberRowIds: Array.isArray(p.members) ? p.members.map((r) => (Array.isArray(r) ? Number(r[0]) : NaN)) : [],
    execAt: numOrUndef(p.execution?.at), execAttackerId: numOrUndef(p.execution?.attackerId),
    execTargetId: numOrUndef(p.execution?.targetId), execBossId: numOrUndef(p.execution?.bossId), execRaidInstanceId: strOrUndef(p.execution?.raidInstanceId)
} : undefined);

const markerFor = (party) => party?.stats?.objective?.fullRoster || null;
const exact = (left, right) => Array.isArray(left) && Array.isArray(right) && left.length === right.length
    && new Set(left).size === left.length && loadNative().clanRaidOpsExactIds(Float64Array.from(left, Number), Float64Array.from(right, Number));
function identity(marker) {
    if (!marker) return marker;
    const n = loadNative().clanRaidOpsMarkerIdentity(packMarker(marker));
    return [marker.clanId, marker.ownerSection, marker.goalKey, marker.generation, n.memberIds,
        marker.sourceId, marker.npcId, marker.raidInstanceId, marker.minPartySize, marker.maxPartySize,
        n.coreIds, n.unchargedHelperIds, n.groups];
}
const same = (left, right) => (!left || !right ? left === right : loadNative().clanRaidOpsMarkerSame(packMarker(left), packMarker(right)));
const valid = (marker) => Boolean(marker) && loadNative().clanRaidOpsMarkerValid(packMarker(marker));
const admitted = (party, spot = null) => loadNative().clanRaidOpsPartyAdmitted(
    packMarker(markerFor(party)), strOrUndef(party?.partyId), packProof(party?.stats?.raidAdmission), packSpot(spot));
const held = (party, spot = null) => loadNative().clanRaidOpsPartyHeld(
    packMarker(markerFor(party)), strOrUndef(party?.partyId), Array.isArray(party?.memberIds),
    Float64Array.from(numArr(party?.memberIds)), packProof(party?.stats?.raidAdmission), packSpot(spot));
const nativeHotStarted = (party) => loadNative().clanRaidOpsNativeHotStarted(
    packMarker(markerFor(party)), strOrUndef(party?.partyId), Array.isArray(party?.memberIds),
    Float64Array.from(numArr(party?.memberIds)), packProof(party?.stats?.raidAdmission));
const inputFingerprint = (member) => Demand.memberFingerprint({ characterId: id(member),
    classId: Number(member.classId ?? member.stats?.classId ?? 0), level: Number(member.level), clanId: 0, phase: 'cold',
    inventory: member.inventory || {}, stats: { coldCombat: member.stats?.coldCombat, hennas: member.stats?.hennas } });
function offensiveParty(session) {
    const party = session?.hotBackgroundPartyId && invoke('GameServer/Bot/Population/BackgroundPartyState').find(session.hotBackgroundPartyId);
    return markerFor(party) ? party : null;
}
function beforeOffensiveEffect(session, actor, target, dispatchedParty = null, paidCost = null) {
    if (!session?.hotBackgroundPartyId) return !dispatchedParty;
    const party = invoke('GameServer/Bot/Population/BackgroundPartyState').find(session.hotBackgroundPartyId);
    if (dispatchedParty && (!party || party.status !== 'hot' || party.partyId !== dispatchedParty.partyId
        || !same(markerFor(party), markerFor(dispatchedParty)))) return false;
    if (!markerFor(party)) return true;
    const Safety = invoke('GameServer/Bot/AI/BotRaidSafety');
    if (!Safety.isProtectedRaidEntity(target)) return true;
    const boss = Safety.raidBossFor(target), marker = markerFor(party);
    if (Number(boss?.fetchSelfId?.()) !== marker.npcId
        || invoke('GameServer/RaidBoss/RaidEncounterScope').instanceId(boss) !== marker.raidInstanceId) return false;
    if (held(party)) return marker.memberIds.includes(Number(actor?.fetchId?.()));
    return invoke('GameServer/Bot/Population/HotPartyLifecycle').openMarkedRaidAtImpact(party, session, actor, target, boss, nativeImpact, paidCost);
}
const assessmentMembers = (members) => members.map((m) => ({
    ...m, classId: Number(m.classId ?? m.stats?.classId ?? 0), phase: 'cold', partyId: m.partyId || m.party?.partyId }));
function selectMembers(members, objective, options = {}) {
    const marker = objective?.fullRoster;
    if (!marker) return invoke('GameServer/Bot/Population/BackgroundPartyComposition').selectMembers(members, options);
    const out = loadNative().clanRaidOpsSelectMemberIndices(packMarker(marker), members.map((m) => ({
        id: id(m), characterId: numOrUndef(m?.characterId), clanId: Number(m.clanId ?? m.stats?.clanId),
        objectiveMarker: packMarker(m.stats?.clanPartyObjective?.fullRoster || m.stats?.partyRequest?.fullRoster) })));
    if (!out.valid) return [];
    const comp = require('./ClanRaidPolicy').composition(out.coreIndices.map((i) => members[i]), { desiredMembers: 9, requireCapabilities: true });
    return comp.ready ? out.orderedIndices.map((i) => (i == null ? undefined : members[i])) : [];
}
function admission(party, members, spot, options = {}) {
    const marker = markerFor(party), native = loadNative();
    if (!marker) return { ok: true, legacy: true };
    if (held(party, spot)) return { ok: true, held: true, proof: party.stats.raidAdmission };
    const memberList = Array.isArray(members) ? members : [];
    const pre = native.clanRaidOpsAdmissionPrecheck(
        packMarker(marker), strOrUndef(party?.partyId), strOrUndef(party?.spotId),
        Array.isArray(party?.memberIds), Float64Array.from(numArr(party?.memberIds)),
        packProof(party?.stats?.raidAdmission), packSpot(spot),
        options.owner ? { mode: strOrUndef(options.owner.mode), marker: packMarker(options.owner.marker), raidBlocked: Boolean(options.owner.raidBlocked),
            members: Array.isArray(options.owner.members) ? options.owner.members.map((r) => ({
                id: Number(r[0]), classId: Number(r[1]), clanId: Number(r[2]), level: Number(r[3]), reserved: Boolean(r[4]) })) : [] } : undefined,
        memberList.map((m) => ({ id: id(m), clanId: Number(m.clanId ?? m.stats?.clanId), classId: Number(m.classId ?? m.stats?.classId ?? 0),
            level: Number(m.level), partyId: String(m.partyId || m.party?.partyId || ''), phase: strOrUndef(m.phase), hp: Number(m.vitals?.hp ?? m.hp),
            travel: Boolean(m.stats?.travel), tradeMeeting: Boolean(m.stats?.tradeMeeting), playerPartyTakeover: Boolean(m.stats?.playerPartyTakeover) })),
        strOrUndef(options.phase), Boolean(options.arrived)
    );
    if (pre.status === 'legacy') return { ok: true, legacy: true };
    if (pre.status === 'held') return { ok: true, held: true, proof: party.stats.raidAdmission };
    if (pre.status === 'fail') return { ok: false, reason: pre.reason };
    if (options.phase === 'hot' && members.some((m) => !invoke('GameServer/Bot/AI/RestPolicy').raidReady(m))) return { ok: false, reason: 'raid_resources_not_ready' };
    if (!options.arrived) return { ok: false, reason: 'party_assembling' };
    const assessment = options.assessment || require('./ClanRaidPolicy').assessment(
        { id: marker.clanId, members: assessmentMembers(members) }, spot, { assignedMemberIds: marker.memberIds },
        { desiredMembers: 9, requireCapabilities: true, preferredMemberIds: marker.memberIds, fundSupplies: false, allowHelpers: false,
            ...(marker.coreMemberIds ? { coreMemberIds: marker.coreMemberIds, unchargedHelperIds: marker.unchargedHelperIds || [] } : {}) });
    const postReason = native.clanRaidOpsAdmissionPostcheck(packMarker(marker), Boolean(assessment.ready), strOrUndef(assessment.reason),
        Array.isArray(assessment.eligible), Array.isArray(assessment.eligible) ? Float64Array.from(assessment.eligible, id) : new Float64Array(0));
    if (postReason) return { ok: false, reason: postReason };
    const at = Number(options.timestamp || Date.now());
    return { ok: true, proof: { partyId: party.partyId, marker, openedAt: at, startedAt: options.phase === 'hot' ? null : at,
        members: members.map((m) => [id(m), Number(m.classId ?? m.stats?.classId ?? 0), Number(m.level), inputFingerprint(m)]) } };
}
async function cancelUnopened(party, reason) {
    const Parties = invoke('GameServer/Bot/Population/BackgroundPartyState');
    const current = Parties.find(party?.partyId);
    if (!current || current.status !== 'active' || held(current) || !same(markerFor(current), markerFor(party))
        || Number(current.revision) !== Number(party.revision)) return false;
    const saved = await Parties.createOrUpdate({ ...current, status: 'dissolved', nextResolveAt: null, stats: { ...current.stats, partyBreakReason: reason } });
    if (!saved) return false;
    await invoke('GameServer/Bot/Population/BotLifeState').releaseDissolvedPartyMembers(party.partyId, reason);
    wakeCancelled(current, reason);
    return true;
}
const CANCEL_REASONS = Object.freeze(addon.clanRaidOpsCancelReasons());
function wakeCancelled(party, reason = party?.stats?.partyBreakReason) {
    const marker = markerFor(party);
    return marker && typeof reason === 'string' && loadNative().clanRaidOpsIsCancelReason(reason) ? ReviewEvents.changed(marker.clanId, 'raid_cancelled') : false;
}
module.exports = { markerFor, identity, same, valid, exact, admitted, held, nativeHotStarted, offensiveParty, beforeOffensiveEffect, isNativeImpact, inputFingerprint, assessmentMembers, selectMembers, admission, cancelUnopened, CANCEL_REASONS, wakeCancelled };
