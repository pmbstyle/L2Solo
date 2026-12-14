'use strict';

const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanRaidOpsOffenseItemCasts', 'clanRaidOpsOffenseBuildPlan', 'clanRaidOpsOffenseAttack'
]);
const Combat = invoke('GameServer/Bot/Population/ColdCombatProfile');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Shots = invoke('GameServer/Inventory/ShotStock');
const Rules = invoke('GameServer/Skills/C4SkillRules');
const Formulas = invoke('GameServer/Formulas');

const plans = new WeakMap();
const isMage = (fighter) => Roles.inferRole(fighter.state) === 'mage';
const num = (v, fallback = 0) => { const p = Number(v); return Number.isFinite(p) ? p : fallback; };

function expectedDamage(native, fighter, selected, target, shot, at) {
    let damage = 0;
    for (let i = 0; i < 20; i++) {
        let draw = 0;
        damage += native.attackDamage(fighter, selected, target, () => ((i + 0.5 + 7 * draw++) % 20) / 20, { vsMob: true, at, shot });
    }
    return damage / 20;
}

function planFor(fighter, target, at, charged = fighter.charged !== false) {
    let targets = plans.get(fighter);
    if (!targets) { targets = new WeakMap(); plans.set(fighter, targets); }
    let variants = targets.get(target);
    if (!variants) { variants = new Map(); targets.set(target, variants); }
    if (variants.has(charged)) return variants.get(charged);
    const native = invoke('GameServer/Bot/Population/BackgroundResolver').combat;
    const { state, profile } = fighter;
    const mp = Math.max(0, num(state.vitals?.mp ?? profile.maxMp));
    const attacker = { state, profile, vitals: { hp: profile.maxHp, mp }, charges: state.stats?.coldCombat?.charges || 0 };
    const shotPlan = Shots.planForState(state);
    const supply = charged ? { soulshot: shotPlan.kind === 'soulshot', spiritshot: shotPlan.kind !== 'soulshot',
        blessedSpiritshot: shotPlan.kind === 'blessedSpiritshot' } : null;
    const meleeShot = Combat.actionShot(supply);
    const normalAttackMs = Combat.normalAttackMs(profile, at);
    const meleeDamageAvg = expectedDamage(native, attacker, null, target, meleeShot, at);
    const mob = target.boss ? { ...target, raidBossMaxHp: target.maxHp } : target;
    const cooldowns = { ...(state.stats?.coldCombat?.cooldowns || {}) };
    const invRows = Object.values(state.inventory || {});
    const selfIds = Float64Array.from(invRows, (r) => Number(r.selfId)), amounts = Float64Array.from(invRows, (r) => num(r.amount));
    let selected = null, itemCasts = Infinity, semantic = null;
    for (let attempt = 0; attempt < 4; attempt++) {
        selected = native.chooseSkill(profile, profile.maxHp, mp, cooldowns, at,
            attacker.charges, () => 0.5, { mob, mobHp: target.maxHp, party: true });
        if (!selected?.magic || selected.skill?.spell !== true) break;
        semantic = Rules.resolveCached(selected.skill);
        itemCasts = loadNative().clanRaidOpsOffenseItemCasts(
            Number(semantic.itemConsumeId ?? selected.skill.itemId), Number(semantic.itemConsumeCount ?? selected.skill.itemCount), selfIds, amounts);
        if (!(Number(selected.skill.hp) > 0) && itemCasts > 0) break;
        cooldowns[selected.skill.selfId] = Infinity;
        selected = null;
    }
    const ok = Boolean(selected?.magic && selected.skill?.spell === true);
    const shot = ok ? Combat.actionShot(supply, selected.skill) : null;
    const plan = loadNative().clanRaidOpsOffenseBuildPlan({
        meleeDamageAvg, normalAttackMs, mp, meleeUsesShots: Boolean(meleeShot), hasSelectedSpell: ok,
        skillId: ok ? Number(selected.skill.selfId) : 0,
        hitDamageAvg: ok ? expectedDamage(native, attacker, selected, target, shot, at) : 0,
        rawCastMs: ok ? Number(Formulas.calcSkillHitTime(semantic.hitTime ?? selected.skill.hitTime ?? 1000, profile.castSpd,
            { magic: true, spiritshot: shot?.spiritshot === true, staticHitTime: Boolean(semantic.staticHitTime) })) : 0,
        rawReuse: ok ? num(semantic.reuseTime ?? selected.skill.reuse) : 0,
        staticReuse: Boolean(ok && semantic.staticReuse),
        mReuseMul: ok ? Number(Combat.statMultiplier(profile, 'mReuseMul', at)) : 1,
        mReuseDiv: ok ? Number(Combat.statMultiplier(profile, 'mReuseDiv', at)) : 1,
        castSpd: ok ? num(profile.castSpd, 333) : 333, skillReuse: ok ? num(selected.skill.reuse) : 0,
        skillMp: ok ? num(selected.skill.mp) : 0, itemCasts, spellUsesShots: Boolean(shot)
    });
    variants.set(charged, plan);
    return plan;
}

function attack(fighter, target, seconds, at, charged = fighter.charged !== false, coldReuse = false) {
    const plan = planFor(fighter, target, at, charged);
    const attackMs = !plan.hasSelected && plan.usesShots ? Combat.normalAttackMs(fighter.profile, at) : 0;
    return loadNative().clanRaidOpsOffenseAttack(plan, Number(seconds), attackMs, Boolean(coldReuse));
}

function forRaid(fighters, timestamp, physicalAttack, { coldReuse = false } = {}) {
    if (!fighters.some(isMage)) return null;
    const physical = new WeakMap();
    return (fighter, target, seconds) => {
        if (isMage(fighter)) return attack(fighter, target, seconds, timestamp, fighter.charged !== false, coldReuse);
        let targets = physical.get(fighter);
        if (!targets) { targets = new WeakMap(); physical.set(fighter, targets); }
        let variants = targets.get(target);
        if (!variants) { variants = new Map(); targets.set(target, variants); }
        const charged = fighter.charged !== false;
        if (!variants.has(charged)) variants.set(charged, physicalAttack(fighter.profile, target, charged, timestamp));
        return variants.get(charged);
    };
}

module.exports = { attack, forRaid, isMage };
