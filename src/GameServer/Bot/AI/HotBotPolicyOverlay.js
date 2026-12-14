const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPolicyOverlayConstants', 'botPolicyOverlayCanRestorePull',
    'botPolicyOverlayNormalizePriorities', 'botPolicyOverlayNormalizeStance',
    'botPolicyOverlayNormalizeBuffPolicy',
    'botPolicyOverlayMerge', 'botPolicyOverlayExpiresInSec'
])();

const C = addon.botPolicyOverlayConstants();
const {
    defaultTtlMs: DEFAULT_TTL_MS,
    maxSkillWeight: MAX_SKILL_WEIGHT,
    maxBuffPolicies: MAX_BUFF_POLICIES,
    stances: STANCES
} = C;

const now = () => Date.now();
const pullValue = (value) => Number(value || 0) || null;
const priorityEntries = (value) => (!value || typeof value !== 'object'
    ? []
    : Object.entries(value).map(([skillId, weight]) => ({ skillId: Number(skillId), weight: Number(weight) || 0 })));
const priorityObject = (entries) => {
    const out = {};
    for (const e of entries) out[e.skillId] = e.weight;
    return out;
};

function partyCompanionService() {
    try { return invoke('GameServer/Bot/AI/PartyCompanionService'); } catch { return null; }
}

function restorePullPolicy(session, overlay) {
    const leader = overlay?.ownerSession, restore = overlay?.pullRestore, applied = overlay?.pullApplied;
    const service = partyCompanionService();
    if (!leader || !restore || !applied || !service?.getSettings || !service?.updateSettings) return;
    const current = service.getSettings(leader);
    if (!addon.botPolicyOverlayCanRestorePull(
        current?.pullMode ? String(current.pullMode) : undefined,
        Number(current?.pullerId || 0),
        applied.mode ? String(applied.mode) : undefined,
        Number(applied.pullerId || 0)
    )) return;
    service.updateSettings(leader, { pullMode: restore.pullMode || 'auto', pullerId: pullValue(restore.pullerId) });
    service.refreshPanel?.(leader);
}

const normalizePriorities = (value) => (!value || typeof value !== 'object'
    ? {}
    : priorityObject(addon.botPolicyOverlayNormalizePriorities(priorityEntries(value))));

const normalizeStance = (value) => addon.botPolicyOverlayNormalizeStance(value ? String(value) : undefined) ?? null;

function normalizeBuffPolicy(value) {
    const ok = Boolean(value && typeof value === 'object');
    return addon.botPolicyOverlayNormalizeBuffPolicy(
        ok,
        ok && Array.isArray(value.excluded) ? value.excluded.map((e) => String(e || '')) : undefined,
        ok && Array.isArray(value.allowed) ? value.allowed.map((e) => String(e || '')) : undefined
    );
}

function prune(session) {
    const overlay = session?.hotPolicyOverlay;
    if (!overlay) return null;
    if (Number(overlay.expiresAt || 0) > now()) return overlay;
    restorePullPolicy(session, overlay);
    delete session.hotPolicyOverlay;
    return null;
}

const get = (session) => prune(session);

function set(session, patch = {}, context = {}) {
    if (!session) return null;
    const currentNow = now();
    const previous = prune(session) || {};
    const rawBuff = patch.buffPolicy ?? previous.buffPolicy;
    const okBuff = Boolean(rawBuff && typeof rawBuff === 'object');
    const rawPull = patch.pull ?? previous.pull;
    const okPull = Boolean(rawPull && typeof rawPull === 'object');
    const rawStance = patch.combatStance ?? previous.combatStance;
    const merged = addon.botPolicyOverlayMerge({
        now: currentNow,
        rawReason: String(context.reason || patch.reason || previous.reason || 'player_request'),
        previousCreatedAt: Number(previous.createdAt || 0),
        requestedTtlMs: Number(patch.ttlMs ?? context.ttlMs ?? (previous.expiresAt ? previous.expiresAt - currentNow : DEFAULT_TTL_MS)),
        skillPriorities: priorityEntries(patch.skillPriorities ?? previous.skillPriorities),
        clearSkillPriorities: patch.skillPriorities === null,
        combatStance: rawStance ? String(rawStance) : undefined,
        clearCombatStance: patch.combatStance === null,
        hasBuffPolicy: okBuff,
        buffExcluded: okBuff && Array.isArray(rawBuff.excluded) ? rawBuff.excluded.map((e) => String(e || '')) : undefined,
        buffAllowed: okBuff && Array.isArray(rawBuff.allowed) ? rawBuff.allowed.map((e) => String(e || '')) : undefined,
        clearBuffPolicy: patch.buffPolicy === null,
        hasPull: okPull,
        pullPermission: okPull && typeof rawPull.permission === 'string' ? rawPull.permission : undefined,
        pullMode: okPull && typeof rawPull.mode === 'string' ? rawPull.mode : undefined,
        pullerId: okPull ? Number(rawPull.pullerId || 0) : 0,
        clearPull: patch.pull === null,
        hasPatchPull: patch.pull !== undefined,
        prevPullAppliedMode: previous.pullApplied?.mode ? String(previous.pullApplied.mode) : undefined,
        prevPullAppliedPullerId: previous.pullApplied?.pullerId ? Number(previous.pullApplied.pullerId) : undefined
    });
    const updated = {
        ...previous,
        ownerId: Number(context.ownerId || previous.ownerId || 0) || null,
        ownerName: context.ownerName || previous.ownerName || null,
        ownerSession: context.ownerSession || previous.ownerSession || null,
        pullRestore: context.pullRestore || previous.pullRestore || null,
        reason: merged.reason,
        createdAt: merged.createdAt,
        updatedAt: merged.updatedAt,
        expiresAt: merged.expiresAt,
        skillPriorities: priorityObject(merged.skillPriorities),
        combatStance: merged.combatStance ?? null,
        buffPolicy: merged.buffPolicy,
        pull: merged.pull ? {
            permission: merged.pull.permission ?? null,
            mode: merged.pull.mode ?? null,
            pullerId: merged.pull.pullerId ?? null
        } : null
    };
    if (merged.pullApplied) {
        updated.pullApplied = { mode: merged.pullApplied.mode, pullerId: merged.pullApplied.pullerId ?? null };
    } else if (patch.pull !== undefined) {
        updated.pullApplied = null;
    }
    session.hotPolicyOverlay = updated;
    return { ...updated, skillPriorities: { ...updated.skillPriorities }, pull: updated.pull && { ...updated.pull } };
}

function clear(session) {
    if (!session?.hotPolicyOverlay) return false;
    restorePullPolicy(session, session.hotPolicyOverlay);
    delete session.hotPolicyOverlay;
    return true;
}

const clearForDeath = (session) => clear(session);
const clearForCold = (session) => clear(session);
const clearForPartyDetach = (session) => clear(session);

function combatPolicy(session) {
    const overlay = get(session);
    return {
        skillPriorities: { ...(overlay?.skillPriorities || {}) },
        party: session?.partyCompanion === true || !!session?.hotBackgroundPartyId,
        stance: overlay?.combatStance || 'balanced'
    };
}

function status(session) {
    const overlay = get(session);
    if (!overlay) return null;
    return {
        ownerId: overlay.ownerId,
        ownerName: overlay.ownerName,
        reason: overlay.reason,
        createdAt: overlay.createdAt,
        updatedAt: overlay.updatedAt,
        expiresAt: overlay.expiresAt,
        expiresInSec: addon.botPolicyOverlayExpiresInSec(Number(overlay.expiresAt), now()),
        pull: overlay.pull ? { ...overlay.pull } : null,
        combatStance: overlay.combatStance || null,
        buffPolicy: {
            excluded: [...(overlay.buffPolicy?.excluded || [])],
            allowed: [...(overlay.buffPolicy?.allowed || [])]
        },
        skillPriorities: { ...(overlay.skillPriorities || {}) }
    };
}

module.exports = {
    DEFAULT_TTL_MS, MAX_SKILL_WEIGHT, MAX_BUFF_POLICIES, STANCES,
    clear, clearForCold, clearForDeath, clearForPartyDetach,
    combatPolicy, get, normalizePriorities, normalizeStance, normalizeBuffPolicy, set, status
};
