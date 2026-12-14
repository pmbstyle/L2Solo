'use strict';

const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Equipment = invoke('GameServer/Bot/AI/BotEquipmentCompatibility');
const Diagnostics = require('../Economy/EconomyDiagnostics');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botClassPolicyHasLearnedSkill', 'botClassPolicyModeFor', 'botClassPolicyProfileCompute',
    'botClassPolicyReserveRatio', 'botClassPolicyOffensiveMpReserve',
    'botClassPolicyOffensivePreference', 'botClassPolicyBuffUseful'
])();

const numOpt = (v) => (v === null || v === undefined ? undefined : Number(v));
const strOpt = (v) => (v === null || v === undefined ? undefined : String(v));

function classIdOf(actor) {
    const raw = Roles.classIdOf(actor) ?? actor?.template?.classId;
    return raw === null || raw === undefined || raw === '' ? null : Number(raw);
}

function hasSkill(actor, skillId, level) {
    if (actor?.skillset) {
        const skills = actor.skillset.fetchSkills?.() || actor.skillset.skills;
        if (Array.isArray(skills)) return skills.some((skill) => Number(skill.fetchSelfId?.() ?? skill.selfId) === skillId);
        return !!actor.skillset.fetchSkill?.(skillId);
    }
    const effectiveLevel = Number(level ?? actor?.fetchLevel?.() ?? actor?.level ?? actor?.stats?.level ?? 1);
    return addon.botClassPolicyHasLearnedSkill(numOpt(classIdOf(actor)), Number(skillId), effectiveLevel);
}

function hotPartyAlone(session) {
    const roster = invoke('GameServer/Bot/AI/HotBackgroundParty').roster(session);
    if (!roster.length) return false;
    const selfId = session.actor?.fetchId?.();
    return !roster.some((member) => member.actor && member.actor.fetchId() !== selfId
        && !member.actor.state?.fetchDead?.() && !member.actor.isDead?.());
}

function modeFor(actor, context = {}) {
    const session = context.session || actor?.session;
    const explicit = ['solo_pve', 'party_pve', 'solo_pvp', 'party_pvp'].includes(context.mode);
    const alreadyParty = context.party === true || context.mode === 'party' || context.mode === 'duo'
        || !!actor?.party?.partyId || session?.partyCompanion === true;
    let hotBgAlone;
    if (!explicit && !alreadyParty && session?.hotBackgroundPartyId) {
        hotBgAlone = hotPartyAlone(session);
        if (hotBgAlone && Diagnostics.active()) Diagnostics.count('class_mode', 'hot_party_alone', 'solo');
    }
    return addon.botClassPolicyModeFor(
        strOpt(context.mode), context.party === undefined ? undefined : context.party === true,
        Boolean(actor?.party?.partyId), session?.partyCompanion === undefined ? undefined : session.partyCompanion === true,
        hotBgAlone, context.pvp === undefined ? undefined : context.pvp === true
    );
}

function profileFor(actor, context = {}) {
    const classId = classIdOf(actor), role = Roles.inferRole(actor), mode = modeFor(actor, context);
    const isSummoner = Roles.isSummoner(actor);
    const hasRecharge = !isSummoner && role === 'healer' ? hasSkill(actor, 1013, context.level) : false;
    const { supported, manaReserve, purpose } = addon.botClassPolicyProfileCompute(
        numOpt(classId), String(role), mode, isSummoner, hasRecharge
    );
    return { classId, supported, role, mode, manaReserve, purpose, equipment: Equipment.profileFor(role, classId) };
}

const reserveRatio = (role) => addon.botClassPolicyReserveRatio(strOpt(role));

function offensiveMpReserve(classProfile, role, pvp = false) {
    if (role === 'mage') return 0;
    return addon.botClassPolicyOffensiveMpReserve(
        Boolean(classProfile.supported), Number(classProfile.manaReserve ?? 0), strOpt(role), Boolean(pvp)
    );
}

function offensivePreference(actor, target, skill, context = {}) {
    void target;
    const profile = context.classProfile || profileFor(actor, context);
    const semantic = skill.fetchSemantic?.() || {};
    const isDrain = semantic.skillType === 'drain' || skill.fetchSkillType?.() === 'drain';
    const missingHp = isDrain ? Number(actor.fetchMaxHp?.() || 0) - Number(actor.fetchHp?.() || 0) : 0;
    const hasLivingServitor = profile.purpose === 'servitor' && Boolean(actor.summon) && !actor.summon.isDead?.();
    const consumedMp = hasLivingServitor ? (Number(skill.fetchConsumedMp?.()) || 0) : 0;
    const { score, reasons } = addon.botClassPolicyOffensivePreference(
        profile.mode, profile.purpose, isDrain, missingHp, hasLivingServitor, consumedMp
    );
    return { score, reasons, profile };
}

function buffUseful(actor, effect) {
    const classId = classIdOf(actor), role = Roles.inferRole(actor);
    const weaponKind = effect === 'vampiric_rage' ? strOpt(actor?.backpack?.fetchTotalWeaponKind?.()) : undefined;
    return addon.botClassPolicyBuffUseful(
        numOpt(classId), String(role), typeof effect === 'string' ? effect : undefined, weaponKind
    ) ?? null;
}

module.exports = { classIdOf, hasSkill, modeFor, profileFor, reserveRatio, offensiveMpReserve, offensivePreference, buffUseful };
