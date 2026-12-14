const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
const Formulas = invoke('GameServer/Formulas');
const RestPolicy = invoke('GameServer/Bot/AI/RestPolicy');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const EffectStats = invoke('GameServer/Effects/EffectStats');
const NativeSelector = require('./BotCombatUtilityNative');

const OFFENSIVE_TYPES = new Set([
    C4SkillRules.DAMAGE,
    C4SkillRules.DAMAGE_EFFECT,
    C4SkillRules.DEATH_LINK,
    C4SkillRules.FATAL,
    C4SkillRules.DRAIN,
    C4SkillRules.BLOW,
    C4SkillRules.EFFECT
]);
const MAGE_MELEE_FINISH_MAX_HITS = 2;

function clamp(value, min, max) {
    return Math.max(min, Math.min(max, value));
}

function basicAttackDamageEstimate(bot, target) {
    const pAtk = Number(bot?.fetchCollectivePAtk?.() ?? bot?.fetchPAtk?.());
    const pDef = Number(target?.fetchCollectivePDef?.() ?? target?.fetchPDef?.());
    if (!Number.isFinite(pAtk) || pAtk <= 0 || !Number.isFinite(pDef) || pDef <= 0) return 0;

    // Use an ordinary, non-critical, non-soulshot hit. Random weapon spread,
    // crits, and shots may finish sooner, but they must not make a mage run
    // into melee while the target still has meaningful HP.
    return Math.max(0, Math.round(Formulas.calcMeleeDamage(pAtk, 0, pDef)));
}

function mageMeleeFinishOpportunity(bot, target, maxHits = MAGE_MELEE_FINISH_MAX_HITS) {
    if (!target || target.isDead?.() === true || target.state?.fetchDead?.() === true) return null;
    const targetHp = Number(target.fetchHp?.());
    const damagePerHit = basicAttackDamageEstimate(bot, target);
    const hitLimit = Math.max(1, Math.floor(Number(maxHits) || MAGE_MELEE_FINISH_MAX_HITS));
    if (!Number.isFinite(targetHp) || targetHp <= 0 || damagePerHit <= 0) return null;
    if (targetHp > damagePerHit * hitLimit) return null;
    return {
        targetHp,
        damagePerHit,
        estimatedHits: Math.max(1, Math.ceil(targetHp / damagePerHit)),
        maxHits: hitLimit
    };
}

// A creature's number: the hot collective stat, else the plain one (the cold
// fight adapter, ColdClassPolicy, carries only the plain fetchers).
function statOf(creature, name) {
    const value = Number(creature?.[`fetchCollective${name}`]?.() ?? creature?.[`fetch${name}`]?.());
    return Number.isFinite(value) ? value : 0;
}

// One normal attack: the adapter's own time (cold), else the hot Attack.js
// cycle of the equipped weapon (Formulas.normalAttackMs).
function normalAttackMs(bot) {
    if (bot?.fetchNormalAttackMs) return bot.fetchNormalAttackMs();
    const weapon = bot?.backpack?.fetchEquippedWeapon?.();
    const bow = weapon?.fetchKind?.() === 'Weapon.Bow';
    return Math.max(1, Formulas.normalAttackMs(statOf(bot, 'AtkSpd'), { bow,
        reuseDelay: weapon?.fetchAttackReuseDelay?.(), reuseMul: bow ? EffectStats.multiplier(bot, 'atkReuseMul') : 1 }));
}

// MP a resting bot wins back per ms: the adapter's cold rest rate, else the
// hot Automation's regeneration per its 3 s tick in the faster posture
// (seated, or standing: RestPolicy.sitsToRest).
function seatedMpPerMs(bot) {
    if (bot?.fetchSeatedMpPerMs) return bot.fetchSeatedMpPerMs();
    const amount = (options) => Number(bot?.automation?.fetchRevMpAmount?.(bot, options)) || 0;
    return Math.max(0, amount({ seated: true }), amount({ standing: true })) / Formulas.REGEN_TICK_MS;
}

function seatedHpPerMs(bot) {
    if (bot?.fetchSeatedHpPerMs) return bot.fetchSeatedHpPerMs();
    return Math.max(0, Number(bot?.automation?.fetchRevHpAmount?.(bot, { seated: true })) || 0) / Formulas.REGEN_TICK_MS;
}

// The share of a full rest a spent MP costs: the share of the bar spent.
function restShare(mp, maxMp) {
    return clamp(1 - ((Number(mp) || 0) / Math.max(1, Number(maxMp) || 1)), 0, 1);
}

// The seated ms one spent MP costs a bot that sits for mana, else 0.
function restMsPerMp(bot, party = false, sharedHunt = false) {
    const seated = seatedMpPerMs(bot);
    if (!(seated > 0) || !RestPolicy.sitsForMana(bot, party)) return 0;
    const spent = restShare(bot.fetchMp?.(), bot.fetchMaxMp?.());
    // A mage can stop the whole party for MP. Even at full mana price
    // half the refill time, rising to the full cost as the bar empties.
    return (sharedHunt ? (1 + spent) / 2 : spent) / seated;
}

// The numbers every candidate of one pick shares (once per select), or null
// when the bot or target lacks them (no price, the old pick stands).
function priceContext(bot, target, policy = {}) {
    const pAtk = statOf(bot, 'PAtk'), pDef = statOf(target, 'PDef'), mDef = statOf(target, 'MDef');
    const targetHp = Number(target?.fetchHp?.());
    if (!(pAtk > 0 && pDef > 0 && mDef > 0 && targetHp > 0)) return null;
    const party = String(policy.classProfile?.mode || '').startsWith('party');
    const attackRate = Roles.usesCasterWeaponCombat(bot) ? 0
        : Math.min(targetHp, basicAttackDamageEstimate(bot, target)) / normalAttackMs(bot);
    return { pAtk, pDef, mDef, targetHp, attackRate, mAtk: statOf(bot, 'MAtk'),
        atkSpd: Math.max(1, statOf(bot, 'AtkSpd')), castSpd: Math.max(1, statOf(bot, 'CastSpd')),
        huntTargets: policy.huntTargets, restMsPerMp: restMsPerMp(bot, party, !!policy.huntTargets) };
}

function skillHitMs(context, skill) {
    const spell = skill.fetchSpell?.() === true;
    return Formulas.calcSkillHitTime(Number(skill.fetchHitTime?.()) || (spell ? 1000 : 600),
        spell ? context.castSpd : context.atkSpd, { magic: spell });
}

const PRICE_HELPERS = Object.freeze({ priceContext });

function manaPrice(context, decision, totalMp = decision.cost, extraMs = 0) {
    return NativeSelector.manaPrice(context, decision, totalMp, extraMs);
}

function policyAdjustment(skill, role, range, cost, maxMp, policy = {}) {
    return NativeSelector.policyAdjustment(skill, role, range, cost, maxMp, policy);
}

function evaluate(bot, target, skill, role, policy = {}) {
    return NativeSelector.selectTurn(bot, target, role, policy,
        { wantReady: true, wantCharge: false, isSingle: true, singleSkill: skill }, PRICE_HELPERS);
}

function select(bot, target, role, policy = {}) {
    return NativeSelector.selectTurn(bot, target, role, policy,
        { wantReady: true, wantCharge: false }, PRICE_HELPERS);
}

// The offensive pick and the charge plan that competes with it, from one
// native Rust pass: { ready, charge }. ready is the select result in every case.
function selectAttackAndChargePlan(bot, target, role, policy = {}) {
    return NativeSelector.selectTurn(bot, target, role, policy,
        { wantReady: true, wantCharge: true }, PRICE_HELPERS);
}

function selectChargePlan(bot, role, policy = {}, target = null) {
    return NativeSelector.selectTurn(bot, target, role, policy,
        { wantReady: false, wantCharge: true }, PRICE_HELPERS);
}

function selectChargeSkill(bot, role, policy = {}, target = null) {
    return selectChargePlan(bot, role, policy, target)?.skill || null;
}

module.exports = {
    OFFENSIVE_TYPES,
    MAGE_MELEE_FINISH_MAX_HITS,
    evaluate,
    select,
    selectChargeSkill,
    selectChargePlan,
    selectAttackAndChargePlan,
    policyAdjustment,
    priceContext,
    manaPrice,
    restShare,
    restMsPerMp,
    seatedHpPerMs,
    seatedMpPerMs,
    statOf,
    skillHitMs,
    basicAttackDamageEstimate,
    mageMeleeFinishOpportunity
};
