const InventorySummary = require('./InventorySummary');
const RealClock = require('../../../RealClock');
// PartyGoalCalculation loads this module at its top: required once, at the
// first party envelope, and held.
let PartyGoalCalculation;

const PROTOCOL_VERSION = 1;
const MAX_BATCH = 64;
const MAX_MESSAGE_BYTES = 256 * 1024;
// A party message is bound by the party row it serves: an answer by that row's
// capacity, a paged request (one member a page) by the largest row.
const Expedition = require('../../Clan/ClanRaidExpedition');
const RAID_TARGET_LIMIT = require('./RaidSearchCounters').LIMITS.targetCandidates;
const validRaidCandidates = value => Array.isArray(value) && value.length > 0 && value.length <= RAID_TARGET_LIMIT
    && new Set(value).size === value.length && value.every(id => Number.isSafeInteger(id) && id > 0);

const MAIN_TYPES = new Set([
    'init',
    'catalog_page',
    'snapshot_page',
    'seven_signs',
    'worker_presence_request',
    'worker_repair_request',
    'clan_social_page',
    // ColdTableChannel pages: limited by size only, so no batch field below.
    'table_page',
    'commit_ack',
    'command_ack',
    'command_request',
    'party_goal_request',
    'autopilot_plan_request',
    'fence',
    'fence_ack',
    'pause',
    'resume',
    'throttle',
    'overdue_trace',
    'diagnostics_resync',
    'competition_release',
    'shutdown'
]);

const WORKER_TYPES = new Set([
    'ready',
    'worker_presence_ack',
    'worker_repair_ack',
    'proposal_batch',
    'command_request',
    'command_ack',
    'party_goal_result',
    'autopilot_plan_result',
    'heartbeat',
    'fence_ack',
    'drained',
    'table_resync',
    // The spot aggregate's commands to bodies near a player (EnemyMet.hotCommand):
    // { commands: [{ kind: 'enemy_met', key, at, reason, actorId, peerId, roll, chance }] }.
    'spot_command',
    'fault'
]);
// One spot command (spot_command; validSpotCommand). At most SPOT_COMMANDS a message.
const SPOT_COMMANDS = 16;
const unit = value => typeof value === 'number' && Number.isFinite(value) && value >= 0 && value <= 1;
// A spot outcome main carries out: enemy_met (two bodies near a player met), or command_lost
// (a far bot displaced off a spot a player commanded tells that player: names <= 240 chars).
const shortText = (value, empty = false) => typeof value === 'string' && value.length <= 240 && (empty || value.length > 0);
function validSpotCommand(row) {
    if (row?.kind === 'command_lost') return Number.isSafeInteger(row.botId) && row.botId > 0 && Number.isSafeInteger(row.playerId)
        && row.playerId > 0 && shortText(row.botName) && shortText(row.spotName) && shortText(row.holder, true);
    return !!row && typeof row === 'object' && row.kind === 'enemy_met' && typeof row.key === 'string' && row.key.length > 0
        && row.key.length <= 240 && Number.isSafeInteger(row.at) && row.at > 0 && ['revenge', 'clan_war'].includes(row.reason)
        && Number.isSafeInteger(row.actorId) && row.actorId > 0 && Number.isSafeInteger(row.peerId) && row.peerId > 0
        && row.actorId !== row.peerId && unit(row.roll) && unit(row.chance);
}

// The message and page limits are UTF-8 bytes of the value's JSON. They are
// counted here without building the text: stringifying a ~19 KB bot state
// only to measure it left ~30 KB of garbage on main per sized row. The count
// equals Buffer.byteLength(JSON.stringify(value)) (Infinity where that throws
// or yields nothing), so pages split exactly as before. Plain objects (Object
// or null prototype, not an array, no toJSON) and plain arrays (Array
// prototype) are walked; anything else (a toJSON, Date, Map, typed arrays,
// class instances, very deep values) is measured by JSON.stringify itself.
// The walk assumes no enumerable property was added to Object.prototype (for
// ... in would count it): Object.keys would be exact but allocates a key list
// per object.
function stringBytes(text) {
    // Most keys and values are printable ASCII without a quote or backslash:
    // one byte a character, found by the cheaper scan first.
    const length = text.length;
    let i = 0;
    for (; i < length; i++) {
        const c = text.charCodeAt(i);
        if (c < 0x20 || c > 0x7e || c === 0x22 || c === 0x5c) break;
    }
    if (i === length) return length + 2;
    let bytes = i + 2;
    for (; i < length; i++) {
        const c = text.charCodeAt(i);
        if (c < 0x80) bytes += c >= 0x20 ? (c === 0x22 || c === 0x5c ? 2 : 1)
            : c === 8 || c === 9 || c === 10 || c === 12 || c === 13 ? 2 : 6;
        else if (c < 0x800) bytes += 2;
        else if (c < 0xd800 || c > 0xdfff) bytes += 3;
        else if (c <= 0xdbff && (text.charCodeAt(i + 1) & 0xfc00) === 0xdc00) { bytes += 4; i++; }
        else bytes += 6; // a lone surrogate is written as \uXXXX
    }
    return bytes;
}

function numberBytes(n) {
    if (Number.isInteger(n) && n > -1e21 && n < 1e21) {
        const x = n < 0 ? -n : n, sign = n < 0 ? 1 : 0;
        if (x < 1e5) return sign + (x < 10 ? 1 : x < 100 ? 2 : x < 1e3 ? 3 : x < 1e4 ? 4 : 5);
        if (x < 1e10) return sign + (x < 1e6 ? 6 : x < 1e7 ? 7 : x < 1e8 ? 8 : x < 1e9 ? 9 : 10);
        if (x < 1e15) return sign + (x < 1e11 ? 11 : x < 1e12 ? 12 : x < 1e13 ? 13 : x < 1e14 ? 14 : 15);
        return sign + (x < 1e16 ? 16 : x < 1e17 ? 17 : x < 1e18 ? 18 : x < 1e19 ? 19 : x < 1e20 ? 20 : 21);
    }
    return Number.isFinite(n) ? String(n).length : 4;
}

// JSON.stringify measures the value as the member `key` of a holder, so a
// toJSON gets the key it would get on the wire; `{}` means the value is left
// out.
function stringifiedBytes(value, key) {
    const name = String(key), text = JSON.stringify({ [name]: value });
    return text.length === 2 ? -1 : Buffer.byteLength(text) - stringBytes(name) - 3;
}

const keyBytesCache = new Map();
function keyBytes(text) {
    let bytes = keyBytesCache.get(text);
    if (bytes !== undefined) return bytes;
    bytes = stringBytes(text) + 2;
    if (keyBytesCache.size < 4096) keyBytesCache.set(text, bytes);
    return bytes;
}

// -1: a value JSON leaves out (undefined, a function, a symbol).
const WALK_DEPTH = 64;
function valueBytes(value, key, depth) {
    const type = typeof value;
    if (type === 'number') return numberBytes(value);
    if (type === 'string') return stringBytes(value);
    if (type === 'boolean') return value ? 4 : 5;
    if (type !== 'object') {
        // JSON.stringify calls a toJSON on a callable or a bigint too.
        if (type === 'bigint' || type === 'function' && value.toJSON !== undefined) return stringifiedBytes(value, key);
        return -1;
    }
    if (value === null) return 4;
    if (depth < WALK_DEPTH && value.toJSON === undefined) {
        const proto = Object.getPrototypeOf(value);
        if (!Array.isArray(value)) {
            if (proto === Object.prototype || proto === null) {
                let bytes = 1;
                for (const field in value) {
                    const v = value[field];
                    const t = typeof v;
                    if (t === 'number') bytes += keyBytes(field) + numberBytes(v);
                    else if (t === 'string') bytes += keyBytes(field) + stringBytes(v);
                    else if (t === 'boolean') bytes += keyBytes(field) + (v ? 4 : 5);
                    else if (v === null) bytes += keyBytes(field) + 4;
                    else if (t === 'undefined') continue;
                    else {
                        const size = valueBytes(v, field, depth + 1);
                        if (size >= 0) bytes += keyBytes(field) + size;
                    }
                }
                return bytes === 1 ? 2 : bytes;
            }
        } else if (proto === Array.prototype) {
            const length = value.length;
            let bytes = length > 1 ? length + 1 : 2;
            for (let i = 0; i < length; i++) {
                const v = value[i];
                const t = typeof v;
                if (t === 'number') bytes += numberBytes(v);
                else if (t === 'string') bytes += stringBytes(v);
                else if (t === 'boolean') bytes += v ? 4 : 5;
                else if (v === null) bytes += 4;
                else {
                    const size = valueBytes(v, i, depth + 1);
                    bytes += size < 0 ? 4 : size;
                }
            }
            return bytes;
        }
    }
    return stringifiedBytes(value, key);
}

function byteLength(value) {
    try {
        const size = valueBytes(value, '', 0);
        return size < 0 ? Infinity : size;
    } catch (_) {
        return Infinity;
    }
}

function validRaidAssessment(joint, sources) {
    const a = joint.raidAssessment;
    if (joint.objective?.opportunisticRaid !== true || joint.objective.sourceKind !== 'raid'
        || !a || typeof a !== 'object' || Array.isArray(a) || typeof a.ready !== 'boolean'
        || typeof a.reason !== 'string' || !/^[a-z_]{1,80}$/.test(a.reason)
        || Object.keys(a).some(key => !['ready', 'reason', 'seconds', 'grossDps', 'regen', 'healing', 'shotPlans', 'kits', 'supplies',
            'reasons', 'unchecked', 'defense', 'healingRequired', 'workMs', 'targetSelection'].includes(key))) return false;
    if (['seconds', 'grossDps', 'regen', 'healing', 'healingRequired', 'workMs'].some(key => a[key] !== undefined
        && (typeof a[key] !== 'number' || !Number.isFinite(a[key]) || a[key] < 0))) return false;
    const ids = new Set(sources.map(s => Number(s.characterId)));
    if (a.targetSelection !== undefined) {
        const t = a.targetSelection, candidates = joint.objective.raidCandidateIds;
        if (!t || typeof t !== 'object' || Array.isArray(t) || !validRaidCandidates(candidates)
            || Object.keys(t).some(k => !['bossId','considered','rejected','unknown','fullForecast','seconds','netDps'].includes(k))
            || !Number.isSafeInteger(t.bossId) || typeof t.fullForecast !== 'boolean'
            || (t.fullForecast ? !candidates.includes(t.bossId) : t.bossId !== 0 || a.ready)
            || ['considered','unknown'].some(k => !Number.isSafeInteger(t[k]) || t[k] < 0 || t[k] > candidates.length)
            || !t.rejected || typeof t.rejected !== 'object' || Array.isArray(t.rejected)
            || Object.keys(t.rejected).some(k => !['raid_level','raid_damage_below_regeneration','raid_fight_too_long'].includes(k))
            || Object.values(t.rejected).some(n => !Number.isSafeInteger(n) || n < 0)
            || Object.values(t.rejected).reduce((n,v) => n + v, 0) + t.unknown > t.considered
            || ['seconds','netDps'].some(k => t[k] !== undefined && (typeof t[k] !== 'number' || !Number.isFinite(t[k]) || t[k] < 0))) return false;
    }
    for (const key of ['reasons', 'unchecked']) {
        const list = a[key];
        if (list !== undefined && (!Array.isArray(list) || list.length > 16
            || new Set(list).size !== list.length || list.some(r => typeof r !== 'string' || !/^[a-z_]{1,80}$/.test(r)))) return false;
    }
    if (a.reasons !== undefined && (a.ready ? a.reasons.length !== 0
        : a.reasons[0] !== a.reason)) return false;
    if (a.ready && a.unchecked?.length) return false;
    if (a.defense !== undefined) {
        const d = a.defense, keys = ['tankId', 'pDef', 'maxHp', 'requiredHp', 'bossDps', 'guardDps'];
        if (!d || typeof d !== 'object' || Array.isArray(d) || Object.keys(d).length !== keys.length
            || Object.keys(d).some(k => !keys.includes(k)) || !ids.has(d.tankId)
            || keys.slice(1).some(k => typeof d[k] !== 'number' || !Number.isFinite(d[k]) || d[k] < 0)) return false;
    }
    if (a.shotPlans !== undefined && (!Array.isArray(a.shotPlans) || a.shotPlans.length > 9
        || a.shotPlans.some(p => !p || !ids.has(p.id) || !Number.isSafeInteger(p.selfId) || p.selfId <= 0
            || ['stock', 'required', 'perAction'].some(key => !Number.isSafeInteger(p[key]) || p[key] < 0)))) return false;
    if (a.supplies !== undefined && (!Array.isArray(a.supplies) || a.supplies.length > 9
        || new Set(a.supplies.map(p => p?.id)).size !== a.supplies.length
        || a.supplies.some(p => !p || !ids.has(p.id) || !Number.isSafeInteger(p.selfId) || p.selfId <= 0
            || ['target', 'missing'].some(key => !Number.isSafeInteger(p[key]) || p[key] < 0)
            || p.available !== undefined && (!Number.isSafeInteger(p.available) || p.available < 0)
            || ['price', 'cost', 'cash'].some(key => typeof p[key] !== 'number' || !Number.isFinite(p[key]) || p[key] < 0)
            || p.reserveCost !== undefined && (typeof p.reserveCost !== 'number' || !Number.isFinite(p.reserveCost) || p.reserveCost < 0)
            || Object.keys(p).some(key => !['id', 'selfId', 'target', 'missing', 'available', 'price', 'cost', 'reserveCost', 'cash'].includes(key))))) return false;
    if (a.kits !== undefined && (!Array.isArray(a.kits) || a.kits.length !== sources.length
        || new Set(a.kits.map(row => row?.[0])).size !== sources.length
        || a.kits.some(row => !Array.isArray(row) || row.length !== 2 || !ids.has(row[0])
            || typeof row[1] !== 'string' || row[1].length > 256))) return false;
    return !a.ready || a.seconds > 0 && a.grossDps > a.regen && a.shotPlans?.length >= 6 && !!a.kits
        && !a.supplies?.some(p => p.available !== undefined && p.available < p.missing || (p.reserveCost ?? p.cost) > p.cash);
}

// A forming verdict (PartyGoalPolicy.formingVerdict): distinct accepted ids of the roster's
// sources; no goals.
function validFormingVerdict(joint, sources) {
    const ids = sources.map(source => source?.characterId), accepted = joint.formingAccepted;
    return Object.keys(joint).every(key => key === 'formingAccepted' || key === 'formingSpotId')
        && (joint.formingSpotId === undefined || typeof joint.formingSpotId === 'string'
            && joint.formingSpotId.length > 0 && joint.formingSpotId.length <= 160 && accepted.length >= 2)
        && accepted.length <= ids.length && new Set(accepted).size === accepted.length
        && accepted.every(id => Number.isSafeInteger(id) && ids.includes(id));
}

// Main reconstructs the lifecycle input from its admitted native state and
// the acquisition fields. The worker's full plannedState is useful locally
// for combat, but is redundant on the wire when a large bag exceeds the cap.
function omitPlannedStates(message) {
    if (message?.type !== 'command_request') return false;
    const requests = message.payload?.requests;
    if (!Array.isArray(requests) || requests.some(row => row?.kind !== 'lifecycle')) return false;
    let changed = false;
    const compact = requests.map(request => {
        if (!request.precomputedPlan?.plannedState) return request;
        const plan = { ...request.precomputedPlan };
        delete plan.plannedState;
        changed = true;
        return { ...request, precomputedPlan: plan };
    });
    if (changed) message.payload = { ...message.payload, requests: compact };
    return changed;
}

function envelope(type, workerEpoch, payload = {}, msgId = null) {
    return {
        version: PROTOCOL_VERSION,
        type,
        msgId: msgId || `${workerEpoch || 'cold'}:${Date.now()}:${Math.random().toString(36).slice(2, 10)}`,
        workerEpoch: String(workerEpoch || ''),
        sentAt: Date.now(),
        payload
    };
}

// The JSON size of an envelope whose payload size is already known: the
// envelope with an empty payload ("{}", 2 bytes) plus the payload's size.
function envelopeBytes(message, payloadBytes) {
    return byteLength({ ...message, payload: {} }) - 2 + payloadBytes;
}

function competitionEvent(event, at) {
    return !!event && typeof event === 'object' && !Array.isArray(event)
        && event.at === at && typeof event.key === 'string' && event.key.length > 0
        && typeof event.action === 'string' && event.action.length > 0
        && Number.isSafeInteger(event.actor?.id) && event.actor.id > 0
        && Number.isSafeInteger(event.peer?.id) && event.peer.id > 0;
}

function competitionFrame(value) {
    return !!value && typeof value === 'object' && !Array.isArray(value)
        && Number.isSafeInteger(value.frameId) && value.frameId > 0
        && Number.isSafeInteger(value.at) && value.at > 0
        && Array.isArray(value.events) && value.events.length <= 160
        && value.events.every(event => competitionEvent(event, value.at));
}

function competitionReceipt(value) {
    return !!value && typeof value === 'object' && !Array.isArray(value)
        && Number.isSafeInteger(value.frameId) && value.frameId > 0
        && Number.isSafeInteger(value.at) && value.at > 0
        && ['accepted', 'deferred', 'observed', 'expired'].includes(value.status);
}

function validateEnvelope(message, direction, options = {}) {
    if (!message || typeof message !== 'object' || Array.isArray(message)) {
        return { ok: false, reason: 'invalid_envelope' };
    }
    if (Number(message.version) !== PROTOCOL_VERSION) return { ok: false, reason: 'protocol_version' };
    const allowed = direction === 'main' ? MAIN_TYPES : WORKER_TYPES;
    if (!allowed.has(String(message.type || ''))) return { ok: false, reason: 'message_type' };
    if (!message.msgId || typeof message.msgId !== 'string' || message.msgId.length > 160) {
        return { ok: false, reason: 'message_id' };
    }
    if (!message.workerEpoch || typeof message.workerEpoch !== 'string' || message.workerEpoch.length > 160) {
        return { ok: false, reason: 'worker_epoch' };
    }
    if (options.workerEpoch && message.workerEpoch !== options.workerEpoch) {
        return { ok: false, reason: 'stale_epoch' };
    }
    if (!message.payload || typeof message.payload !== 'object' || Array.isArray(message.payload)) {
        return { ok: false, reason: 'invalid_payload' };
    }
    if (message.type === 'seven_signs') {
        const { entries, reset, restrict, votes, event } = message.payload;
        if (event != null && (!Number.isSafeInteger(event.cycle) || !Number.isInteger(event.period)
            || event.period < 0 || event.period > 3 || !Number.isFinite(event.dusk) || event.dusk < 0 || event.dusk > 1)
            || votes != null && (!Array.isArray(votes) || votes.length !== entries?.length || votes.length > 4096
            || votes.some(v => !Array.isArray(v) || v.length !== 2 || !Number.isInteger(v[0]) || v[0] < 0 || v[0] > 2
                || !Number.isInteger(v[1]) || v[1] < 0 || v[1] > 3))) return { ok: false, reason: 'invalid_seven_signs' };
        if (!Array.isArray(entries) || entries.length > 4096 || typeof reset !== 'boolean' || typeof restrict !== 'boolean'
            || entries.some(pair => !Array.isArray(pair) || pair.length !== 2 || !Number.isSafeInteger(pair[0]) || pair[0] <= 0
                || !Number.isInteger(pair[1]) || pair[1] < 0 || pair[1] > 7)) return { ok: false, reason: 'invalid_seven_signs' };
    }
    if (message.type === 'autopilot_plan_request') {
        const { state, permissions } = message.payload;
        if (!Number.isSafeInteger(state?.characterId) || state.characterId <= 0 || !Number.isInteger(state.level)
            || !state.stats || !state.inventory || typeof permissions?.changeEquipment !== 'boolean' || typeof permissions?.marketTrade !== 'boolean')
            return { ok: false, reason: 'invalid_autopilot_request' };
    }
    if (message.type === 'party_goal_request') {
        const payload = message.payload;
        const paged = payload.pageIndex !== undefined || payload.pageCount !== undefined;
        const party = paged && payload.pageIndex > 0
            ? { partyId: payload.partyId, memberIds: payload.members?.map(state => state?.characterId),
                leaderId: payload.members?.[0]?.characterId } : payload.party;
        if (!(PartyGoalCalculation ||= require('./PartyGoalCalculation')).validMembers(party, payload.members, paged)
            || party?.stats?.objective?.raidCandidateIds !== undefined
                && (!validRaidCandidates(party.stats.objective.raidCandidateIds)
                    || party.stats.objective.opportunisticRaid !== true || party.stats.objective.sourceKind !== 'raid')
            || paged && (!Number.isSafeInteger(payload.pageIndex) || !Number.isSafeInteger(payload.pageCount)
                || payload.pageCount < 1 || payload.pageCount > Expedition.MAX_MEMBERS || payload.pageIndex < 0
                || payload.pageIndex >= payload.pageCount || payload.members.length !== 1
                || payload.pageIndex === 0 && payload.pageCount !== payload.party.memberIds.length
                || payload.pageIndex > 0 && payload.party !== undefined)
            || !Array.isArray(payload.escrows) || payload.escrows.length !== payload.members.length
            || payload.escrows.some(value => typeof value !== 'number' || !Number.isFinite(value) || value < 0)
            || !Number.isSafeInteger(payload.timestamp) || payload.timestamp <= 0
            || !Number.isSafeInteger(payload.replyBy) || payload.replyBy <= 0
            || (!RealClock.isAccelerated() && payload.replyBy < payload.timestamp))
            return { ok: false, reason: 'invalid_party_goal_request' };
    }
    if (message.type === 'party_goal_result') {
        const payload = message.payload;
        if (typeof payload.ok !== 'boolean' || (payload.ok
            ? !Array.isArray(payload.sources) || payload.sources.length < 1
                || payload.sources.length > Expedition.capacity(payload.joint?.objective)
                || !payload.joint || typeof payload.joint !== 'object' || Array.isArray(payload.joint)
                || (Array.isArray(payload.joint.formingAccepted) ? !validFormingVerdict(payload.joint, payload.sources)
                    : !Array.isArray(payload.joint.memberGoals) || payload.joint.memberGoals.length !== payload.sources.length
                    || Object.keys(payload.joint).some(key => !['objective', 'memberGoals', 'wishFocus', 'dormantWishes',
                        'raidAssessment'].includes(key))
                    || payload.joint.raidAssessment !== undefined && !validRaidAssessment(payload.joint, payload.sources))
            : typeof payload.reason !== 'string')) return { ok: false, reason: 'invalid_party_goal_result' };
    }
    if (message.type === 'spot_command' && (!Array.isArray(message.payload.commands) || !message.payload.commands.length
        || message.payload.commands.length > SPOT_COMMANDS || !message.payload.commands.every(validSpotCommand))) {
        return { ok: false, reason: 'invalid_spot_command' };
    }
    const meeting = ['command_request', 'command_ack'].includes(message.type)
        && (message.payload.requests || message.payload.results || []).some(row => row?.kind === 'meeting');
    if (meeting && (byteLength(message) > 768
        || !(message.payload.requests || message.payload.results).every(row => meetingIdentity(row)))) {
        return { ok: false, reason: 'invalid_meeting_command' };
    }
    // Serialising a page only to measure it costs as much as building it.
    // A sender that sized the page while building it passes that size, and
    // stamps the measured size on the message so the receiver can skip it.
    const bytes = Number.isFinite(options.bytes) && options.bytes >= 0 ? options.bytes : byteLength(message);
    if (!Number.isFinite(bytes) || bytes > Number(options.maxBytes || MAX_MESSAGE_BYTES)) {
        return { ok: false, reason: 'message_too_large', bytes };
    }
    if (message.type === 'heartbeat' && message.payload.competition
        && Object.prototype.hasOwnProperty.call(message.payload.competition, 'frame')
        && !competitionFrame(message.payload.competition.frame)) {
        return { ok: false, reason: 'invalid_competition_frame' };
    }
    if (message.type === 'competition_release' && (message.payload.events !== undefined
        && (!Array.isArray(message.payload.events) || message.payload.events.length > 160)
        || message.payload.receipt !== undefined && (!Array.isArray(message.payload.events)
            || !competitionReceipt(message.payload.receipt)))) {
        return { ok: false, reason: 'invalid_competition_receipt' };
    }

    const batchFields = {
        snapshot_page: 'rows',
        worker_presence_request: 'rows',
        worker_repair_request: 'rows',
        worker_presence_ack: 'results',
        worker_repair_ack: 'results',
        clan_social_page: 'rows',
        catalog_page: 'rows',
        proposal_batch: 'proposals',
        commit_ack: 'results',
        command_request: 'requests',
        command_ack: 'results'
    };
    const batchField = batchFields[message.type];
    const batch = batchField ? message.payload[batchField] : null;
    if (batchField && (!Array.isArray(batch) || batch.length > Number(options.maxBatch || MAX_BATCH))) {
        return { ok: false, reason: 'batch_size' };
    }
    if (message.type === 'commit_ack') {
        const ids = new Set();
        for (const result of batch) {
            const identity = commitAckIdentity(result);
            if (!identity || ids.has(identity.characterId)) return { ok: false, reason: 'invalid_commit_ack' };
            ids.add(identity.characterId);
        }
    }
    if (message.type === 'worker_presence_request' || message.type === 'worker_repair_request') {
        const ids = new Set(), edges = new Set();
        for (const row of batch) {
            const repair = message.type === 'worker_repair_request';
            const checkpoint = safetyCheckpoint(repair ? row?.checkpoint : row);
            if (!checkpoint || ids.has(checkpoint.characterId)
                || (repair && (!['state', 'orphan'].includes(row.kind)
                    || typeof row.edgeId !== 'string' || !row.edgeId || row.edgeId.length > 200
                    || edges.has(row.edgeId) || !Number.isSafeInteger(row.expectedWorkerVersion)
                    || row.expectedWorkerVersion < 0))) {
                return { ok: false, reason: 'invalid_safety_row' };
            }
            ids.add(checkpoint.characterId);
            if (repair) edges.add(row.edgeId);
        }
    }
    if (message.type === 'worker_presence_ack' || message.type === 'worker_repair_ack') {
        const safety = message.payload.safety, ids = new Set();
        const version = value => Number.isSafeInteger(value) && value >= 0;
        const reason = value => typeof value === 'string' && value.length > 0;
        const status = value => value && ['covered', 'deferred', 'ineligible', 'uncovered'].includes(value.status)
            && reason(value.reason);
        if (!safety || !['stateRepairs', 'coverageRepairs', 'orphanRepairs'].every(key => version(safety[key]))) {
            return { ok: false, reason: 'invalid_safety_totals' };
        }
        for (const result of batch) {
            const checkpoint = safetyCheckpoint(result?.checkpoint);
            const observed = result?.observedCheckpoint;
            const observedCheckpoint = safetyCheckpoint(observed);
            const repair = message.type === 'worker_repair_ack';
            if (!checkpoint || checkpoint.characterId !== result.characterId || ids.has(result.characterId)
                || !version(result.workerVersion) || (observed !== null
                    && (!observedCheckpoint || observedCheckpoint.characterId !== result.characterId))
                || (repair ? !['state', 'orphan'].includes(result.kind)
                    || typeof result.edgeId !== 'string' || !result.edgeId || result.edgeId.length > 200
                    || !['accepted', 'covered', 'deferred', 'stale', 'ineligible'].includes(result.status)
                    || !reason(result.reason)
                    : !status(result.normal))) {
                return { ok: false, reason: 'invalid_safety_receipt' };
            }
            ids.add(result.characterId);
        }
    }
    return { ok: true, bytes };
}

const CHECKPOINT_FIELDS = Object.freeze(['characterId', 'phase', 'activity', 'simulationRevision', 'activityStartedAt',
    'nextResolveAt', 'lastResolvedAt', 'lastHotAt', 'updatedAt']);

function safetyCheckpoint(value) {
    if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
    const nested = value.simulation !== undefined;
    const number = raw => {
        if (raw === undefined || raw === null) return 0;
        if (typeof raw !== 'number' && (typeof raw !== 'string' || !raw.trim())) return NaN;
        const parsed = Number(raw);
        return Number.isSafeInteger(parsed) && parsed >= 0 ? parsed : NaN;
    };
    const checkpoint = {
        characterId: number(value.characterId), phase: value.phase, activity: value.activity,
        simulationRevision: number(nested ? value.simulation?.revision : value.simulationRevision),
        activityStartedAt: number(nested ? value.timing?.activityStartedAt : value.activityStartedAt),
        nextResolveAt: number(nested ? value.timing?.nextResolveAt : value.nextResolveAt),
        lastResolvedAt: number(nested ? value.timing?.lastResolvedAt : value.lastResolvedAt),
        lastHotAt: number(nested ? value.timing?.lastHotAt : value.lastHotAt),
        updatedAt: number(value.updatedAt)
    };
    if (!checkpoint.characterId || typeof checkpoint.phase !== 'string' || !checkpoint.phase
        || typeof checkpoint.activity !== 'string' || !checkpoint.activity
        || CHECKPOINT_FIELDS.some(key => typeof checkpoint[key] === 'number' && !Number.isFinite(checkpoint[key]))) return null;
    return checkpoint;
}

function sameSafetyCheckpoint(left, right) {
    const a = safetyCheckpoint(left), b = safetyCheckpoint(right);
    return !!a && !!b && CHECKPOINT_FIELDS.every(key => a[key] === b[key]);
}

// The steps a `review` command runs after a far bot's commit: main names them
// on the commit ack, the worker sends the command with their inputs.
const REVIEW_STEPS = Object.freeze(['plan', 'buff', 'training']);

function commandCheckpoint(value) {
    if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
    // Native snapshots have nested revision/timing; absent native values use
    // the same conservative defaults as safety snapshots. Flat wire input (a
    // row or a checkpoint: a flat revision and no nested `simulation`) must
    // carry every typed field and cannot obtain those defaults. A state that
    // also carries a flat revision copy reads its nested one, as
    // safetyCheckpoint does.
    const flat = value.simulation === undefined && Object.prototype.hasOwnProperty.call(value, 'simulationRevision');
    let checkpoint;
    if (flat) {
        if (!CHECKPOINT_FIELDS.every(key => Object.prototype.hasOwnProperty.call(value, key))) return null;
        checkpoint = Object.fromEntries(CHECKPOINT_FIELDS.map(key => [key, value[key]]));
    } else {
        // Not flat = nested, also without a `simulation` (revision 0).
        checkpoint = safetyCheckpoint(value.simulation ? value : { ...value, simulation: {} });
        if (!checkpoint) return null;
    }
    const integers = ['characterId', 'simulationRevision', 'activityStartedAt', 'nextResolveAt',
        'lastResolvedAt', 'lastHotAt', 'updatedAt'];
    if (!integers.every(key => Number.isSafeInteger(checkpoint[key]) && checkpoint[key] >= 0)
        || checkpoint.characterId === 0
        || !['phase', 'activity'].every(key => typeof checkpoint[key] === 'string' && checkpoint[key])) return null;
    return checkpoint;
}

function sameCommandCheckpoint(left, right) {
    const a = commandCheckpoint(left), b = commandCheckpoint(right);
    return !!a && !!b && CHECKPOINT_FIELDS.every(key => a[key] === b[key]);
}

function meetingIdentity(value) {
    if (!value || value.kind !== 'meeting' || !Number.isSafeInteger(value.characterId) || value.characterId <= 0
        || typeof value.commandId !== 'string' || !value.commandId || value.commandId.length > 80) return null;
    if (value.frame !== undefined) {
        const frame = value.frame;
        if (!Array.isArray(frame) || frame.length !== 5 || ![1, 2].includes(frame[0]) || frame[1] !== value.commandId
            || !Number.isSafeInteger(frame[2]) || !Number.isSafeInteger(frame[3]) || frame[3] < 1 || frame[3] > 4
            || frame[2] < 0 || frame[2] >= frame[3] || typeof frame[4] !== 'string') return null;
    } else if (typeof value.ok !== 'boolean' || !Number.isSafeInteger(value.pageIndex)
        || value.pageIndex < -1 || value.pageIndex > 3) return null;
    return { characterId: value.characterId, commandId: value.commandId, kind: 'meeting' };
}

// Evidence on a refusal is advisory. Size the complete wire envelope, whose
// epoch and message ID can be much longer than the result row itself, and
// keep the refusal even when neither evidence form fits the meeting limit.
function fitMeetingAck(message, fallback) {
    const results = message?.type === 'command_ack' && message.payload?.results;
    if (!Array.isArray(results) || results.length !== 1 || !meetingIdentity(results[0])
        || results[0].ok !== false || !(results[0].priceEvidence || results[0].saleFingerprint || results[0].ownerChange)
        || byteLength(message) <= 768) return message;
    const { priceEvidence, saleFingerprint, ownerChange, ...result } = results[0];
    if (fallback) {
        const candidate = { ...message, payload: { ...message.payload, results: [{ ...result, priceEvidence: fallback }] } };
        if (byteLength(candidate) <= 768) return candidate;
    }
    return { ...message, payload: { ...message.payload, results: [result] } };
}
function commandIdentity(value) {
    if (value?.kind === 'meeting') return meetingIdentity(value);
    if (!value || typeof value !== 'object' || Array.isArray(value)
        || !Number.isSafeInteger(value.characterId) || value.characterId <= 0
        || typeof value.commandId !== 'string' || !value.commandId || value.commandId.length > 160) return null;
    if (!value.commandCheckpoint || !CHECKPOINT_FIELDS.every(key =>
        Object.prototype.hasOwnProperty.call(value.commandCheckpoint, key))) return null;
    const checkpoint = commandCheckpoint(value.commandCheckpoint);
    if (!checkpoint || checkpoint.characterId !== value.characterId || checkpoint.phase !== 'cold'
        || (value.state !== undefined && (!value.state || typeof value.state !== 'object'
            || Array.isArray(value.state) || value.state.characterId !== value.characterId))) return null;
    // A lifecycle request carries the state it was computed on; a review (the
    // far bot's own actions after its commit) carries none, main reads its cache.
    if (value.kind !== undefined && !(value.kind === 'lifecycle'
        ? value.state && sameCommandCheckpoint(value.state, checkpoint)
        : value.kind === 'review' && value.state === undefined)) return null;
    return { characterId: value.characterId, commandId: value.commandId, checkpoint };
}

// A commit ack names its step: the bot and the proposal (the kernel's
// characterId:startedAt).
function commitAckIdentity(result) {
    if (!result || typeof result !== 'object' || Array.isArray(result) || typeof result.ok !== 'boolean'
        || !Number.isSafeInteger(result.characterId) || result.characterId <= 0
        || typeof result.proposalId !== 'string' || !result.proposalId || result.proposalId.length > 240) return null;
    return { characterId: result.characterId, proposalId: result.proposalId };
}

// The state main cached for an ok commit ack that carries the commit's numbers
// instead of the state (ColdSimulationCoordinator ackNumbers): the proposal's
// own state with the bag main committed (ColdSimulationOwner canonicalizes it),
// released to main, with the row's clock and revisions. The ack
// names the bag's revision as the row does; the state calls it bagRevision
// (Database.stateRevisions, main-only). Null when a number is not one.
function committedState(proposed, ack) {
    const numbers = ['revision', 'updatedAt', 'inventoryRevision', 'skillsRevision', 'hennaRevision'];
    if (!proposed || !ack || !numbers.every(key => Number.isSafeInteger(ack[key]) && ack[key] >= 0)) return null;
    return { ...proposed, inventory: InventorySummary.canonicalize(proposed.inventory),
        simulation: { revision: ack.revision },
        bagRevision: ack.inventoryRevision, skillsRevision: ack.skillsRevision, hennaRevision: ack.hennaRevision,
        updatedAt: ack.updatedAt };
}

// A refused commit is stale when its reason or, for an aborted atomic group,
// its detail names a stale fence (e.g. party_revision_stale).
function staleRefusal(result) {
    return `${result?.reason || ''} ${result?.detail || ''}`.includes('stale');
}

// Large expeditions share one admission, party change and boss snapshot. Keep
// that object once on the wire instead of charging its JSON size per member.
function compactAtomicGroups(proposals) {
    const groups = new Map();
    return proposals.map(proposal => {
        const group = proposal.atomicGroup;
        if (!group || typeof group.id !== 'string') return proposal;
        if (groups.get(group.id) === group) {
            const { atomicGroup, ...rest } = proposal;
            return { ...rest, atomicGroupRef: group.id };
        }
        groups.set(group.id, group);
        return proposal;
    });
}

function expandAtomicGroups(proposals) {
    const groups = new Map(proposals.filter(p => p.atomicGroup && typeof p.atomicGroup.id === 'string')
        .map(p => [p.atomicGroup.id, p.atomicGroup]));
    return proposals.map(proposal => {
        if (proposal.atomicGroupRef === undefined) return proposal;
        const group = groups.get(proposal.atomicGroupRef);
        if (proposal.atomicGroup || typeof proposal.atomicGroupRef !== 'string'
            || !group || !Array.isArray(group.memberIds) || !group.memberIds.includes(proposal.characterId)) {
            throw new Error('invalid_atomic_group_reference');
        }
        const { atomicGroupRef, ...rest } = proposal;
        return { ...rest, atomicGroup: group };
    });
}

module.exports = {
    PROTOCOL_VERSION,
    MAX_BATCH,
    MAX_MESSAGE_BYTES,
    envelope,
    envelopeBytes,
    validateEnvelope,
    commitAckIdentity,
    committedState,
    staleRefusal,
    CHECKPOINT_FIELDS,
    safetyCheckpoint,
    sameSafetyCheckpoint,
    commandCheckpoint,
    sameCommandCheckpoint,
    commandIdentity,
    REVIEW_STEPS,
    meetingIdentity,
    fitMeetingAck,
    byteLength,
    compactAtomicGroups,
    expandAtomicGroups,
    omitPlannedStates,
    competitionEvent
};
