// Event-driven target tracking for hot party casts. A target owns only the
// casts that are currently in flight against it, so death handling touches a
// handful of casters instead of polling HP or scanning every online bot.
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanClanCastIsDamageSkill', 'botAiPlanClanCastIsProtectedControl',
    'botAiPlanClanCastIsTrackable', 'botAiPlanClanCastMayCast'
])();
const castsByTarget = new WeakMap(), castByActor = new WeakMap();
const optStr = (v) => (v != null && v !== '' ? String(v) : undefined);
const optNum = (v) => (v != null && Number.isFinite(Number(v)) ? Number(v) : undefined);

function pending(target) {
    return [...(castsByTarget.get(target) || [])].filter((e) => {
        if (Date.now() <= e.landsAt + 1500) return true;
        clear(e.actor);
        return false;
    });
}

function scopeFor(session) {
    const owner = session?.partyCompanion ? session.followPlayerSession : session;
    const commander = invoke('GameServer/Bot/AI/ClanCommandParty').commanderFor(owner);
    return commander?.commandParties?.size ? commander : null;
}

function expectedDamage(actor, target, skill) {
    const Rules = invoke('GameServer/Skills/C4SkillRules');
    if (![Rules.DAMAGE, Rules.DAMAGE_EFFECT, Rules.DRAIN, Rules.BLOW].includes(skill?.fetchSkillType?.())) return 0;
    const stat = (body, name) => Number(body?.[`fetchCollective${name}`]?.() ?? body?.[`fetch${name}`]?.()) || 0;
    const magic = skill.fetchSpell?.() === true, attack = stat(actor, magic ? 'MAtk' : 'PAtk'), defense = stat(target, magic ? 'MDef' : 'PDef');
    const power = Number(skill.fetchPower?.()) || 0;
    if (!(attack > 0 && defense > 0 && power > 0)) return 0;
    const Hit = invoke('GameServer/Combat/HitRules'), View = invoke('GameServer/Combat/CombatantView');
    const dmg = magic ? Hit.expectedMagicSkill(View.view({ mAtk: attack }), View.view({ mDef: defense }), { power })
        : Hit.expectedPhysicalSkill(View.view({ pAtk: attack }), View.view({ pDef: defense }), { power, blow: skill.fetchSkillType() === Rules.BLOW });
    return Math.max(0, Number(dmg) || 0) * 0.8;
}

const isDamageSkill = (skill) => addon.botAiPlanClanCastIsDamageSkill(optStr(skill?.fetchSkillType?.()));

function protectedControl(scope, target) {
    if (!target) return false;
    const effects = invoke('GameServer/Effects/EffectStore').list(target).map((e) => String(e.key || e.category || ''));
    const pendingEffects = pending(target).filter((e) => e.scope === scope).map((e) => String(e.skill?.fetchSemantic?.()?.effect || ''));
    return addon.botAiPlanClanCastIsProtectedControl(optNum(scope?.actor?.fetchDestId?.()), optNum(target.fetchId?.()), effects, pendingEffects);
}

function mayCast(session, target, skill) {
    if (skill?.fetchTargetKind?.() !== 'enemy' || !session?.partyCompanion) return true;
    const CommandParty = invoke('GameServer/Bot/AI/ClanCommandParty');
    if (!CommandParty.canAttack(session, target)) return false;
    const scope = scopeFor(session);
    if (!scope) return true;
    const sem = skill.fetchSemantic?.() || {}, dmg = expectedDamage(session.actor, target, skill);
    const Utility = invoke('GameServer/Bot/AI/BotCombatUtility'), imp = invoke('GameServer/Effects/EffectStore').impairments(target);
    const hitMs = dmg > 0 ? Utility.skillHitMs({ castSpd: Math.max(1, Utility.statOf(session.actor, 'CastSpd')),
        atkSpd: Math.max(1, Utility.statOf(session.actor, 'AtkSpd')) }, skill) : 0;
    const decision = addon.botAiPlanClanCastMayCast({
        isEnemySkill: true, partyCompanion: true, canAttack: true, hasScope: true,
        canTaunt: sem.sourceTarget === 'aura' ? true : Boolean(CommandParty.canTaunt(session, target)),
        skillType: optStr(skill.fetchSkillType?.()), effect: optStr(sem.effect), stackFamily: optStr(sem.stackFamily),
        sourceTarget: optStr(sem.sourceTarget), targetHp: Number(target.fetchHp?.() || 0), expectedDamage: dmg, hitMs,
        nowMs: Date.now(), targetProtectedControl: dmg > 0 && protectedControl(scope, target),
        impairmentDisabled: Boolean(imp.disabled), impairmentRooted: Boolean(imp.rooted),
        entries: pending(target).map((e) => {
            const es = e.skill?.fetchSemantic?.() || {};
            return { sameScope: e.scope === scope, sameActor: e.actor === session.actor, skillType: optStr(e.skill?.fetchSkillType?.()),
                effect: optStr(es.effect), stackFamily: optStr(es.stackFamily), landsAt: e.landsAt,
                expectedDamage: dmg > 0 ? expectedDamage(e.actor, target, e.skill) : 0 };
        })
    });
    if (!decision.allowed) return false;
    if (!decision.needAreaCheck) return true;
    const center = sem.sourceTarget === 'aura' ? session.actor : target;
    return !invoke('GameServer/World/World').fetchNpcsInRadius(center.fetchLocX(), center.fetchLocY(), Number(sem.radius) || 0)
        .some((npc) => protectedControl(scope, npc));
}

const isTrackable = (session, target, skill) => addon.botAiPlanClanCastIsTrackable(
    session?.partyCompanion === true, Boolean(session?.followPlayerSession), Boolean(scopeFor(session)),
    target?.fetchAttackable?.() === true, target?.fetchIsOnline?.() === true, skill?.fetchTargetKind?.() === 'enemy'
);

function clear(actor) {
    const entry = actor ? castByActor.get(actor) : null;
    if (!entry) return false;
    castByActor.delete(actor);
    const tc = castsByTarget.get(entry.target);
    if (tc) { tc.delete(entry); if (tc.size === 0) castsByTarget.delete(entry.target); }
    if (actor.attack?.activePartyCast === entry) actor.attack.activePartyCast = null;
    return true;
}

function begin(session, actor, target, skill) {
    clear(actor);
    if (!isTrackable(session, target, skill)) return false;
    const entry = { session, actor, target, skill, scope: scopeFor(session),
        landsAt: Date.now() + Math.max(1, Number(skill.fetchCalculatedHitTime?.() || skill.fetchHitTime?.() || 1000)),
        targetId: Number(target.fetchId?.() || 0) || null, skillId: Number(skill.fetchSelfId?.() || 0) || null };
    let tc = castsByTarget.get(target);
    if (!tc) { tc = new Set(); castsByTarget.set(target, tc); }
    tc.add(entry);
    castByActor.set(actor, entry);
    if (actor.attack) actor.attack.activePartyCast = entry;
    return true;
}

function cancelForDeadNpc(npc) {
    const tc = castsByTarget.get(npc);
    if (!tc?.size) return 0;
    const entries = [...tc];
    castsByTarget.delete(npc);
    let cancelled = 0;
    for (const entry of entries) {
        castByActor.delete(entry.actor);
        if (entry.actor?.attack?.activePartyCast === entry) entry.actor.attack.activePartyCast = null;
        if (!entry.session?.partyCompanion || !entry.actor?.state?.fetchCasts?.()) continue;
        if (entry.actor.attack?.abortCast?.(entry.session, entry.actor) !== true) continue;
        entry.session.lastCombatDecision = { action: 'cast_cancelled', reason: 'target_died',
            targetId: entry.targetId, skillId: entry.skillId, at: Date.now() };
        cancelled += 1;
    }
    return cancelled;
}

const trackedCount = (target) => castsByTarget.get(target)?.size || 0;
module.exports = { begin, clear, cancelForDeadNpc, isTrackable, trackedCount, mayCast, scopeFor, protectedControl, expectedDamage, isDamageSkill };
