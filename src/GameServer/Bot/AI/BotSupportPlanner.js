const addon = require('../../../NativeAddon').createRequiredLoader([
    'botSupportPlanConstants',
    'botSupportPlanFilterSkills',
    'botSupportPlanEvalEncounterContext',
    'botSupportPlanSituationalUseful',
    'botSupportPlanIndividualRoleAllowed',
    'botSupportPlanHasBuffCapacity',
    'botSupportPlanNeedsSkill',
    'botSupportPlanEvalBatch',
    'botSupportPlanCanStartCast',
    'botSupportPlanEvalReservation',
    'botSupportPlanActionCompare',
    'botSupportPlanPickBestAction'
])();
const FailureLog = require('../../../FailureLog');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const ClassPolicy = invoke('GameServer/Bot/AI/BotClassPolicy');
const HotBotPolicyOverlay = invoke('GameServer/Bot/AI/HotBotPolicyOverlay');
const World = invoke('GameServer/World/World');
const BotRaidSafety = invoke('GameServer/Bot/AI/BotRaidSafety');
const Intent = invoke('GameServer/Bot/AI/BotSkillIntent');
const Geo = invoke('GameServer/Geodata/GeodataEngine');
const Attack = invoke('GameServer/Actor/Attack');
const WeaponMask = invoke('GameServer/Skills/WeaponMask');
const { hasRequiredSkillItems } = require('../../Skills/SkillItemRequirements');
const BuffLoadout = invoke('GameServer/Bot/AI/PartyBuffLoadout');

const C = addon.botSupportPlanConstants();
const {
    refreshThresholdMs: REFRESH_THRESHOLD_MS,
    castReservationMs: CAST_RESERVATION_MS,
    pendingSupportCastTimeoutMs: PENDING_SUPPORT_CAST_TIMEOUT_MS,
    minSupportMpRatio: MIN_SUPPORT_MP_RATIO,
    encounterContextCacheMs: ENCOUNTER_CONTEXT_CACHE_MS,
    partyActionCacheMs: PARTY_ACTION_CACHE_MS
} = C;

const encounterContextCache = new WeakMap();
const partyActionCache = new WeakMap();
let supportPlanRevision = 0;

const normalizedEffect = BuffLoadout.normalize;
const actorOrder = (actor) => Number(actor?.fetchId?.() || Number.MAX_SAFE_INTEGER);
const isBusy = (actor) => !!(actor?.state?.fetchTowards?.() || actor?.state?.fetchHits?.() || actor?.state?.fetchCasts?.());
const canCast = (actor, skill) => Intent.usable(actor, skill);
const invalidatePartyActionCache = () => { supportPlanRevision += 1; };

function supportSkills(actor) {
    const raw = (actor?.skillset?.fetchSkills?.() || actor?.skillset?.skills || []).filter((skill) => {
        if (!skill || skill.fetchPassive?.()) return false;
        return skill.fetchSemantic?.()?.effectType === 'buff';
    });
    if (!raw.length) return [];
    const excluded = (HotBotPolicyOverlay.get(actor?.session)?.buffPolicy?.excluded || []).map(String);
    return addon.botSupportPlanFilterSkills(raw.map((skill) => {
        const sem = skill.fetchSemantic?.();
        return {
            passive: false,
            skillType: skill.fetchSkillType?.() ? String(skill.fetchSkillType()) : undefined,
            consumedHp: Number(skill.fetchConsumedHp?.() || 0),
            effectType: 'buff',
            effect: sem?.effect ? String(sem.effect) : undefined,
            semanticTarget: sem?.target ? String(sem.target) : undefined
        };
    }), excluded).map((i) => raw[i]);
}

function actorPoint(actor) {
    if (!actor || typeof actor.fetchLocX !== 'function' || typeof actor.fetchLocY !== 'function') return null;
    const locX = Number(actor.fetchLocX()), locY = Number(actor.fetchLocY());
    return Number.isFinite(locX) && Number.isFinite(locY) ? { locX, locY } : null;
}

function distance2d(a, b) {
    const from = actorPoint(a), to = actorPoint(b);
    return from && to ? Math.hypot(from.locX - to.locX, from.locY - to.locY) : null;
}

function isPartyAura(skill) {
    const sem = skill?.fetchSemantic?.() || {};
    return sem.target === 'party' || skill?.fetchTargetKind?.() === 'party';
}

function isCasterCentredSupportAura(skill) {
    const sem = skill?.fetchSemantic?.() || {};
    return isPartyAura(skill) || sem.target === 'ally' || skill?.fetchTargetKind?.() === 'ally';
}

function partyAuraRadius(skill) {
    if (!isPartyAura(skill)) return null;
    return Math.max(0, Number(skill?.fetchSemantic?.()?.radius) || 0);
}

function partyAuraCanReach(provider, target, skill) {
    const radius = partyAuraRadius(skill);
    if (radius === null || radius <= 0) return true;
    const d = distance2d(provider, target);
    return d === null || d <= radius;
}

function inSupportRange(provider, target, skill) {
    if (isPartyAura(skill)) return partyAuraCanReach(provider, target, skill);
    if (isCasterCentredSupportAura(skill)) {
        const radius = Math.max(0, Number(skill?.fetchSemantic?.()?.radius) || 0);
        if (radius <= 0) return true;
        const d = distance2d(provider, target);
        return d === null || d <= radius;
    }
    return Intent.inRange(provider, target, skill);
}

function skillTokens(skill) {
    const sem = skill?.fetchSemantic?.() || {};
    return [skill?.fetchName?.(), sem.effect, sem.trait, sem.effectType].filter(Boolean).join(' ').toLowerCase();
}

function evalEncounterContext(members, prevSeenAt, now) {
    const actors = members.map((m) => m?.actor).filter(Boolean);
    const actorIds = new Set(actors.map((a) => Number(a.fetchId?.())).filter(Number.isFinite));
    const seen = new Set();
    const nearby = actors.flatMap((actor) => {
        const pt = actorPoint(actor);
        if (!pt || !World.npc?.grid || typeof World.fetchNpcsInRadius !== 'function') return [];
        return World.fetchNpcsInRadius(pt.locX, pt.locY, 1400);
    }).filter((npc) => {
        const id = Number(npc?.fetchId?.());
        if (seen.has(id)) return false;
        seen.add(id);
        if (BotRaidSafety.isProtectedRaidEntity(npc) || !npc?.fetchAttackable?.() || npc.isDead?.()) return false;
        return actorIds.has(Number(npc.fetchDestId?.())) || actors.some((a) => {
            const gap = distance2d(a, npc);
            return gap !== null && gap <= 1400;
        });
    });
    const npcNamesLower = nearby.map((n) => String(n.fetchName?.() || '')).join(' ').toLowerCase();
    const skillTokensLower = nearby.flatMap((n) => n.fetchCombatSkills?.() || n.skillset?.fetchSkills?.() || n.skillset?.skills || []).map(skillTokens).join(' ');
    return addon.botSupportPlanEvalEncounterContext(
        nearby.some((n) => n.fetchUndead?.() === true),
        actors.some((a) => !!a.session?.pvpDefense),
        npcNamesLower, skillTokensLower, prevSeenAt ?? undefined, now
    );
}

function cachedEncounterContext(members) {
    const cacheOwner = members.find((m) => m?.leader)?.actor || members[0]?.actor;
    const now = Date.now();
    if (!cacheOwner || (typeof cacheOwner !== 'object' && typeof cacheOwner !== 'function')) {
        return evalEncounterContext(members, undefined, now).context;
    }
    const memberKey = members.map((m) => actorOrder(m?.actor)).sort((a, b) => a - b).join(',');
    const cached = encounterContextCache.get(cacheOwner);
    if (cached && cached.memberKey === memberKey && now - cached.at < ENCOUNTER_CONTEXT_CACHE_MS) return cached.context;
    const prevSeenAt = cached?.memberKey === memberKey ? cached.seenAt : undefined;
    const res = evalEncounterContext(members, prevSeenAt, now);
    encounterContextCache.set(cacheOwner, { memberKey, at: now, context: res.context, seenAt: res.seenAt });
    return res.context;
}

function actorSupportStateKey(actor) {
    const effects = Object.values(actor?.effects || {})
        .map((e) => Number(e?.sequence) || `${e?.key}:${e?.id}:${e?.level}`).sort().join('.');
    const reservations = Object.entries(actor?.supportReservations || {})
        .filter(([, r]) => Number(r?.expiresAt || 0) > Date.now())
        .map(([k, r]) => `${k}:${r?.casterId}:${r?.expiresAt}`).sort().join('.');
    return [
        actorOrder(actor), actor?.state?.fetchDead?.() ? 1 : 0, Number(actor?.fetchMp?.() || 0),
        isBusy(actor) ? 1 : 0, actor?.backpack?.equipmentRevision || 0, actor?.backpack?.inventoryRevision || 0,
        effects, reservations
    ].join(':');
}

function partyActionCacheKey(members, providers) {
    const memberKey = members.map((m) => `${actorSupportStateKey(m?.actor)}:${m?.leader === true ? 1 : 0}:${m?.puller === true ? 1 : 0}`).join(',');
    return `${memberKey}|${providers.map(actorSupportStateKey).join(',')}`;
}

function situationalBuffUseful(effect, context = {}) {
    return addon.botSupportPlanSituationalUseful(effect ? String(effect) : undefined, {
        undead: context?.undead === true, poison: context?.poison === true, mental: context?.mental === true,
        bleed: context?.bleed === true, stun: context?.stun === true,
        fire: context?.fire === true, water: context?.water === true, wind: context?.wind === true,
        earth: context?.earth === true, elemental: context?.elemental === true
    });
}

function raidBuffPreference(members) {
    return members.some(({ actor }) => {
        const id = actor?.session?.hotBackgroundPartyId;
        if (!id) return false;
        const objective = invoke('GameServer/Bot/Population/BackgroundPartyState').find(id)?.stats?.objective;
        return objective?.sourceKind === 'raid' || objective?.raidBoss === true;
    });
}

function createPlanningContext(members = [], options = {}) {
    return {
        preferGroupBuffs: options.preferGroupBuffs ?? raidBuffPreference(members),
        allowAttackInterrupt: options.allowAttackInterrupt === true,
        effects: new Map(), effectEntries: new Map(), skillEval: new Map(), canStartCast: new Map(),
        providerSkills: new Map(), auraRecipients: new Map(), auraCapacity: new Map()
    };
}

function planningEffects(target, planning = null) {
    if (!planning) return EffectStore.list(target);
    if (!planning.effects.has(target)) planning.effects.set(target, EffectStore.list(target));
    return planning.effects.get(target);
}

function planningEffectEntries(target, planning = null) {
    if (planning?.effectEntries.has(target)) return planning.effectEntries.get(target);
    const entries = planningEffects(target, planning).map((e) => ({
        id: Number(e?.id || 0),
        key: String(e?.key || ''),
        category: e?.category ? String(e.category) : undefined,
        effectType: String(e?.type || ''),
        stackFamily: e?.stackFamily ? String(e.stackFamily) : undefined,
        stackOrder: Number(e?.stackOrder || 0),
        level: Number(e?.level || 0),
        toggle: e?.toggle === true,
        expiresAt: e?.expiresAt ? Number(e.expiresAt) : 0,
        statKeys: Object.keys(e?.stats || {})
    }));
    planning?.effectEntries.set(target, entries);
    return entries;
}

function isUsefulForTarget(target, skill, provider = null, context = {}, planning = null) {
    const sem = skill?.fetchSemantic?.() || {};
    if (!Intent.alive(target)) return false;
    if (skill?.fetchTargetKind?.() === 'ally' && !partyAuraRecipients([], provider, skill, planning).includes(target)) return false;
    if (!situationalBuffUseful(sem.effect, context) || !BuffLoadout.useful(target, skill, context)) return false;
    if (sem.target === 'party' || skill?.fetchTargetKind?.() === 'party') return partyAuraCanReach(provider, target, skill);
    const effect = normalizedEffect(sem.effect);
    const classUseful = ClassPolicy.buffUseful(target, effect);
    if (classUseful !== null) return classUseful;
    return addon.botSupportPlanIndividualRoleAllowed(effect, String(BotRoles.inferRole(target) || ''));
}

function isPartyMusic(skill) {
    const sem = skill?.fetchSemantic?.() || {}, effect = normalizedEffect(sem.effect);
    return sem.isDance === true || effect.startsWith('song_') || effect.startsWith('dance_');
}

function hasSupportBuffCapacity(target, skill, planning = null) {
    const cached = planning?.skillEval?.get(target)?.get(skill);
    if (cached !== undefined) return (cached & 2) !== 0;
    const sem = skill?.fetchSemantic?.() || {};
    return addon.botSupportPlanHasBuffCapacity(
        sem.effect ? String(sem.effect) : undefined,
        sem.effectType ? String(sem.effectType) : undefined,
        sem.toggle === true,
        sem.stackFamily ? String(sem.stackFamily) : undefined,
        planningEffectEntries(target, planning)
    );
}

function partyAuraRecipients(members, provider, skill, planning = null) {
    const ally = skill?.fetchTargetKind?.() === 'ally';
    if (!ally && partyAuraRadius(skill) === null) return [];
    let providerCache = planning?.auraRecipients.get(provider);
    if (providerCache?.has(skill)) return providerCache.get(skill);
    if (planning && !providerCache) planning.auraRecipients.set(provider, providerCache = new Map());
    if (ally) {
        const recipients = provider ? Attack.prototype.resolveSkillTargets.call(Attack.prototype, provider.session, provider, provider, skill).filter(Intent.alive) : [];
        providerCache?.set(skill, recipients);
        return recipients;
    }
    const actors = [], seen = new Set();
    const addActor = (a) => { if (a && !seen.has(a)) { seen.add(a); actors.push(a); } };
    members.forEach((m) => addActor(m?.actor));
    const ps = provider?.session;
    const leaderSession = ps?.partyCompanion === true && ps.followPlayerSession ? ps.followPlayerSession : ps;
    if (leaderSession) {
        try { invoke('GameServer/Bot/AI/PartyAwareness').partyActors(leaderSession).forEach(addActor); }
        catch (error) { FailureLog.note('ai.support_recipients', error); }
    }
    const recipients = [];
    actors.forEach((actor) => {
        if (actor.state?.fetchDead?.() === true || actor.isDead?.() === true) return;
        if (partyAuraCanReach(provider, actor, skill)) recipients.push(actor);
        try {
            const summon = invoke('GameServer/Npc/SummonControl').activeSummon(actor);
            if (summon && summon.state?.fetchDead?.() !== true && summon.isDead?.() !== true && partyAuraCanReach(provider, summon, skill)) {
                recipients.push(summon);
            }
        } catch (error) { FailureLog.note('ai.support_recipients', error); }
    });
    providerCache?.set(skill, recipients);
    return recipients;
}

function canPlanSupportAction(target, provider, skill, members, planning = null) {
    if (!BuffLoadout.canTarget(target, skill?.fetchSemantic?.()?.effect)) return false;
    const recipients = partyAuraRecipients(members, provider, skill, planning);
    if (skill?.fetchTargetKind?.() === 'ally' && !recipients.includes(target)) return false;
    if (recipients.length === 0) return hasSupportBuffCapacity(target, skill, planning);
    let providerCache = planning?.auraCapacity.get(provider);
    if (providerCache?.has(skill)) return providerCache.get(skill);
    if (planning && !providerCache) planning.auraCapacity.set(provider, providerCache = new Map());
    const canPlan = recipients.every((r) => !needsSkill(r, skill, planning) || hasSupportBuffCapacity(r, skill, planning));
    providerCache?.set(skill, canPlan);
    return canPlan;
}

const skillMeta = (skill) => {
    const sem = skill?.fetchSemantic?.() || {};
    return {
        selfId: Number(skill?.fetchSelfId?.() || 0),
        level: Number(skill?.fetchLevel?.() || 1),
        durationMs: Number(skill?.fetchBuffTime?.() ?? sem.durationMs ?? 0),
        effect: sem.effect ? String(sem.effect) : undefined,
        stackFamily: sem.stackFamily ? String(sem.stackFamily) : undefined,
        stackOrder: Number(sem.stackOrder) || 0,
        isDance: sem.isDance === true,
        statKeys: Object.keys(sem.stats || {})
    };
};

function needsSkill(target, skill, planning = null) {
    const cached = planning?.skillEval?.get(target)?.get(skill);
    if (cached !== undefined) return (cached & 1) !== 0;
    return addon.botSupportPlanNeedsSkill(skillMeta(skill), planningEffectEntries(target, planning), Date.now());
}

function canStartSupportCast(action, planning = null) {
    const actor = action?.provider;
    if (!canCast(actor, action?.skill) || actor?.canUseSkill?.(action?.skill) === false) return false;
    let actorOk = planning?.canStartCast?.get(actor);
    if (actorOk === undefined) {
        const silenced = planningEffects(actor, planning).some((e) => e.type === 'debuff' && (e.key === 'silence' || e.category === 'silence'));
        actorOk = addon.botSupportPlanCanStartCast(
            true, true, Number(actor?.fetchMp?.() || 0), Number(actor?.fetchMaxMp?.() || 0), silenced,
            Boolean(actor?.state?.fetchTowards?.()), Boolean(actor?.state?.fetchHits?.()), Boolean(actor?.state?.fetchCasts?.()),
            planning?.allowAttackInterrupt === true
        );
        planning?.canStartCast?.set(actor, actorOk);
    }
    return actorOk;
}

function supportKey(skill) {
    const sem = skill?.fetchSemantic?.() || {};
    return [...new Set([...Object.keys(sem.stats || {}), sem.effect].filter(Boolean))].sort().join('|');
}

const isReserved = (target, skill) => Number(target?.supportReservations?.[supportKey(skill)]?.expiresAt || 0) > Date.now();

function reserve(action) {
    if (!action?.target || !action?.skill) return;
    if (!action.target.supportReservations) action.target.supportReservations = {};
    const hitTime = Number(action.skill.fetchCalculatedHitTime?.() || action.skill.fetchHitTime?.() || 0);
    action.target.supportReservations[supportKey(action.skill)] = {
        casterId: actorOrder(action.provider),
        expiresAt: addon.botSupportPlanEvalReservation(hitTime, Date.now())
    };
    invalidatePartyActionCache();
}

function mapActionKey(a) {
    return {
        isPartyTarget: a.skill?.fetchTargetKind?.() === 'party',
        isPartyMusic: isPartyMusic(a.skill),
        puller: Boolean(a.puller),
        leader: Boolean(a.leader),
        skillLevel: Number(a.skill?.fetchLevel?.() || 1),
        providerIsHealer: BotRoles.inferRole(a.provider) === 'healer',
        providerMp: Number(a.provider?.fetchMp?.() || 0),
        providerOrder: actorOrder(a.provider)
    };
}

const actionCompare = (a, b) => addon.botSupportPlanActionCompare(mapActionKey(a), mapActionKey(b), false);

function prewarmSkillEvals(members, providers, eligibleSkills, planning) {
    const targetSet = new Set(), skillSet = new Set();
    for (const m of members) if (Intent.alive(m?.actor)) targetSet.add(m.actor);
    for (const provider of providers) {
        for (const { skill } of eligibleSkills.get(provider) || []) {
            if (!skillSet.has(skill)) skillSet.add(skill);
            for (const r of partyAuraRecipients(members, provider, skill, planning)) targetSet.add(r);
        }
    }
    const targets = [...targetSet], skills = [...skillSet];
    if (!targets.length || !skills.length) return;
    const flags = addon.botSupportPlanEvalBatch(
        targets.map((t) => planningEffectEntries(t, planning)),
        skills.map((s) => {
            const sem = s?.fetchSemantic?.() || {};
            return {
                ...skillMeta(s),
                effectType: sem.effectType ? String(sem.effectType) : undefined,
                toggle: sem.toggle === true
            };
        }),
        Date.now()
    );
    const sLen = skills.length;
    for (let ti = 0; ti < targets.length; ti++) {
        let map = planning.skillEval.get(targets[ti]);
        if (!map) planning.skillEval.set(targets[ti], map = new Map());
        const base = ti * sLen;
        for (let si = 0; si < sLen; si++) map.set(skills[si], flags[base + si]);
    }
}

function allActions(members, providers, respectReservations = true, planning = createPlanningContext(members)) {
    const context = cachedEncounterContext(members);
    const loadout = desiredLoadout(members, providers, context, planning);
    const beneficiaries = new Map();
    for (const choice of loadout.chosen) {
        const key = `${choice.key}:${Number(choice.skill.fetchLevel?.() || 1)}`;
        if (!beneficiaries.has(key)) beneficiaries.set(key, new Set());
        const recipients = beneficiaries.get(key);
        for (const actor of choice.beneficiaries) recipients.add(actor);
    }
    const eligibleSkills = new Map();
    providers.forEach((provider) => {
        if (!planning.providerSkills.has(provider)) {
            planning.providerSkills.set(provider, supportSkills(provider).filter((s) => canCast(provider, s)));
        }
        const eligible = [];
        for (const skill of planning.providerSkills.get(provider)) {
            const effect = normalizedEffect(skill.fetchSemantic().effect);
            const recipients = beneficiaries.get(`${effect}:${Number(skill.fetchLevel?.() || 1)}`);
            if (recipients && partyAuraRecipients(members, provider, skill, planning).every((a) => loadout.selected.get(a)?.has(effect))) {
                eligible.push({ skill, recipients });
            }
        }
        eligibleSkills.set(provider, eligible);
    });
    prewarmSkillEvals(members, providers, eligibleSkills, planning);
    return members.filter((m) => Intent.alive(m?.actor))
        .flatMap((m) => providers.flatMap((provider) => eligibleSkills.get(provider)
            .filter(({ skill, recipients }) => recipients.has(m.actor)
                && isUsefulForTarget(m.actor, skill, provider, context, planning)
                && needsSkill(m.actor, skill, planning)
                && canPlanSupportAction(m.actor, provider, skill, members, planning)
                && (!respectReservations || !isReserved(m.actor, skill)))
            .map(({ skill }) => ({
                provider, target: m.actor, leader: m.leader === true, puller: m.puller === true,
                skill, effect: skill.fetchSemantic().effect
            }))));
}

function desiredLoadout(members, providers, context = cachedEncounterContext(members), planning = createPlanningContext(members)) {
    return BuffLoadout.build(members, providers, context, {
        preferGroupBuffs: planning.preferGroupBuffs,
        skills: (actor) => supportSkills(actor).filter((skill) => {
            const sem = skill.fetchSemantic(), required = Number(sem.requires?.weaponsAllowed) || 0;
            return !sem.notUsedInC4 && hasRequiredSkillItems(actor, skill) && (!required || (required & WeaponMask.weaponMaskFor(actor)) !== 0);
        }),
        effects: (actor) => planningEffects(actor, planning),
        isAura: (skill) => partyAuraRadius(skill) !== null || skill.fetchTargetKind?.() === 'ally',
        recipients: (rows, provider, skill) => partyAuraRecipients(rows, provider, skill, planning),
        useful: (actor, skill, provider, encounter) => isUsefulForTarget(actor, skill, provider, encounter, planning)
    });
}

function queueSupportCast(session, action) {
    if (!session || !action?.provider || !action?.target || !action?.skill) return false;
    session.pendingSupportCast = {
        providerId: actorOrder(action.provider), targetId: actorOrder(action.target),
        skillId: Number(action.skill.fetchSelfId?.() || 0), expiresAt: Date.now() + PENDING_SUPPORT_CAST_TIMEOUT_MS
    };
    invalidatePartyActionCache();
    return true;
}

function isUrgentPartyMusicRefresh(action) {
    const skill = action?.skill;
    return !!action?.target && isPartyAura(skill) && isPartyMusic(skill) && needsSkill(action.target, skill);
}

function beginSupportCast(session, provider, target, skill) {
    const pending = session?.pendingSupportCast;
    if (!pending || Number(pending.expiresAt || 0) <= Date.now()) { if (session) session.pendingSupportCast = undefined; return false; }
    const partyAura = isCasterCentredSupportAura(skill);
    const targetMatches = Number(pending.targetId) === actorOrder(target);
    if (Number(pending.providerId) !== actorOrder(provider) || (!targetMatches && !partyAura) || Number(pending.skillId) !== Number(skill?.fetchSelfId?.() || 0)) {
        return false;
    }
    let supportTarget = target;
    if (partyAura && !targetMatches) {
        const leaderSession = session?.partyCompanion === true && session.followPlayerSession ? session.followPlayerSession : session;
        supportTarget = invoke('GameServer/Bot/AI/PartyAwareness').partyActors(leaderSession).find((m) => actorOrder(m) === Number(pending.targetId));
        if (!supportTarget) return false;
    }
    reserve({ provider, target: supportTarget, skill });
    session.pendingSupportCast = undefined;
    session.activeSupportCast = {
        targetId: actorOrder(supportTarget), skillId: Number(skill.fetchSelfId()),
        effect: normalizedEffect(skill.fetchSemantic?.().effect), startedAt: Date.now()
    };
    return true;
}

function cancelPendingSupportCast(session, provider, target, skill, reason = 'rejected') {
    const pending = session?.pendingSupportCast;
    const targetMatches = Number(pending?.targetId) === actorOrder(target);
    if (!pending || Number(pending.providerId) !== actorOrder(provider) || (!targetMatches && !isCasterCentredSupportAura(skill))
        || Number(pending.skillId) !== Number(skill?.fetchSelfId?.() || 0)) return false;
    session.pendingSupportCast = undefined;
    session.lastSupportOutcome = { outcome: 'failed', reason, targetId: pending.targetId, skillId: pending.skillId, at: Date.now() };
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) {
        console.info('PartySupport :: provider=%s target=%s skill=%s outcome=failed reason=%s',
            provider?.fetchName?.() || actorOrder(provider), pending.targetId, pending.skillId, reason);
    }
    return true;
}

function finishSupportCast(session, provider, skill) {
    const active = session?.activeSupportCast;
    if (!active || Number(active.skillId) !== Number(skill?.fetchSelfId?.() || 0)) return false;
    session.activeSupportCast = undefined;
    const leaderSession = session?.partyCompanion === true && session.followPlayerSession ? session.followPlayerSession : session;
    const supportTarget = invoke('GameServer/Bot/AI/PartyAwareness').partyActors(leaderSession).find((a) => actorOrder(a) === Number(active.targetId));
    const landed = !!supportTarget && !needsSkill(supportTarget, skill);
    session.lastSupportOutcome = { outcome: landed ? 'landed' : 'missed', targetId: active.targetId, skillId: active.skillId, effect: active.effect, at: Date.now() };
    if (landed) {
        session.roleDecision = {
            role: BotRoles.inferRole(provider), action: 'buff_party', reason: active.effect || normalizedEffect(skill?.fetchName?.()),
            targetId: active.targetId, skillId: active.skillId, outcome: 'landed', at: Date.now()
        };
    }
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) {
        console.info('PartySupport :: provider=%s target=%s skill=%s effect=%s outcome=%s durationMs=%s',
            provider?.fetchName?.() || actorOrder(provider), active.targetId, active.skillId,
            active.effect || 'unknown', landed ? 'landed' : 'missed', Math.max(0, Date.now() - Number(active.startedAt || Date.now())));
    }
    if (Number(session.currentTargetId) === Number(active.targetId)) {
        session.currentTargetId = undefined;
        provider?.unselect?.();
    }
    return true;
}

function cancelSupportCast(session, provider) {
    if (!session) return false;
    const active = session.activeSupportCast, pending = session.pendingSupportCast;
    session.pendingSupportCast = undefined;
    session.activeSupportCast = undefined;
    if (active && Number(session.currentTargetId) === Number(active.targetId)) {
        session.currentTargetId = undefined;
        provider?.unselect?.();
    }
    if (active || pending) invalidatePartyActionCache();
    return !!(active || pending);
}

function missingRecoveryFamilies(target) {
    const active = new Set(EffectStore.list(target).filter((e) => e.type === 'buff').map((e) => BuffLoadout.family(e.key, e.stackFamily)));
    return BuffLoadout.raidRecoveryFamilies(target).filter((f) => !active.has(f));
}

function actionAllowed(action, options = {}) {
    if (options.musicOnly && !isPartyMusic(action.skill)) return false;
    if (options.castInPlace) {
        const { provider, target, skill } = action;
        if (!inSupportRange(provider, target, skill)) return false;
        if (provider !== target && !Geo.hasLineOfSight(provider.fetchLocX(), provider.fetchLocY(), provider.fetchLocZ(),
            target.fetchLocX(), target.fetchLocY(), target.fetchLocZ())) return false;
    }
    if (!options.raidRecovery) return true;
    const sem = action.skill.fetchSemantic?.();
    const family = BuffLoadout.family(sem?.effect, sem?.stackFamily);
    return missingRecoveryFamilies(action.target).includes(family) && inSupportRange(action.provider, action.target, action.skill);
}

function hasPendingAction(members, providers = members.map((m) => m.actor).filter(Boolean), options = {}) {
    const hasActiveReservation = members.some((m) => Object.entries(m?.actor?.supportReservations || {})
        .some(([key, r]) => Number(r?.expiresAt || 0) > Date.now()
            && (!options.raidRecovery || key.split('|').some((part) => missingRecoveryFamilies(m.actor).includes(BuffLoadout.family(part))))));
    const hasQueuedCast = providers.some((provider) => Number(provider?.session?.pendingSupportCast?.expiresAt || 0) > Date.now()
        && (!options.raidRecovery || members.some((m) => {
            const pending = provider.session.pendingSupportCast;
            const skill = supportSkills(provider).find((s) => Number(s.fetchSelfId()) === Number(pending.skillId));
            return Number(m.actor.fetchId()) === Number(pending.targetId) && skill && actionAllowed({ provider, target: m.actor, skill }, options);
        })));
    const planning = createPlanningContext(members, options);
    return hasActiveReservation || hasQueuedCast || allActions(members, providers, false, planning)
        .filter((a) => actionAllowed(a, options))
        .some((a) => (options.raidRecovery
            ? inSupportRange(a.provider, a.target, a.skill) && Number(a.provider.fetchMp?.() || 0) / Math.max(1, Number(a.provider.fetchMaxMp?.() || 1)) >= MIN_SUPPORT_MP_RATIO
            : canStartSupportCast(a, planning)));
}

function nextAction(caster, members, providers = members.map((m) => m.actor).filter(Boolean), options = {}) {
    const cacheOwner = members.find((m) => m?.leader)?.actor || members[0]?.actor || null;
    const preferGroupBuffs = options.preferGroupBuffs ?? raidBuffPreference(members);
    const cacheKey = `${partyActionCacheKey(members, providers)}|${options.partyMusicLast === true ? 'music_last' : 'default'}|${preferGroupBuffs}|${options.musicOnly === true}|${options.allowAttackInterrupt === true}|${options.raidRecovery === true}|${options.castInPlace === true}`;
    const now = Date.now();
    const cached = cacheOwner && partyActionCache.get(cacheOwner);
    let next, reused = false;
    if (cached && cached.key === cacheKey && cached.revision === supportPlanRevision && now - cached.at < PARTY_ACTION_CACHE_MS) {
        next = cached.action;
        reused = true;
    } else {
        const planning = createPlanningContext(members, { ...options, preferGroupBuffs });
        const eligible = allActions(members, providers, true, planning)
            .filter((a) => actionAllowed(a, options) && canStartSupportCast(a, planning));
        const idx = addon.botSupportPlanPickBestAction(eligible.map(mapActionKey), options.partyMusicLast === true);
        next = idx != null ? eligible[idx] : null;
        if (cacheOwner) partyActionCache.set(cacheOwner, { key: cacheKey, revision: supportPlanRevision, at: now, action: next });
    }
    if (!next || (caster && next.provider !== caster)) return null;
    if (reused && (next.target?.state?.fetchDead?.() || !actionAllowed(next, options)
        || !canStartSupportCast(next, createPlanningContext(members, options))
        || !needsSkill(next.target, next.skill) || !canPlanSupportAction(next.target, next.provider, next.skill, members)
        || isReserved(next.target, next.skill))) {
        partyActionCache.delete(cacheOwner);
        return nextAction(caster, members, providers, options);
    }
    return next;
}

function rebuffRequest(target, providers) {
    const candidates = allActions([{ actor: target, leader: true }], providers, false);
    const idx = addon.botSupportPlanPickBestAction(candidates.map(mapActionKey), false);
    const candidate = idx != null ? candidates[idx] : null;
    return candidate ? { provider: candidate.provider, effect: candidate.skill.fetchSemantic().effect, skill: candidate.skill } : null;
}

module.exports = {
    REFRESH_THRESHOLD_MS, CAST_RESERVATION_MS, PENDING_SUPPORT_CAST_TIMEOUT_MS, MIN_SUPPORT_MP_RATIO,
    supportSkills, desiredLoadout, isUsefulForTarget, situationalBuffUseful, partyAuraCanReach,
    needsSkill, isUrgentPartyMusicRefresh, actionCompare, hasPendingAction, reserve,
    queueSupportCast, beginSupportCast, cancelPendingSupportCast, finishSupportCast, cancelSupportCast,
    nextAction, nextPartyAction: (members, providers, options) => nextAction(null, members, providers, options),
    canPlanSupportAction, rebuffRequest
};
