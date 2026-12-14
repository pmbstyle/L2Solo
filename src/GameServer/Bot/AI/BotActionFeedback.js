const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiDialogueFeedbackCreate', 'botAiDialogueFeedbackIsEffective'
])();

const engine = addon.botAiDialogueFeedbackCreate();
const actors = new WeakMap();
let nextToken = 1;
const RETRY_MS = 2000;
const token = (actor, create) => (actors.get(actor) || (create ? (actors.set(actor, nextToken), nextToken++) : 0));
const key = (actor, target, skill) => `${target?.fetchId?.() || 0}:${skill?.fetchSelfId?.() || 0}:${skill?.fetchLevel?.() || 1}:${actor.backpack?.fetchTotalWeaponKind?.() || ''}`;
const record = (session, actor, target, skill, status, detail, now = Date.now()) => {
    if (!actor || !(String(session?.accountId || '').startsWith('bot_') || session?.constructor?.name === 'BotSession')) return;
    engine.record(token(actor, true), key(actor, target, skill), status === 'rejected', Number(now));
};
const effective = (o = {}) => addon.botAiDialogueFeedbackIsEffective({
    damage: Number(o?.damage || 0), heal: Number(o?.heal || 0), mpRestore: Number(o?.mpRestore || 0),
    cpRestore: Number(o?.cpRestore || 0), cpDamage: Number(o?.cpDamage || 0), aggroDamage: Number(o?.aggroDamage || 0),
    aggroReduction: Number(o?.aggroReduction || 0), spReward: Number(o?.spReward || 0), hasEffect: !!o?.effect,
    hasSelfEffect: !!o?.selfEffect, hasSummon: !!o?.summon, resurrected: !!o?.resurrected, pulled: !!o?.pulled,
    aggroRemoved: !!o?.aggroRemoved, charges: Number(o?.charges || 0),
    cancelledLen: o?.cancelled?.length || 0, createdItemsLen: o?.createdItems?.length || 0
});
module.exports = {
    record, effective, RETRY_MS,
    hasFailures: (actor) => Boolean(actor && engine.hasFailures(token(actor, false))),
    blocked: (actor, target, skill, now = Date.now()) => Boolean(actor && engine.blocked(token(actor, false), key(actor, target, skill), Number(now))),
    result: (session, actor, target, skill, outcome = {}) => record(session, actor, target, skill, effective(outcome) ? 'effective' : 'ineffective', outcome?.skillType || null)
};
