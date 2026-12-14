// Pure clan reputation and discipline. Scores never grant combat permission.
const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanSocialValidateEvidence', 'clanSocialDecayRelation', 'clanSocialStance',
    'clanSocialDiscipline', 'clanSocialApply', 'clanSocialCastleAssault', 'clanSocialBlendAssess'
]);
const HOUR = 3600000, DAY = HOUR * 24;
const LIMITS = { character: 128, clan: 32, recent: 256 };
const POS_EVENTS = new Set(['hunted_together', 'helped_in_combat', 'healed', 'resurrected', 'resources_received']);
const HARM_EVENTS = new Set(['mob_contested', 'attacked', 'killed', 'aided_opponent']);

const optNum = (v) => (v === undefined || v === null ? undefined : Number(v));
const strictNum = (v) => (v === undefined ? undefined : (typeof v === 'number' ? v : Number.NaN));
const packLeader = (l) => l ? { empathy: optNum(l.empathy), assertiveness: optNum(l.assertiveness) } : undefined;
const packFeelings = (f) => f ? { trust: optNum(f.trust), hostility: optNum(f.hostility), fear: optNum(f.fear) } : undefined;
const packDisc = (d) => d && typeof d === 'object' ? {
    stage: typeof d.stage === 'string' ? d.stage : undefined,
    score: optNum(d.score), at: optNum(d.at), stageAt: optNum(d.stageAt),
    lastOffenseAt: optNum(d.lastOffenseAt), warningAt: optNum(d.warningAt), probationAt: optNum(d.probationAt),
    reason: typeof d.reason === 'string' ? d.reason : undefined
} : undefined;
const mergeRelations = (orig, next) => {
    if (!orig?.length) return next;
    const byKey = new Map(orig.map((r) => [`${r.kind}:${r.targetId}`, r]));
    return next.map((r) => { const prev = byKey.get(`${r.kind}:${r.targetId}`); return prev ? { ...prev, ...r } : r; });
};

function empty(clanId) { return { version: 1, clanId, revision: 0, replayFloor: -1, relations: [], recent: [] }; }

function evidence(input) {
    if (!input) return null;
    const src = typeof input.sourceClanId === 'number' ? input.sourceClanId : Number.NaN;
    const tgt = typeof input.targetClanId === 'number' ? input.targetClanId : Number.NaN;
    const wr = input.warRevision === undefined ? undefined : (typeof input.warRevision === 'number' ? input.warRevision : Number.NaN);
    return loadNative().clanSocialValidateEvidence(
        String(input.episode || ''), src, tgt,
        typeof input.responsibility === 'string' ? input.responsibility : '',
        input.significant === true, wr
    );
}

function relation(row, at) {
    if (!row) return null;
    const d = loadNative().clanSocialDecayRelation(
        Number(row.at), Number(row.halfLife), Number(row.trust), Number(row.hostility),
        Number(row.fear), Number(row.familiarity), packDisc(row.discipline), Number(at)
    );
    return { ...row, trust: d.trust, hostility: d.hostility, fear: d.fear, familiarity: d.familiarity,
        ...(d.discipline ? { discipline: { ...row.discipline, ...d.discipline } } : {}) };
}

function stance(row, at) {
    if (!row) return 'neutral';
    return loadNative().clanSocialStance(
        Number(row.at), Number(row.halfLife), Number(row.trust), Number(row.hostility),
        typeof row.stance === 'string' ? row.stance : undefined, Number(at)
    );
}

function discipline(previous, harm, at, leader = {}) {
    const out = loadNative().clanSocialDiscipline(packDisc(previous), Number(harm), Number(at), packLeader(leader));
    return previous ? { ...previous, ...out } : out;
}

function apply(snapshot, event, at, context = {}) {
    const fact = evidence(event.clan);
    const positive = POS_EVENTS.has(event.type);
    if (!fact || event.kind !== 'character' || (!positive && !HARM_EVENTS.has(event.type))) return snapshot;
    if (event.at > at || event.at <= snapshot.replayFloor || event.at < at - 7 * DAY) return snapshot;
    if (snapshot.clanId !== fact.targetClanId && snapshot.clanId !== fact.sourceClanId) return snapshot;
    if (!positive && context.authorisedWar === true) return snapshot;
    const next = loadNative().clanSocialApply(
        snapshot,
        { key: String(event.key ?? ''), kind: String(event.kind ?? ''), type: String(event.type ?? ''),
            sourceId: Number(event.sourceId), targetId: Number(event.targetId), at: Number(event.at), clan: fact },
        Number(at),
        { authorisedWar: context.authorisedWar === true,
            currentTargetClanId: strictNum(context.currentTargetClanId),
            targetLeaderId: strictNum(context.targetLeaderId),
            leaderTraits: packLeader(context.leaderTraits) }
    );
    if (!next) return snapshot;
    const relations = mergeRelations(snapshot.relations, next.relations);
    if (context.mutable) { Object.assign(snapshot, next, { relations }); return snapshot; }
    return { ...snapshot, ...next, relations };
}

function castleAssault(snapshot, { attacker, owner, castleId, startsAt, at }) {
    const next = loadNative().clanSocialCastleAssault(snapshot, Number(attacker), Number(owner), Number(castleId), Number(startsAt), Number(at));
    return { ...snapshot, revision: next.revision, relations: mergeRelations(snapshot.relations, next.relations) };
}

function assess(snapshot, target, personal, at, impression = null, index = null) {
    const find = (kind, id) => index ? index.get(`${kind}:${id}`) : snapshot?.relations.find((r) => r.kind === kind && r.targetId === id);
    const decisionRow = (row) => {
        const value = relation(row, at);
        if (!value) return null;
        delete value.evidence;
        delete value.budget;
        return value;
    };
    const individual = decisionRow(find('character', target.id));
    const collective = decisionRow(find('clan', target.clanId));
    const p = personal || { affinity: 0, trust: 0, hostility: 0, fear: 0 };
    const blended = loadNative().clanSocialBlendAssess(packFeelings(p), packFeelings(individual), packFeelings(collective), packFeelings(impression));
    return { ready: !!snapshot, revision: snapshot?.revision || 0, individual, collective,
        effective: { ...p, affinity: p.affinity || 0, ...blended } };
}

module.exports = { empty, evidence, apply, castleAssault, relation, stance, discipline, assess, LIMITS, HOUR, DAY };
