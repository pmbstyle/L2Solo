const { AsyncLocalStorage } = require('node:async_hooks');
const addon = require('../../../NativeAddon').createRequiredLoader(['BotPopPsRaidEncounterStore'])();
const working = new AsyncLocalStorage();
const store = new addon.BotPopPsRaidEncounterStore();
const payloads = new Map();
const numOr = (v, fb = 0) => { const n = Number(v); return Number.isFinite(n) ? n : fb; };
const numOrNan = v => { const n = Number(v); return Number.isFinite(n) ? n : Number.NaN; };
const pkey = (draftId, key) => (draftId == null ? `m:${key}` : `d:${draftId}:${key}`);

const packRecord = rec => (!rec ? undefined : {
    version: numOr(rec.version, 1) >>> 0, key: String(rec.key || ''),
    bossTemplateId: numOr(rec.bossTemplateId, 0),
    raidInstanceId: rec.raidInstanceId ? String(rec.raidInstanceId) : undefined,
    status: String(rec.status || 'active'),
    hp: rec.hp == null ? undefined : numOr(rec.hp, 0),
    hasMaxHp: Object.hasOwn(rec, 'maxHp'),
    maxHp: rec.maxHp == null ? undefined : numOr(rec.maxHp, 0),
    participants: rec.participants ? Object.entries(rec.participants).map(([partyId, at]) => ({ partyId, at: numOr(at, 0) })) : undefined,
    combatParticipantIds: Array.isArray(rec.combatParticipantIds) ? rec.combatParticipantIds.map(Number) : undefined,
    revision: numOr(rec.revision, 0), updatedAt: numOr(rec.updatedAt, 0),
    winnerPartyId: rec.winnerPartyId ? String(rec.winnerPartyId) : undefined,
    defeatedAt: rec.defeatedAt == null ? undefined : numOr(rec.defeatedAt, 0),
    externalEngaged: rec.externalEngaged === true,
    resetAt: rec.resetAt == null ? undefined : numOr(rec.resetAt, 0),
    remainingHpRatio: rec.remainingHpRatio == null ? undefined : numOr(rec.remainingHpRatio, 0),
    failureReason: rec.failureReason ? String(rec.failureReason) : undefined,
    failedAt: rec.failedAt == null ? undefined : numOr(rec.failedAt, 0),
    hasFailedPartyId: Object.hasOwn(rec, 'failedPartyId'),
    failedPartyId: rec.failedPartyId ? String(rec.failedPartyId) : undefined
});

function unpackRecord(rec, enc) {
    const out = {
        version: rec.version, key: rec.key, bossTemplateId: rec.bossTemplateId,
        raidInstanceId: rec.raidInstanceId ?? null, status: rec.status, hp: rec.hp ?? null,
        encounter: enc == null ? null : structuredClone(enc),
        revision: rec.revision, updatedAt: rec.updatedAt,
        winnerPartyId: rec.winnerPartyId ?? null, defeatedAt: rec.defeatedAt ?? null,
        externalEngaged: rec.externalEngaged
    };
    if (rec.hasMaxHp) out.maxHp = rec.maxHp ?? null;
    if (rec.participants !== undefined) out.participants = Object.fromEntries(rec.participants.map(p => [p.partyId, p.at]));
    if (rec.combatParticipantIds !== undefined) out.combatParticipantIds = rec.combatParticipantIds;
    if (rec.resetAt !== undefined) out.resetAt = rec.resetAt;
    if (rec.remainingHpRatio !== undefined) out.remainingHpRatio = rec.remainingHpRatio;
    if (rec.failureReason !== undefined) out.failureReason = rec.failureReason;
    if (rec.failedAt !== undefined) out.failedAt = rec.failedAt;
    if (rec.hasFailedPartyId) out.failedPartyId = rec.failedPartyId ?? null;
    return out;
}

const keyFor = (spot = {}, targetNpcId = 0) => { const id = numOr(spot?.raidBossTemplateId || targetNpcId, 0); return id > 0 ? `raid:${id}` : null; };

function begin(party, spot, targetNpcId, timestamp = Date.now()) {
    const draftId = working.getStore();
    const auth = spot?.raidAuthority, snap = party?.stats?.raidEncounter;
    const out = store.begin(draftId, {
        bossTemplateId: numOr(spot?.raidBossTemplateId, 0), targetNpcId: numOr(targetNpcId, 0),
        instanceId: spot?.raidInstanceId ? String(spot.raidInstanceId) : undefined,
        worldUnavailable: spot?.raidWorldAvailable === false, externalEngaged: spot?.raidExternallyEngaged === true,
        timestamp: numOr(timestamp, 0), authoritative: packRecord(auth), partySnapshot: packRecord(snap)
    });
    if (out == null) return null;
    const pk = pkey(draftId, out.record.key);
    if (out.payloadAction === 1) payloads.set(pk, auth?.encounter ? structuredClone(auth.encounter) : null);
    else if (out.payloadAction === 2) payloads.set(pk, snap?.encounter ? structuredClone(snap.encounter) : null);
    else if (out.payloadAction === 3) payloads.set(pk, null);
    return unpackRecord(out.record, payloads.get(pk));
}

function record(party, shared, fight, timestamp = Date.now(), participantIds = []) {
    if (!shared?.key) return null;
    const draftId = working.getStore(), pk = pkey(draftId, shared.key);
    const won = fight?.won === true, enc = won ? null : fight?.encounter || null;
    const out = store.record(draftId, String(party.partyId), packRecord(shared), won,
        numOrNan(enc?.hp), numOrNan(enc?.mob?.maxHp), numOrNan(fight?.debug?.remainingHp),
        numOr(timestamp, 0), Array.from(participantIds || [], Number));
    if (out == null) return null;
    if (out.mutatesPayload) payloads.set(pk, out.clearPayload || !enc ? null : structuredClone(enc));
    return unpackRecord(out.record, payloads.has(pk) ? payloads.get(pk) : (shared.encounter ?? null));
}

function fail(party, shared, timestamp = Date.now(), reason = 'party_death') {
    if (!shared?.key) return null;
    const draftId = working.getStore(), pk = pkey(draftId, shared.key);
    const hadPayload = payloads.has(pk);
    const prevEnc = hadPayload ? payloads.get(pk) : (shared.encounter ?? null);
    const out = store.fail(draftId, party?.partyId ? String(party.partyId) : undefined,
        packRecord(shared), numOrNan(prevEnc?.mob?.maxHp), numOr(timestamp, 0), String(reason));
    if (out == null) return null;
    if (out.clearStoredPayload) payloads.set(pk, null);
    else if (!hadPayload && out.failed.status === 'failed') payloads.set(pk, prevEnc ? structuredClone(prevEnc) : null);
    return unpackRecord(out.failed, prevEnc);
}

async function stage({ key, id, memberIds }, compute) {
    const sid = String(id), skey = String(key);
    const hasExisting = store.stageBegin(skey, sid, Array.from(memberIds || [], Number));
    if (hasExisting && payloads.has(pkey(null, skey))) payloads.set(pkey(sid, skey), structuredClone(payloads.get(pkey(null, skey))));
    try {
        const result = await working.run(sid, compute);
        const snap = store.stageSnapshot(sid, skey);
        return { result, snapshot: snap == null ? null : unpackRecord(snap, payloads.get(pkey(sid, skey))) };
    } catch (error) { abort(id); throw error; }
}

function abort(id) {
    const sid = String(id), key = store.abort(sid);
    if (key != null) payloads.delete(pkey(sid, key));
}

function acknowledge(id, characterId, ok) {
    const sid = String(id), res = store.acknowledge(sid, Number(characterId), ok === true);
    if (res == null) return;
    const dp = pkey(sid, res.key), cp = pkey(null, res.key);
    if (res.committed) {
        if (payloads.has(dp)) payloads.set(cp, payloads.get(dp));
        else payloads.delete(cp);
    }
    payloads.delete(dp);
}

function resetForTests() { store.reset(); payloads.clear(); }

module.exports = { keyFor, begin, record, fail, stage, abort, acknowledge, resetForTests };
