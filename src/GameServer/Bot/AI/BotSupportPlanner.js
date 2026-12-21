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
const Plan = require('./PartySupportPlan');
const BuffLoadout = invoke('GameServer/Bot/AI/PartyBuffLoadout');

const REFRESH_THRESHOLD_MS = 2 * 60 * 1000;
const REFRESH_FRACTION = 0.25;
const CAST_RESERVATION_MS = 5000;
const PENDING_SUPPORT_CAST_TIMEOUT_MS = 30000;
const MIN_SUPPORT_MP_RATIO = 0.35;
// These effects are situational utility, not part of the ordinary field
// package. Keeping them out of the party planner prevents a buffer/healer
// from spending MP and pausing pulls for a buff the group cannot use.
const EXCLUDED_PARTY_BUFF_EFFECTS = new Set(['kiss_of_eva']);

const PHYSICAL_ROLES = new Set(['tank', 'dagger', 'archer', 'dps']);
const CASTER_ROLES = new Set(['mage', 'healer', 'buffer']);
const DAMAGE_DEALER_ROLES = new Set(['dagger', 'archer', 'dps']);
const SITUATIONAL_BUFF_EFFECTS = new Set([
    'decrease_weight',
    'holy_weapon',
    'mental_shield',
    'resist_poison'
]);
const ENCOUNTER_CONTEXT_CACHE_MS = 500;
const ENCOUNTER_CONTEXT_HOLD_MS = 60000;
const encounterContextCache = new WeakMap();
const PARTY_ACTION_CACHE_MS = 250;
const partyActionCache = new WeakMap();
let supportPlanRevision = 0;

// These are single-target buffs whose value depends on the recipient's combat
// role. Defensive, resistance and movement buffs intentionally stay universal.
const INDIVIDUAL_BUFF_TARGET_ROLES = {
    power_of_paagrio: PHYSICAL_ROLES,
    might: PHYSICAL_ROLES,
    holy_weapon: PHYSICAL_ROLES,
    focus: PHYSICAL_ROLES,
    haste: PHYSICAL_ROLES,
    guidance: PHYSICAL_ROLES,
    death_whisper: PHYSICAL_ROLES,
    chant_of_fury: PHYSICAL_ROLES,
    chant_of_rage: PHYSICAL_ROLES,
    vampiric_rage: PHYSICAL_ROLES,
    eye_of_paagrio: PHYSICAL_ROLES,
    berserker_spirit: DAMAGE_DEALER_ROLES,
    rage_of_paagrio: DAMAGE_DEALER_ROLES,
    soul_of_paagrio: CASTER_ROLES,
    wisdom_of_paagrio: CASTER_ROLES,
    blessed_soul: CASTER_ROLES,
    empower: CASTER_ROLES,
    concentration: CASTER_ROLES,
    acumen: CASTER_ROLES,
    wild_magic: CASTER_ROLES
};

function supportSkills(actor) {
    const skills = actor?.skillset?.fetchSkills?.() || actor?.skillset?.skills || [];
    const overlay = HotBotPolicyOverlay.get(actor?.session);
    const excluded = new Set(overlay?.buffPolicy?.excluded || []);
    return skills
        .filter((skill) => skill && !skill.fetchPassive?.())
        .filter((skill) => {
            const semantic = skill.fetchSemantic?.();
            // Heal-over-time effects are represented as temporary buffs for
            // the effect engine, but they are not part of the persistent
            // party-buff package. Treating a 15-second HoT as a rebuff makes
            // the support planner request it continuously and pauses pulling.
            const skillType = skill.fetchSkillType?.();
            const periodicHeal = skillType === 'hot' || skillType === 'healHot' || skillType === 'manaHot';
            const effect = String(semantic?.effect || '').toLowerCase();
            return !periodicHeal &&
                semantic?.effectType === 'buff' &&
                !EXCLUDED_PARTY_BUFF_EFFECTS.has(semantic.effect) &&
                !excluded.has(effect) &&
                // The current policy is deny-by-exception. Ignore the legacy
                // `allowed` field so one old `allow` command cannot turn the
                // whole support package exclusive.
                ['friendly', 'ally', 'party'].includes(semantic.target);
        });
}

const normalizedEffect = BuffLoadout.normalize;

function actorPoint(actor) {
    if (
        !actor ||
        typeof actor.fetchLocX !== 'function' ||
        typeof actor.fetchLocY !== 'function'
    ) {
        return null;
    }
    const locX = Number(actor.fetchLocX());
    const locY = Number(actor.fetchLocY());
    if (!Number.isFinite(locX) || !Number.isFinite(locY)) return null;
    return { locX, locY };
}

function distance2d(a, b) {
    const from = actorPoint(a);
    const to = actorPoint(b);
    if (!from || !to) return null;
    return Math.hypot(from.locX - to.locX, from.locY - to.locY);
}

function partyAuraRadius(skill) {
    const semantic = skill?.fetchSemantic?.() || {};
    const partyAura = (semantic.target === 'party' || skill?.fetchTargetKind?.() === 'party') &&
        Number(skill?.fetchDistance?.()) < 0;
    if (!partyAura) return null;
    return Math.max(0, Number(semantic.radius) || 0);
}

function partyAuraCanReach(provider, target, skill) {
    const radius = partyAuraRadius(skill);
    if (radius === null || radius <= 0) return true;
    const distance = distance2d(provider, target);
    // Unit tests and legacy actors without position data remain eligible. A
    // live party aura, however, must be planned against its real effect area.
    return distance === null || distance <= radius;
}

function skillTokens(skill) {
    const semantic = skill?.fetchSemantic?.() || {};
    return [
        skill?.fetchName?.(),
        semantic.effect,
        semantic.trait,
        semantic.effectType
    ].filter(Boolean).join(' ').toLowerCase();
}

function encounterContext(members) {
    const actors = members.map((member) => member?.actor).filter(Boolean);
    const actorIds = new Set(actors.map((actor) => Number(actor.fetchId?.())).filter(Number.isFinite));
    const seen = new Set();
    const nearby = actors.flatMap((actor) => {
        const point = actorPoint(actor);
        if (!point || !World.npc?.grid || typeof World.fetchNpcsInRadius !== 'function') return [];
        return World.fetchNpcsInRadius(point.locX, point.locY, 1400);
    }).filter((npc) => {
        const id = Number(npc?.fetchId?.());
        if (seen.has(id)) return false;
        seen.add(id);
        if (BotRaidSafety.isProtectedRaidEntity(npc)) return false;
        if (!npc?.fetchAttackable?.() || npc.isDead?.()) return false;
        const targetingParty = actorIds.has(Number(npc.fetchDestId?.()));
        return targetingParty || actors.some((actor) => {
            const gap = distance2d(actor, npc);
            return gap !== null && gap <= 1400;
        });
    });
    const names = nearby.map((npc) => String(npc.fetchName?.() || '')).join(' ').toLowerCase();
    const skills = nearby.flatMap((npc) => npc.fetchCombatSkills?.() || npc.skillset?.fetchSkills?.() || npc.skillset?.skills || []);
    const tokens = skills.map(skillTokens).join(' ');
    return {
        undead: nearby.some((npc) => npc.fetchUndead?.() === true) ||
            /\b(zombie|skeleton|ghoul|ghost|corpse|bone|undead|doom|shade|specter|spirit|vampire)\b/.test(names),
        poison: /\b(poison|venom|toxin)\b/.test(`${names} ${tokens}`),
        mental: actors.some(actor=>!!actor.session?.pvpDefense) || /\b(fear|sleep|derangement|mental|madness)\b/.test(`${names} ${tokens}`),
        bleed: /\b(bleed|bleeding)\b/.test(tokens),
        stun: /\b(stun|shock)\b/.test(tokens),
        fire: /\bfire\b/.test(tokens), water: /\bwater\b/.test(tokens),
        wind: /\bwind\b/.test(tokens), earth: /\bearth\b/.test(tokens),
        elemental: /\b(fire|water|wind|earth)\b/.test(tokens)
    };
}

function cachedEncounterContext(members) {
    const cacheOwner = members.find((member) => member?.leader)?.actor || members[0]?.actor;
    if (!cacheOwner || (typeof cacheOwner !== 'object' && typeof cacheOwner !== 'function')) {
        return encounterContext(members);
    }
    const memberKey = members.map((member) => actorOrder(member?.actor)).sort((a, b) => a - b).join(',');
    const now = Date.now();
    const cached = encounterContextCache.get(cacheOwner);
    if (cached && cached.memberKey === memberKey && now - cached.at < ENCOUNTER_CONTEXT_CACHE_MS) {
        return cached.context;
    }
    const context = encounterContext(members);
    // Brief gaps between pulls must not strip resistance buffs and buy them
    // again on the next spawn. Keep recently observed threats for one minute.
    const seenAt = cached?.memberKey === memberKey ? { ...cached.seenAt } : {};
    for (const key of Object.keys(context)) {
        if (context[key]) seenAt[key] = now;
        else if (seenAt[key] !== undefined && now - seenAt[key] < ENCOUNTER_CONTEXT_HOLD_MS) context[key] = true;
    }
    encounterContextCache.set(cacheOwner, { memberKey, at: now, context, seenAt });
    return context;
}

function partyActionCacheOwner(members) {
    return members.find((member) => member?.leader)?.actor || members[0]?.actor || null;
}

function actorSupportStateKey(actor) {
    const effects = Object.values(actor?.effects || {})
        .map((effect) => Number(effect?.sequence) || `${effect?.key}:${effect?.id}:${effect?.level}`)
        .sort()
        .join('.');
    const reservations = Object.entries(actor?.supportReservations || {})
        .filter(([, reservation]) => Number(reservation?.expiresAt || 0) > Date.now())
        .map(([key, reservation]) => `${key}:${reservation?.casterId}:${reservation?.expiresAt}`)
        .sort()
        .join('.');
    return [
        actorOrder(actor),
        actor?.state?.fetchDead?.() ? 1 : 0,
        Number(actor?.fetchMp?.() || 0),
        isBusy(actor) ? 1 : 0,
        actor?.backpack?.equipmentRevision || 0,
        effects,
        reservations
    ].join(':');
}

function partyActionCacheKey(members, providers) {
    const memberKey = members.map((member) => [
        actorSupportStateKey(member?.actor),
        member?.leader === true ? 1 : 0,
        member?.puller === true ? 1 : 0
    ].join(':')).join(',');
    const providerKey = providers.map(actorSupportStateKey).join(',');
    return `${memberKey}|${providerKey}`;
}

function invalidatePartyActionCache() {
    supportPlanRevision += 1;
}

function situationalBuffUseful(effect, context = {}) {
    const key = normalizedEffect(effect);
    if (!SITUATIONAL_BUFF_EFFECTS.has(key)) return true;
    if (key === 'holy_weapon') return context.undead === true;
    if (key === 'resist_poison') return context.poison === true;
    if (key === 'mental_shield') return context.mental === true;
    // Inventory load is not yet exposed as authoritative runtime state. Keep
    // Decrease Weight on-demand instead of making every field party cast it.
    return false;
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
        effects: new Map(),
        capacity: new Map(),
        providerSkills: new Map(),
        auraRecipients: new Map(),
        auraCapacity: new Map()
    };
}

function planningEffects(target, planning = null) {
    if (!planning) return EffectStore.list(target);
    if (!planning.effects.has(target)) {
        planning.effects.set(target, EffectStore.list(target));
    }
    return planning.effects.get(target);
}

function isUsefulForTarget(target, skill, provider = null, context = {}, planning = null) {
    const semantic = skill?.fetchSemantic?.() || {};
    if (!Intent.alive(target)) return false;
    if (skill?.fetchTargetKind?.() === 'ally' && !partyAuraRecipients([], provider, skill, planning).includes(target)) return false;
    const setting = Plan.preference(provider, target, skill);
    if (setting !== undefined) {
        return setting && BuffLoadout.canTarget(target, semantic.effect) && partyAuraCanReach(provider, target, skill);
    }
    if (!situationalBuffUseful(semantic.effect, context)) return false;
    if (!BuffLoadout.useful(target,skill,context)) return false;
    // Party skills retain their native all-members behaviour. The role policy
    // only prevents wasting individual casts on roles that cannot use them.
    if (semantic.target === 'party' || skill?.fetchTargetKind?.() === 'party') {
        return partyAuraCanReach(provider, target, skill);
    }

    const effect = normalizedEffect(semantic.effect);
    const classUseful = ClassPolicy.buffUseful(target, effect);
    if (classUseful !== null) return classUseful;
    const allowedRoles = INDIVIDUAL_BUFF_TARGET_ROLES[effect];
    return !allowedRoles || allowedRoles.has(BotRoles.inferRole(target));
}

function statKeys(skill) {
    const semantic = skill.fetchSemantic?.() || {};
    // Match both the C4 stat slot and the semantic effect key.  Older saved
    // newbie buffs had an empty stats object, but still carried their effect
    // identity (for example `shield`).  Treating only pDefMul/runSpdAdd as a
    // match made the planner recast a buff it could never downgrade.
    return [...new Set([
        ...Object.keys(semantic.stats || {}),
        semantic.effect
    ].filter(Boolean))];
}

function overlaps(effect, keys) {
    const effectKeys = Object.keys(effect?.stats || {});
    if (effectKeys.length > 0 && keys.some((key) => effectKeys.includes(key))) return true;
    return keys.includes(effect?.key) || keys.includes(effect?.category);
}

function isPartyMusic(skill) {
    const semantic = skill?.fetchSemantic?.() || {};
    const effect = normalizedEffect(semantic.effect);
    return semantic.isDance === true || effect.startsWith('song_') || effect.startsWith('dance_');
}

function matchesSkillEffect(effect, skill, keys) {
    const skillId = Number(skill?.fetchSelfId?.() || 0);
    const semantic = skill?.fetchSemantic?.() || {};
    const effectKey = normalizedEffect(semantic.effect);
    const exactIdentity = Number(effect?.id || 0) === skillId ||
        normalizedEffect(effect?.key) === effectKey ||
        normalizedEffect(effect?.category) === effectKey;
    if (exactIdentity) return true;
    if (semantic.stackFamily && effect?.stackFamily) {
        return semantic.stackFamily === effect.stackFamily;
    }

    // Songs and dances are separate party effects even when another buff
    // happens to expose the same stat (for example Chant of Rage and Dance
    // of Fire both use pCritDamageMul). Stat overlap remains a compatibility
    // fallback for ordinary legacy buffs, but must not suppress party music.
    const effectMusic = /^(song|dance)_/.test(normalizedEffect(effect?.key));
    return !isPartyMusic(skill) && !effectMusic && effect?.type !== 'item_passive' && overlaps(effect, keys);
}

function refreshThresholdMs(skill) {
    const durationMs = Number(skill?.fetchBuffTime?.() ?? skill?.fetchSemantic?.().durationMs ?? 0);
    if (!Number.isFinite(durationMs) || durationMs <= 0) return REFRESH_THRESHOLD_MS;
    // A two-minute song/dance used to have the same refresh threshold as its
    // complete lifetime, so it was considered stale immediately after landing.
    // Refresh the last quarter of a known-duration effect while retaining the
    // existing two-minute window for long buffs and legacy skill objects.
    return Math.min(REFRESH_THRESHOLD_MS, Math.floor(durationMs * REFRESH_FRACTION));
}

function isCountedBuff(effect) {
    return EffectStore.includedInBuffCount(effect);
}

function buffCapacity(target, planning = null) {
    if (planning?.capacity.has(target)) return planning.capacity.get(target);
    const effects = planningEffects(target, planning);
    const debuffCount = effects.filter((effect) => effect.type === 'debuff').length;
    const limit = Number(EffectStore.BUFF_LIMIT) || 20;
    const reservedDebuffs = Number(EffectStore.DEBUFF_RESERVED_SLOTS) || 10;
    const allowed = Math.max(0, limit - Math.max(0, debuffCount - reservedDebuffs));
    const used = effects.filter(isCountedBuff).length;
    const capacity = { allowed, used };
    planning?.capacity.set(target, capacity);
    return capacity;
}

function supportEffectReusesSlot(target, skill, planning = null) {
    const semantic = skill?.fetchSemantic?.() || {};
    const effectKey = normalizedEffect(semantic.effect);
    const stackFamily = semantic.stackFamily;
    return planningEffects(target, planning).some((effect) => (
        normalizedEffect(effect.key) === effectKey ||
        (!!stackFamily && effect.stackFamily === stackFamily)
    ));
}

function hasSupportBuffCapacity(target, skill, planning = null) {
    const semantic = skill?.fetchSemantic?.() || {};
    const incoming = {
        type: semantic.effectType || 'buff',
        toggle: semantic.toggle === true,
        stackFamily: semantic.stackFamily
    };
    if (!isCountedBuff(incoming)) return true;

    // A refresh or a native stack replacement reuses an existing slot. This
    // also preserves deliberate upgrades such as a stronger Might family
    // effect while preventing a new unrelated buff from evicting an older one.
    if (supportEffectReusesSlot(target, skill, planning)) return true;

    const capacity = buffCapacity(target, planning);
    return capacity.used < capacity.allowed;
}

function allyRecipients(provider, skill) {
    if (!provider) return [];
    return Attack.prototype.resolveSkillTargets.call(Attack.prototype, provider.session, provider, provider, skill).filter(Intent.alive);
}

function partyAuraRecipients(members, provider, skill, planning = null) {
    const ally = skill?.fetchTargetKind?.() === 'ally';
    if (!ally && partyAuraRadius(skill) === null) return [];

    let providerCache = planning?.auraRecipients.get(provider);
    if (providerCache?.has(skill)) return providerCache.get(skill);
    if (planning && !providerCache) {
        providerCache = new Map();
        planning.auraRecipients.set(provider, providerCache);
    }
    if (ally) {
        const recipients = allyRecipients(provider, skill);
        providerCache?.set(skill, recipients);
        return recipients;
    }

    const actors = [];
    const seen = new Set();
    const addActor = (actor) => {
        if (!actor || seen.has(actor)) return;
        seen.add(actor);
        actors.push(actor);
    };
    members.forEach((member) => addActor(member?.actor));

    // Direct player-requested buffs may pass only the player as `members`,
    // while the native party aura still reaches the complete party.
    const providerSession = provider?.session;
    const leaderSession = providerSession?.partyCompanion === true && providerSession.followPlayerSession
        ? providerSession.followPlayerSession
        : providerSession;
    if (leaderSession) {
        try {
            const PartyAwareness = invoke('GameServer/Bot/AI/PartyAwareness');
            PartyAwareness.partyActors(leaderSession).forEach(addActor);
        } catch (error) { FailureLog.note('ai.support_recipients', error); }
    }

    const recipients = [];
    actors.forEach((actor) => {
        if (actor.state?.fetchDead?.() === true || actor.isDead?.() === true) return;
        if (partyAuraCanReach(provider, actor, skill) && Plan.preference(provider, actor, skill) !== false) recipients.push(actor);

        try {
            const SummonControl = invoke('GameServer/Npc/SummonControl');
            const summon = SummonControl.activeSummon(actor);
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
    if (planning && !providerCache) {
        providerCache = new Map();
        planning.auraCapacity.set(provider, providerCache);
    }

    // A party aura is applied to every recipient in range, not only to the
    // selected primary target. A single full recipient without this effect
    // would otherwise cause the native cast to evict another buff and restart
    // the planner's rotation.
    const canPlan = recipients.every((recipient) => (
        !needsSkill(recipient, skill, planning) || hasSupportBuffCapacity(recipient, skill, planning)
    ));
    providerCache?.set(skill, canPlan);
    return canPlan;
}

function needsSkill(target, skill, planning = null) {
    const keys = statKeys(skill);
    const level = Number(skill.fetchLevel?.() || 1);
    const semantic = skill.fetchSemantic?.() || {};
    const current = planningEffects(target, planning)
        .filter((effect) => effect.type !== 'debuff')
        // The effect id is the authoritative identity for a completed cast.
        // Keep the stat/effect-key fallback for old saved effects, but do not
        // re-request a buff merely because an older payload lacked its modern
        // semantic stat keys.
        .filter((effect) => matchesSkillEffect(effect, skill, keys));

    // `activeBuffs` is retained for packet/UI compatibility only. It can outlive
    // an effect after death, dispel, or an interrupted cast, so support decisions
    // must be based exclusively on the target's structured effect state.
    const thresholdMs = refreshThresholdMs(skill);
    // Levels from different skills are not comparable (Barrier 2 and Chant 3
    // have the same strength). Use the native order for sourced stack slots.
    const sameStack = effect => !!semantic.stackFamily && effect.stackFamily === semantic.stackFamily;
    const order = Number(semantic.stackOrder) || 0;
    if (current.some(effect => sameStack(effect) && Number(effect.stackOrder || 0) > order)) return false;
    if (current.some(effect => sameStack(effect) && Number(effect.stackOrder || 0) === order
        && EffectStore.remainingMs(target, effect.key) > thresholdMs)) return false;
    const legacy = current.filter(effect => !sameStack(effect));
    if (legacy.some((effect) => Number(effect.level || 0) > level)) return false;
    if (legacy.some((effect) => Number(effect.level || 0) === level && EffectStore.remainingMs(target, effect.key) > thresholdMs)) {
        return false;
    }
    return true;
}

function canCast(actor, skill) {
    return Intent.usable(actor, skill);
}

function isBusy(actor) {
    return !!(
        actor?.state?.fetchTowards?.() ||
        actor?.state?.fetchHits?.() ||
        actor?.state?.fetchCasts?.()
    );
}

function canStartSupportCast(action, planning = null) {
    const actor = action?.provider;
    const mp = Number(actor?.fetchMp?.() || 0);
    const maxMp = Math.max(1, Number(actor?.fetchMaxMp?.() || mp || 1));
    return canCast(actor, action?.skill) &&
        actor?.canUseSkill?.(action?.skill) !== false &&
        mp / maxMp >= MIN_SUPPORT_MP_RATIO &&
        !planningEffects(actor, planning).some((effect) => (
            effect.type === 'debuff' && (effect.key === 'silence' || effect.category === 'silence')
        )) &&
        (!isBusy(actor) || planning?.allowAttackInterrupt === true
            && !actor?.state?.fetchCasts?.() && !actor?.state?.fetchTowards?.());
}

function actorOrder(actor) {
    return Number(actor?.fetchId?.() || Number.MAX_SAFE_INTEGER);
}

function supportKey(skill) {
    return statKeys(skill).sort().join('|');
}

function isReserved(target, skill) {
    const entry = target?.supportReservations?.[supportKey(skill)];
    return Number(entry?.expiresAt || 0) > Date.now();
}

function reserve(action) {
    if (!action?.target || !action?.skill) return;
    if (!action.target.supportReservations) action.target.supportReservations = {};
    const hitTime = Number(action.skill.fetchCalculatedHitTime?.() || action.skill.fetchHitTime?.() || 0);
    action.target.supportReservations[supportKey(action.skill)] = {
        casterId: actorOrder(action.provider),
        // The effect can only exist after the native hit. A fixed five-second
        // window was shorter than some C4 casts and let pulling resume early.
        expiresAt: Date.now() + Math.max(CAST_RESERVATION_MS, hitTime + 1000)
    };
    invalidatePartyActionCache();
}

function actionCompare(a, b) {
    const partyFirst = Number(b.skill.fetchTargetKind?.() === 'party') - Number(a.skill.fetchTargetKind?.() === 'party');
    if (partyFirst) return partyFirst;

    const pullerFirst = Number(b.puller) - Number(a.puller);
    if (pullerFirst) return pullerFirst;

    const leaderFirst = Number(b.leader) - Number(a.leader);
    if (leaderFirst) return leaderFirst;

    const strongerFirst = Number(b.skill.fetchLevel?.() || 1) - Number(a.skill.fetchLevel?.() || 1);
    if (strongerFirst) return strongerFirst;

    // Equivalent support should spend the dedicated buffer's MP before the
    // healer's reserve. Unique/stronger healer buffs remain eligible.
    const preserveHealer = Number(BotRoles.inferRole(a.provider) === 'healer')
        - Number(BotRoles.inferRole(b.provider) === 'healer');
    if (preserveHealer) return preserveHealer;

    const moreManaFirst = Number(b.provider.fetchMp?.() || 0) - Number(a.provider.fetchMp?.() || 0);
    if (moreManaFirst) return moreManaFirst;

    return actorOrder(a.provider) - actorOrder(b.provider);
}

function raidPreparationActionCompare(a, b) {
    // Songs and dances last only two minutes.  On a full raid roster they can
    // expire while single-target buffs are still being distributed, causing
    // preparation to restart from the first song forever.  Finish the long
    // individual package first, then apply party music immediately before the
    // pull.
    const musicLast = Number(isPartyMusic(a.skill)) - Number(isPartyMusic(b.skill));
    return musicLast || actionCompare(a, b);
}

function allActions(members, providers, respectReservations = true, planning = createPlanningContext(members)) {
    const context = cachedEncounterContext(members);
    const loadout = desiredLoadout(members,providers,context,planning);
    const beneficiaries = new Map();
    const pinned = new Map();
    for (const choice of loadout.chosen) {
        const key = choice.key + ':' + Number(choice.skill.fetchLevel?.() || 1);
        if (!beneficiaries.has(key)) beneficiaries.set(key, new Set());
        const recipients = beneficiaries.get(key);
        for (const actor of choice.beneficiaries) {
            recipients.add(actor);
            if (Plan.preference(choice.provider, actor, choice.skill)) {
                if (!pinned.has(key)) pinned.set(key, new Map());
                pinned.get(key).set(actor, choice);
            }
        }
    }
    const eligibleSkills = new Map();
    providers.forEach((provider) => {
        if (!planning.providerSkills.has(provider)) {
            // Availability is shared by every recipient during this synchronous
            // planning pass. Recheck it again immediately before dispatch.
            planning.providerSkills.set(provider, supportSkills(provider).filter(skill => canCast(provider, skill)));
        }
        const eligible = [];
        for (const skill of planning.providerSkills.get(provider)) {
            const effect = normalizedEffect(skill.fetchSemantic().effect);
            const recipients = beneficiaries.get(effect + ':' + Number(skill.fetchLevel?.() || 1));
            if (recipients && partyAuraRecipients(members, provider, skill, planning).every(actor => loadout.selected.get(actor)?.has(effect))) {
                const owners = pinned.get(effect + ':' + Number(skill.fetchLevel?.() || 1));
                eligible.push({ skill, recipients: !owners ? recipients : new Set([...recipients].filter(target => {
                    const owner = owners.get(target);
                    return !owner || (owner.provider === provider && owner.skill === skill);
                })) });
            }
        }
        eligibleSkills.set(provider, eligible);
    });
    return members
        .filter((member) => Intent.alive(member?.actor))
        .flatMap((member) => providers.flatMap((provider) => eligibleSkills.get(provider)
            .filter(({ skill, recipients }) => recipients.has(member.actor)
                && isUsefulForTarget(member.actor, skill, provider, context, planning) && needsSkill(member.actor, skill, planning) && canPlanSupportAction(member.actor, provider, skill, members, planning) && (!respectReservations || !isReserved(member.actor, skill)))
            .map(({ skill }) => ({
                provider,
                target: member.actor,
                leader: member.leader === true,
                puller: member.puller === true,
                skill,
                effect: skill.fetchSemantic().effect
            }))));
}

function learnedBuffs(provider) {
    return supportSkills(provider).filter(skill => {
        const semantic = skill.fetchSemantic();
        const required = Number(semantic.requires?.weaponsAllowed) || 0;
        return !semantic.notUsedInC4 && (!required || (required & WeaponMask.weaponMaskFor(provider)) !== 0);
    });
}

function desiredLoadout(members,providers,context=cachedEncounterContext(members),planning=createPlanningContext(members)) {
    return BuffLoadout.build(members,providers,context,{
        preferGroupBuffs: planning.preferGroupBuffs,
        skills: learnedBuffs,
        preference: Plan.preference,
        effects:actor=>planningEffects(actor,planning),
        isAura:skill=>partyAuraRadius(skill)!==null || skill.fetchTargetKind?.()==='ally',
        recipients:(rows,provider,skill)=>partyAuraRecipients(rows,provider,skill,planning),
        useful:(actor,skill,provider,encounter)=>isUsefulForTarget(actor,skill,provider,encounter,planning)
    });
}

function queueSupportCast(session, action) {
    if (!session || !action?.provider || !action?.target || !action?.skill) return false;
    session.pendingSupportCast = {
        providerId: actorOrder(action.provider),
        targetId: actorOrder(action.target),
        skillId: Number(action.skill.fetchSelfId?.() || 0),
        // skillExec can first walk into cast range. Keep the party's pull
        // pause active through that approach instead of treating the cast as
        // abandoned after the old fixed five-second window.
        expiresAt: Date.now() + PENDING_SUPPORT_CAST_TIMEOUT_MS
    };
    invalidatePartyActionCache();
    return true;
}

function isUrgentPartyMusicRefresh(action) {
    const skill = action?.skill;
    const semantic = skill?.fetchSemantic?.() || {};
    const effect = normalizedEffect(semantic.effect);
    const partyAura = semantic.target === 'party' || skill?.fetchTargetKind?.() === 'party';
    const partyMusic = semantic.isDance === true || effect.startsWith('song_') || effect.startsWith('dance_');
    return !!action?.target && partyAura && partyMusic && needsSkill(action.target, skill);
}

function beginSupportCast(session, provider, target, skill) {
    const pending = session?.pendingSupportCast;
    if (!pending || Number(pending.expiresAt || 0) <= Date.now()) {
        if (session) session.pendingSupportCast = undefined;
        return false;
    }
    const partyAura = skill?.fetchTargetKind?.() === 'party' && Number(skill?.fetchDistance?.()) < 0;
    const targetMatches = Number(pending.targetId) === actorOrder(target);
    if (
        Number(pending.providerId) !== actorOrder(provider) ||
        (!targetMatches && !partyAura) ||
        Number(pending.skillId) !== Number(skill?.fetchSelfId?.() || 0)
    ) {
        return false;
    }

    let supportTarget = target;
    if (partyAura && !targetMatches) {
        const PartyAwareness = invoke('GameServer/Bot/AI/PartyAwareness');
        const leaderSession = session?.partyCompanion === true && session.followPlayerSession
            ? session.followPlayerSession
            : session;
        supportTarget = PartyAwareness.partyActors(leaderSession)
            .find((member) => actorOrder(member) === Number(pending.targetId));
        if (!supportTarget) return false;
    }

    reserve({ provider, target: supportTarget, skill });
    session.pendingSupportCast = undefined;
    session.activeSupportCast = {
        targetId: actorOrder(supportTarget),
        skillId: Number(skill.fetchSelfId()),
        effect: normalizedEffect(skill.fetchSemantic?.().effect),
        startedAt: Date.now()
    };
    return true;
}

function cancelPendingSupportCast(session, provider, target, skill, reason = 'rejected') {
    const pending = session?.pendingSupportCast;
    const partyAura = skill?.fetchTargetKind?.() === 'party' && Number(skill?.fetchDistance?.()) < 0;
    const targetMatches = Number(pending?.targetId) === actorOrder(target);
    if (!pending ||
        Number(pending.providerId) !== actorOrder(provider) ||
        (!targetMatches && !partyAura) ||
        Number(pending.skillId) !== Number(skill?.fetchSelfId?.() || 0)) {
        return false;
    }

    session.pendingSupportCast = undefined;
    session.lastSupportOutcome = {
        outcome: 'failed',
        reason,
        targetId: pending.targetId,
        skillId: pending.skillId,
        at: Date.now()
    };
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info(
        'PartySupport :: provider=%s target=%s skill=%s outcome=failed reason=%s',
        provider?.fetchName?.() || actorOrder(provider),
        pending.targetId,
        pending.skillId,
        reason
    );
    return true;
}

function finishSupportCast(session, provider, skill) {
    const active = session?.activeSupportCast;
    if (!active || Number(active.skillId) !== Number(skill?.fetchSelfId?.() || 0)) return false;
    session.activeSupportCast = undefined;
    const PartyAwareness = invoke('GameServer/Bot/AI/PartyAwareness');
    const leaderSession = session?.partyCompanion === true && session.followPlayerSession
        ? session.followPlayerSession
        : session;
    const supportTarget = PartyAwareness.partyActors(leaderSession)
        .find((actor) => actorOrder(actor) === Number(active.targetId));
    const landed = !!supportTarget && !needsSkill(supportTarget, skill);
    session.lastSupportOutcome = {
        outcome: landed ? 'landed' : 'missed',
        targetId: active.targetId,
        skillId: active.skillId,
        effect: active.effect,
        at: Date.now()
    };
    if (landed) {
        session.roleDecision = {
            role: BotRoles.inferRole(provider),
            action: 'buff_party',
            reason: active.effect || normalizedEffect(skill?.fetchName?.()),
            targetId: active.targetId,
            skillId: active.skillId,
            outcome: 'landed',
            at: Date.now()
        };
    }
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info(
        'PartySupport :: provider=%s target=%s skill=%s effect=%s outcome=%s durationMs=%s',
        provider?.fetchName?.() || actorOrder(provider),
        active.targetId,
        active.skillId,
        active.effect || 'unknown',
        landed ? 'landed' : 'missed',
        Math.max(0, Date.now() - Number(active.startedAt || Date.now()))
    );
    if (Number(session.currentTargetId) === Number(active.targetId)) {
        session.currentTargetId = undefined;
        provider?.unselect?.();
    }
    return true;
}

function cancelSupportCast(session, provider) {
    if (!session) return false;
    const active = session.activeSupportCast;
    const pending = session.pendingSupportCast;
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
    const active = new Set(EffectStore.list(target).filter(effect => effect.type === 'buff')
        .map(effect => BuffLoadout.family(effect.key, effect.stackFamily)));
    return BuffLoadout.raidRecoveryFamilies(target).filter(family => !active.has(family));
}

function actionAllowed(action, options = {}) {
    if (options.musicOnly && !isPartyMusic(action.skill)) return false;
    if (options.castInPlace) {
        const { provider, target, skill } = action;
        if (!Intent.inRange(provider, target, skill)) return false;
        if (provider !== target && !Geo.hasLineOfSight(provider.fetchLocX(), provider.fetchLocY(), provider.fetchLocZ(),
            target.fetchLocX(), target.fetchLocY(), target.fetchLocZ())) return false;
    }
    if (!options.raidRecovery) return true;
    const semantic = action.skill.fetchSemantic?.();
    const family = BuffLoadout.family(semantic?.effect, semantic?.stackFamily);
    return missingRecoveryFamilies(action.target).includes(family)
        && Intent.inRange(action.provider, action.target, action.skill);
}

function hasPendingAction(members, providers = members.map((member) => member.actor).filter(Boolean), options = {}) {
    // A reservation only prevents two casters from duplicating the same cast;
    // it does not mean the buff has landed.  Pulling must remain paused until
    // the structured effect is actually present on the recipient.
    const hasActiveReservation = members.some((member) => Object.entries(member?.actor?.supportReservations || {})
        .some(([key, reservation]) => Number(reservation?.expiresAt || 0) > Date.now()
            && (!options.raidRecovery || key.split('|').some(part =>
                missingRecoveryFamilies(member.actor).includes(BuffLoadout.family(part))))));
    const hasQueuedCast = providers.some((provider) => (
        Number(provider?.session?.pendingSupportCast?.expiresAt || 0) > Date.now()
        && (!options.raidRecovery || members.some(member => {
            const pending = provider.session.pendingSupportCast;
            const skill = supportSkills(provider).find(skill => Number(skill.fetchSelfId()) === Number(pending.skillId));
            return Number(member.actor.fetchId()) === Number(pending.targetId) && skill
                && actionAllowed({ provider, target: member.actor, skill }, options);
        }))
    ));
    const planning = createPlanningContext(members, options);
    return hasActiveReservation || hasQueuedCast || allActions(members, providers, false, planning)
        .filter(action => actionAllowed(action, options))
        .some(action => options.raidRecovery
            // A brief cast may occupy the provider; allow the bounded raid
            // recovery window to wait, but never wait for a remote provider.
            ? Intent.inRange(action.provider, action.target, action.skill)
                && Number(action.provider.fetchMp?.() || 0) / Math.max(1, Number(action.provider.fetchMaxMp?.() || 1)) >= MIN_SUPPORT_MP_RATIO
            : canStartSupportCast(action, planning));
}

function nextAction(caster, members, providers = members.map((member) => member.actor).filter(Boolean), options = {}) {
    const cacheOwner = partyActionCacheOwner(members);
    const preferGroupBuffs = options.preferGroupBuffs ?? raidBuffPreference(members);
    const cacheKey = `${partyActionCacheKey(members, providers)}|${options.partyMusicLast === true ? 'music_last' : 'default'}|${preferGroupBuffs}|${options.musicOnly === true}|${options.allowAttackInterrupt === true}|${options.raidRecovery === true}|${options.castInPlace === true}`;
    const now = Date.now();
    const cached = cacheOwner && partyActionCache.get(cacheOwner);
    let next;
    let reused = false;
    if (
        cached &&
        cached.key === cacheKey &&
        cached.revision === supportPlanRevision &&
        now - cached.at < PARTY_ACTION_CACHE_MS
    ) {
        next = cached.action;
        reused = true;
    } else {
        const planning = createPlanningContext(members, { ...options, preferGroupBuffs });
        next = allActions(members, providers, true, planning)
            .filter(action => actionAllowed(action, options))
            .filter((action) => canStartSupportCast(action, planning))
            .sort(options.partyMusicLast === true ? raidPreparationActionCompare : actionCompare)[0] || null;
        if (cacheOwner) {
            partyActionCache.set(cacheOwner, {
                key: cacheKey,
                revision: supportPlanRevision,
                at: now,
                action: next
            });
        }
    }
    if (!next || (caster && next.provider !== caster)) return null;

    // Other companions can reuse the party-wide choice without touching the
    // effect graph again. The selected provider still validates the cached
    // action immediately before using it, so movement, death, reservations,
    // MP and a freshly landed effect cannot turn a short cache hit into a
    // stale cast.
    if (reused && (
        next.target?.state?.fetchDead?.() ||
        !actionAllowed(next, options) ||
        !canStartSupportCast(next, createPlanningContext(members, options)) ||
        !needsSkill(next.target, next.skill) ||
        !canPlanSupportAction(next.target, next.provider, next.skill, members) ||
        isReserved(next.target, next.skill)
    )) {
        partyActionCache.delete(cacheOwner);
        return nextAction(caster, members, providers, options);
    }
    return next;
}

function rebuffRequest(target, providers) {
    const candidate = allActions([{ actor: target, leader: true }], providers, false)
        .sort(actionCompare)[0];
    if (!candidate) return null;
    return {
        provider: candidate.provider,
        effect: candidate.skill.fetchSemantic().effect,
        skill: candidate.skill
    };
}

module.exports = {
    REFRESH_THRESHOLD_MS,
    CAST_RESERVATION_MS,
    PENDING_SUPPORT_CAST_TIMEOUT_MS,
    MIN_SUPPORT_MP_RATIO,
    supportSkills,
    learnedBuffs,
    invalidatePartyActionCache,
    desiredLoadout,
    isUsefulForTarget,
    situationalBuffUseful,
    partyAuraCanReach,
    needsSkill,
    isUrgentPartyMusicRefresh,
    actionCompare,
    hasPendingAction,
    reserve,
    queueSupportCast,
    beginSupportCast,
    cancelPendingSupportCast,
    finishSupportCast,
    cancelSupportCast,
    nextAction,
    nextPartyAction: (members, providers, options) => nextAction(null, members, providers, options),
    canPlanSupportAction,
    rebuffRequest
};
