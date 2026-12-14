const addon = require('../../../NativeAddon').createRequiredLoader([
    'botSummonerTacticsPetBuffIds', 'botSummonerTacticsIsSummonSkill',
    'botSummonerTacticsIsCorpseSummonSkill', 'botSummonerTacticsSelectSummonSkill',
    'botSummonerTacticsSelectCorpseSummonSkill', 'botSummonerTacticsSelectPetBuff',
    'botSummonerTacticsCorpseCandidateIds', 'botSummonerTacticsDecideNoSummon',
    'botSummonerTacticsDecideWithSummon'
])();
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const BotClassPolicy = invoke('GameServer/Bot/AI/BotClassPolicy');
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const SummonControl = invoke('GameServer/Npc/SummonControl');
const World = invoke('GameServer/World/World');
const PetHealRule = invoke('GameServer/Bot/AI/PetHealRule');
const PetTankRule = invoke('GameServer/Bot/AI/PetTankRule');
const TargetMatchup = invoke('GameServer/Bot/AI/BotTargetMatchup');
const DangerMoment = invoke('GameServer/Bot/AI/DangerMoment');

const PET_BUFF_IDS = new Set(addon.botSummonerTacticsPetBuffIds());
const skillsFor = (actor) => actor?.skillset?.skills || actor?.skillset?.fetchSkills?.() || [];
const fightsSolo = (session, actor) => BotClassPolicy.modeFor(actor, { session }).startsWith('solo');
const isOnOwner = (target, actor) => Number(target.fetchMostHated?.()?.fetchId?.()) === Number(actor.fetchId?.());

function skillDesc(skill, canUse) {
    const sem = skill.fetchSemantic?.() || C4SkillRules.resolve(skill);
    return {
        passive: skill.fetchPassive?.() === true,
        skillType: String(sem?.skillType || skill.fetchSkillType?.() || ''),
        targetKind: String(sem?.target || skill.fetchTargetKind?.() || ''),
        summonNpcId: Number(skill.fetchSummonNpcId?.() || 0),
        summonIsCubic: skill.fetchSummonIsCubic?.() === true,
        selfId: Number(skill.fetchSelfId?.() || 0),
        level: Number(skill.fetchLevel?.() || 0),
        consumedMp: Number(skill.fetchConsumedMp?.() || 0),
        canUse
    };
}

function isSummonSkill(skill) {
    if (!skill || skill.fetchPassive?.() === true) return false;
    const d = skillDesc(skill, true);
    return addon.botSummonerTacticsIsSummonSkill(d.passive, d.skillType, d.targetKind, d.summonNpcId, d.summonIsCubic, C4SkillRules.SUMMON);
}

function isCorpseSummonSkill(skill) {
    if (!skill || skill.fetchPassive?.() === true) return false;
    const d = skillDesc(skill, true);
    return addon.botSummonerTacticsIsCorpseSummonSkill(d.passive, d.skillType, d.targetKind, d.summonNpcId, d.summonIsCubic, C4SkillRules.SUMMON);
}

const summonSkills = (actor) => skillsFor(actor).filter(isSummonSkill);

function summonSkill(actor) {
    const candidates = summonSkills(actor);
    if (!candidates.length) return null;
    const idx = addon.botSummonerTacticsSelectSummonSkill(
        candidates.map((s) => skillDesc(s, actor.canUseSkill?.(s) !== false)),
        Number(actor.fetchMp?.() || 0), C4SkillRules.SUMMON
    );
    return idx !== undefined ? candidates[idx] : null;
}

function raisePet(session, actor, Generics) {
    if (SummonControl.activeSummon(actor) || actor?.state?.fetchSeated?.() === true) return false;
    const skill = summonSkill(actor);
    if (!skill) return false;
    Generics.skillExec(session, actor, { id: actor.fetchId(), selfId: skill.fetchSelfId(), ctrl: true });
    return true;
}

function corpseSummonSkill(actor, target = null) {
    if (!BotRoles.isNecromancer(actor) || SummonControl.activeSummon(actor)) return null;
    if (target && (target.fetchAttackable?.() !== true || target.isDead?.() !== true)) return null;
    const candidates = skillsFor(actor).filter(isCorpseSummonSkill);
    if (!candidates.length) return null;
    const idx = addon.botSummonerTacticsSelectCorpseSummonSkill(
        candidates.map((s) => skillDesc(s, actor.canUseSkill?.(s) !== false)),
        Number(actor.fetchMp?.() || 0), C4SkillRules.SUMMON
    );
    return idx !== undefined ? candidates[idx] : null;
}

function rememberNecromancerTarget(session, actor, target) {
    if (!BotRoles.isNecromancer(actor) || !target || target.fetchAttackable?.() !== true || target.isDead?.() === true) return;
    session.necromancerLastTargetId = Number(target.fetchId?.() || 0) || undefined;
    session.necromancerLastTargetAt = Date.now();
}

function corpseTarget(session, actor) {
    if (!BotRoles.isNecromancer(actor) || SummonControl.activeSummon(actor)) return null;
    const ids = addon.botSummonerTacticsCorpseCandidateIds(
        Number(session?.currentTargetId || actor.fetchDestId?.() || 0),
        Number(session?.necromancerLastTargetId || 0), Number(session?.necromancerLastTargetAt || 0), Date.now()
    );
    if (ids.length === 0) return null;
    return (World.npc?.spawns || []).find((c) => (
        ids.includes(Number(c.fetchId?.() || 0))
        && c.fetchAttackable?.() === true && c.isDead?.() === true && corpseSummonSkill(actor, c)
    )) || null;
}

function selectPetBuff(actor, summon) {
    const candidates = skillsFor(actor).filter((s) => s.fetchTargetKind?.() === 'pet' && PET_BUFF_IDS.has(Number(s.fetchSelfId())));
    if (!candidates.length) return null;
    const mapped = candidates.map((s) => {
        const sem = s.fetchSemantic?.() || C4SkillRules.resolve(s);
        return {
            targetKind: String(s.fetchTargetKind?.() || ''), selfId: Number(s.fetchSelfId?.() || 0),
            level: Number(s.fetchLevel?.() || 0), consumedMp: Number(s.fetchConsumedMp?.() || 0),
            canUse: actor.canUseSkill?.(s) !== false, semanticEffect: String(sem?.effect || ''),
            stackFamily: String(sem?.stackFamily || ''), stackOrder: Number(sem?.stackOrder)
        };
    });
    const effects = EffectStore.list(summon).map((e) => ({
        id: Number(e?.id || 0), key: String(e?.key || ''), effectType: String(e?.type || ''),
        stackFamily: String(e?.stackFamily || ''), stackOrder: Number(e?.stackOrder)
    }));
    const idx = addon.botSummonerTacticsSelectPetBuff(mapped, effects, Number(actor.fetchMp?.() || 0));
    return idx !== undefined ? candidates[idx] : null;
}

function cast(session, actor, summon, skill, Generics, reason) {
    Generics.skillExec(session, actor, { id: summon.fetchId(), selfId: skill.fetchSelfId(), ctrl: true });
    return { handled: true, reason, skill };
}

function ownerWaits(session, actor, target, action, skill = null) {
    const summon = action?.summon;
    if (!summon || typeof target?.getHating !== 'function' || !fightsSolo(session, actor)) return false;
    const view = TargetMatchup.targetView(target), onOwner = isOnOwner(target, actor);
    return PetTankRule.ownerWaits({
        petCanTake: SummonControl.canTake(summon, target, action.ordered === true), onOwner,
        ownerHate: target.getHating(actor), petHate: target.getHating(summon),
        nextHit: TargetMatchup.actorHit(actor, view, skill), petHit: onOwner ? TargetMatchup.actorHit(summon, view) : 0
    });
}

function strikesAlone(session, actor, target) {
    if (!target || !isOnOwner(target, actor) || !fightsSolo(session, actor)) return false;
    return PetTankRule.winsAlone({
        profiles: TargetMatchup.actorProfiles([actor]), hp: Number(actor.fetchHp?.() || 0),
        mp: Number(actor.fetchMp?.() || 0), enemy: DangerMoment.enemyOn(actor, target)
    });
}

function combatAction(session, actor, target, Generics) {
    if (!actor || !PetTankRule.binds(actor)) return { handled: false, reason: 'not_summoner' };
    const isNecro = BotRoles.isNecromancer(actor);
    rememberNecromancerTarget(session, actor, target);

    const summon = SummonControl.activeSummon(actor);
    if (!summon) {
        const corpseSkill = target ? corpseSummonSkill(actor, target) : null;
        const skill = !corpseSkill && !isNecro ? summonSkill(actor) : null;
        const alone = !corpseSkill && !isNecro && skill ? strikesAlone(session, actor, target) : false;
        const dec = addon.botSummonerTacticsDecideNoSummon(isNecro, Boolean(corpseSkill), Boolean(skill), alone);
        if (dec.reason === 'summon_corpse') {
            Generics.skillExec(session, actor, { id: target.fetchId(), selfId: corpseSkill.fetchSelfId(), ctrl: true });
            return { handled: dec.handled, reason: dec.reason, skill: corpseSkill, target };
        }
        if (dec.reason === 'summon_servitor') {
            Generics.skillExec(session, actor, { id: actor.fetchId(), selfId: skill.fetchSelfId(), ctrl: true });
            return { handled: dec.handled, reason: dec.reason, skill };
        }
        return { handled: dec.handled, reason: dec.reason };
    }

    const maxHp = Number(summon.fetchMaxHp?.() || 0), hp = Number(summon.fetchHp?.() || maxHp);
    const heal = PetHealRule.wantsHeal(hp, maxHp) ? PetHealRule.choose(actor) : null;
    const buff = !heal && !target ? selectPetBuff(actor, summon) : null;
    const targetId = target ? Number(target.fetchId?.() || 0) : 0;
    const dec = addon.botSummonerTacticsDecideWithSummon(
        Boolean(heal), Boolean(heal && PetHealRule.isPetHeal(heal)),
        Boolean(target), targetId, String(summon.controlMode || ''), Number(summon.attackTargetId || 0), Boolean(buff)
    );
    if (heal) return cast(session, actor, summon, heal, Generics, dec.reason);
    if (target) {
        if (dec.ordered) { actor.select?.({ id: targetId }); SummonControl.attack(session, actor, summon); }
        return { handled: dec.handled, reason: dec.reason, summon, target, ordered: dec.ordered };
    }
    if (buff) return cast(session, actor, summon, buff, Generics, dec.reason);
    if (dec.needFollow) SummonControl.startFollowOwner(session, actor, summon);
    return { handled: dec.handled, reason: dec.reason, summon };
}

function healPetBetweenFights(session, actor, Generics) {
    if (actor?.state?.fetchSeated?.() === true) return false;
    const summon = SummonControl.activeSummon(actor);
    if (!summon || summon.isDead?.()) return false;
    const maxHp = Number(summon.fetchMaxHp?.() || 0);
    if (!PetHealRule.wantsHeal(Number(summon.fetchHp?.() ?? maxHp), maxHp)) return false;
    const heal = PetHealRule.choose(actor);
    return heal ? cast(session, actor, summon, heal, Generics, PetHealRule.isPetHeal(heal) ? 'heal_summon' : 'buff_summon').handled : false;
}

function petHealWaits(actor) {
    const summon = SummonControl.activeSummon(actor);
    if (!summon || summon.isDead?.()) return false;
    const maxHp = Number(summon.fetchMaxHp?.() || 0);
    return PetHealRule.wantsHeal(Number(summon.fetchHp?.() ?? maxHp), maxHp)
        && !PetHealRule.choose(actor) && !!PetHealRule.choose(actor, { anyReuse: true });
}

function petRestView(actor) {
    const summon = SummonControl.activeSummon(actor);
    if (!summon || summon.isDead?.()) return null;
    return PetHealRule.restView(actor, Number(summon.fetchHp?.() ?? 0), Number(summon.fetchMaxHp?.() || 0));
}

module.exports = {
    healPetBetweenFights, petRestView, petHealWaits, PET_BUFF_IDS,
    isSummonSkill, isCorpseSummonSkill, summonSkill, summonSkills, raisePet,
    corpseSummonSkill, corpseTarget, combatAction, ownerWaits
};
