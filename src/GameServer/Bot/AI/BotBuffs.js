// The buffs a bot is given or buys for its hunt, and the Newbie Guide's: one owner
// for main (the casts, the hot rebuff) and the cold worker (the rebuff decision, a
// far bot's guide visit), which loads it without the packet modules (lazy below).
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanClanBuffConstants', 'botAiPlanClanBuffClosestGuideIndex', 'botAiPlanClanBuffGuideInReach',
    'botAiPlanClanBuffNewbieEligible', 'botAiPlanClanBuffRebuffable', 'botAiPlanClanBuffBuffedAt', 'botAiPlanClanBuffEvalState'
])();
const EffectStore = invoke('GameServer/Effects/EffectStore'), BuffCatalog = invoke('GameServer/Effects/BuffCatalog');
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
const C = addon.botAiPlanClanBuffConstants();
const { buffDurationMs: BUFF_DURATION_MS, refreshThresholdMs: REFRESH_THRESHOLD_MS,
    newbieGuideMaxLevel: NEWBIE_GUIDE_MAX_LEVEL, guideTownRadius: GUIDE_TOWN_RADIUS,
    newbieBuffTypes: NEWBIE_BUFF_TYPES, supportBuffTypes: SUPPORT_BUFF_TYPES } = C;
const GUIDES = Object.freeze(C.guides.map((g) => Object.freeze(g)));
const ALL_BUFFS = BuffCatalog.ALL_BUFFS;
const NEWBIE_BUFFS = Object.fromEntries(NEWBIE_BUFF_TYPES.map((t) => [t, ALL_BUFFS[t]]));
const SUPPORT_BUFFS = Object.fromEntries(SUPPORT_BUFF_TYPES.map((t) => [t, ALL_BUFFS[t]]));
const px = (at) => Number(at?.fetchLocX?.() ?? at?.locX ?? 0), py = (at) => Number(at?.fetchLocY?.() ?? at?.locY ?? 0);
const isNewbieEligible = (actor) => Boolean(actor)
    && Number(actor.fetchLevel()) <= NEWBIE_GUIDE_MAX_LEVEL
    && addon.botAiPlanClanBuffNewbieEligible(Number(actor.fetchLevel()), Number(actor.fetchKarma?.() ?? 0), true);
const newbieEligible = (level, karma) => addon.botAiPlanClanBuffNewbieEligible(Number(level), Number(karma), false);
const closestGuide = (at) => GUIDES[addon.botAiPlanClanBuffClosestGuideIndex(px(at), py(at))];
const guideInReach = (at, guide) => guide === null ? false
    : addon.botAiPlanClanBuffGuideInReach(px(at), py(at), guide ? Number(guide.locX || 0) : undefined, guide ? Number(guide.locY || 0) : undefined);
const rebuffable = (e) => Boolean(e) && addon.botAiPlanClanBuffRebuffable(
    e.key != null ? String(e.key) : undefined, e.type != null ? String(e.type) : undefined, typeof e.toggle === 'boolean' ? e.toggle : undefined);
const buffedAt = (effects, at) => addon.botAiPlanClanBuffBuffedAt((effects || []).filter(Boolean).map((e) => ({
    key: e.key != null ? String(e.key) : undefined, effectType: e.type != null ? String(e.type) : undefined,
    toggle: typeof e.toggle === 'boolean' ? e.toggle : undefined, expiresAt: Number(e.expiresAt || 0)
})), Number(at));

function effectData(buff) {
    const s = C4SkillRules.resolve({ selfId: buff.id, level: buff.level });
    return { key: s.effect || buff.key, id: buff.id, level: buff.level, name: buff.name, type: s.effectType || 'buff',
        category: s.effectTrait || s.trait || s.effect || buff.key, stackFamily: s.stackFamily, stackOrder: s.stackOrder, stats: s.stats || {} };
}
const newbieEffects = (ts) => NEWBIE_BUFF_TYPES.map((t) => ({ ...effectData(ALL_BUFFS[t]), expiresAt: ts + BUFF_DURATION_MS }));
const remainingMs = (actor, key) => {
    const rem = EffectStore.remainingMs(actor, key);
    return rem > 0 ? rem : (actor?.activeBuffs?.[key] ? Math.max(0, actor.activeBuffs[key] - Date.now()) : 0);
};
const evalState = (actor, thresholdMs = REFRESH_THRESHOLD_MS) => addon.botAiPlanClanBuffEvalState(
    Boolean(isNewbieEligible(actor)), Number(thresholdMs),
    remainingMs(actor, 'windWalk'), remainingMs(actor, 'shield'), remainingMs(actor, 'haste'), remainingMs(actor, 'might'));
const missingNewbieBuffs = (actor, thresholdMs = 0) => evalState(actor, thresholdMs).missingNewbie;
const needsNewbieRefresh = (actor, thresholdMs = REFRESH_THRESHOLD_MS) => evalState(actor, thresholdMs).needsNewbieRefresh;
const needsBuff = (actor, buffType, thresholdMs = REFRESH_THRESHOLD_MS) => !!ALL_BUFFS[buffType] && remainingMs(actor, ALL_BUFFS[buffType].key) <= thresholdMs;
const nextSupportBuff = (actor, thresholdMs = REFRESH_THRESHOLD_MS) => evalState(actor, thresholdMs).nextSupportBuff ?? null;

function refreshActorPackets(session, actor, Generics) {
    const ServerResponse = invoke('GameServer/Network/Response');
    actor.statusUpdateVitals(actor);
    (Generics || invoke(path.actor)).calculateStats(session, actor);
    session.dataSendToMe(ServerResponse.userInfo(actor));
    session.dataSendToMe(ServerResponse.abnormalStatusUpdate.fromActor(actor));
    session.dataSendToMe(ServerResponse.shortBuffStatusUpdate.fromActor(actor));
    try { invoke('GameServer/Bot/AI/PartyCompanionService').updateActorEffects(session); }
    catch (err) { utils.infoWarn('BotParty', 'party effect refresh failed: %s', err.message); }
    if (session.accountId && String(session.accountId).startsWith('bot_')) {
        session.dataSendToOthers(ServerResponse.charInfo(actor), actor);
        session.dataSendToOthers(ServerResponse.relationChanged(actor), actor);
    }
}

function applyBuff(session, actor, buffType, Generics, source = {}) {
    const buff = ALL_BUFFS[buffType];
    if (!buff || !actor) return null;
    const effect = EffectStore.apply(actor, { ...effectData(buff), durationMs: BUFF_DURATION_MS });
    if (!effect) return null;
    (actor.activeBuffs ||= {})[effect.key] = effect.expiresAt;
    invoke('GameServer/Effects/EffectTicker').scheduleExpiry(session, actor, effect);
    if (source.casterSession?.dataSendToMeAndOthers && source.caster && source.caster !== actor) {
        source.casterSession.dataSendToMeAndOthers(invoke('GameServer/Network/Response').skillStarted(source.caster, actor.fetchId(),
            { fetchSelfId: () => buff.id, fetchCalculatedHitTime: () => 800, fetchReuseTime: () => 1000 }), source.caster);
    }
    refreshActorPackets(session, actor, Generics);
    return { key: buff.key, name: buff.name, expiresAt: effect.expiresAt };
}

const applyNewbieBuff = (s, a, t, g, src) => NEWBIE_BUFFS[t] ? applyBuff(s, a, t, g, src) : null;
const applySupportBuff = (s, a, t, g, src) => SUPPORT_BUFFS[t] ? applyBuff(s, a, t, g, src) : null;

function applyFullNewbieBlessing(session, actor, Generics) {
    if (!actor) return null;
    const store = (actor.activeBuffs ||= {}), expiresAt = Date.now() + BUFF_DURATION_MS;
    for (const type of NEWBIE_BUFF_TYPES) {
        const effect = EffectStore.apply(actor, { ...effectData(ALL_BUFFS[type]), expiresAt });
        if (!effect) continue;
        store[effect.key] = effect.expiresAt;
        invoke('GameServer/Effects/EffectTicker').scheduleExpiry(session, actor, effect);
    }
    refreshActorPackets(session, actor, Generics);
    return { buffs: NEWBIE_BUFF_TYPES.map((type) => ALL_BUFFS[type].key), expiresAt };
}

function snapshot(actor) {
    const ev = evalState(actor, REFRESH_THRESHOLD_MS);
    return { eligible: isNewbieEligible(actor), needsRefresh: ev.needsNewbieRefresh, needsSupportRefresh: ev.needsSupportRefresh,
        windWalk: ev.windWalkSec, shield: ev.shieldSec, haste: ev.hasteSec, might: ev.mightSec };
}

module.exports = { BUFF_DURATION_MS, REFRESH_THRESHOLD_MS, NEWBIE_GUIDE_MAX_LEVEL, GUIDES, GUIDE_TOWN_RADIUS,
    ALL_BUFFS, NEWBIE_BUFFS, SUPPORT_BUFFS, applyBuff, applyNewbieBuff, applySupportBuff, applyFullNewbieBlessing,
    isNewbieEligible, newbieEligible, closestGuide, guideInReach, rebuffable, buffedAt, newbieEffects,
    missingNewbieBuffs, needsNewbieRefresh, needsBuff, nextSupportBuff, remainingMs, snapshot };
