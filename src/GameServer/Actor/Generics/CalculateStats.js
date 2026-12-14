const Formulas = invoke('GameServer/Formulas');
const BuffCatalog = invoke('GameServer/Effects/BuffCatalog');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const EffectStats = invoke('GameServer/Effects/EffectStats');
const C4GradePenalty = invoke('GameServer/Items/C4GradePenalty');
const C4WeightPenalty = invoke('GameServer/Items/C4WeightPenalty');
const C4EquipmentItemSkills = invoke('GameServer/Items/C4EquipmentItemSkills');
const C4RulesNative = require('../../C4RulesNative');
const LEGACY_BUFFS = ['might', 'shield', 'haste', 'windwalk'];

function setCollectiveTotalHp(actor) {
    const con = EffectStats.baseStat(actor, 'CON');
    const base = (Formulas.calcHp(actor.fetchLevel(), actor.fetchClassId(), con) * EffectStats.multiplier(actor, 'maxHpMul')) + EffectStats.add(actor, 'maxHpAdd');
    actor.setMaxHp(base);
    actor.setHp(Math.min(actor.fetchHp(), actor.fetchMaxHp()));
}

function setCollectiveTotalMp(actor) {
    const men = EffectStats.baseStat(actor, 'MEN');
    const base  = Formulas.calcMp(actor.fetchLevel(), actor.fetchClassId(), men);
    const bonus = actor.backpack.fetchTotalArmorBonusMp();
    actor.setMaxMp(((base + bonus) * EffectStats.multiplier(actor, 'maxMpMul')) + EffectStats.add(actor, 'maxMpAdd'));
    actor.setMp(Math.min(actor.fetchMp(), actor.fetchMaxMp()));
}

function setCollectiveTotalCp(actor) {
    if (typeof actor.setMaxCp !== 'function' || typeof actor.setCp !== 'function') return;

    const previousMaxCp = Number(actor.fetchMaxCp?.()) || 0;
    const con = EffectStats.baseStat(actor, 'CON');
    const base = Formulas.calcCp(actor.fetchLevel(), actor.fetchClassId(), con);
    actor.setMaxCp((base * EffectStats.multiplier(actor, 'maxCpMul')) + EffectStats.add(actor, 'maxCpAdd'));

    if (previousMaxCp <= 0) {
        actor.setCp(actor.fetchMaxCp());
    } else {
        actor.setCp(Math.min(actor.fetchCp(), actor.fetchMaxCp()));
    }
}

function setCollectiveTotalLoad(actor) {
    const con = EffectStats.baseStat(actor, 'CON');
    const base = Formulas.calcMaxLoad(con) * EffectStats.multiplier(actor, 'maxLoadMul');
    actor.setMaxLoad(base + EffectStats.add(actor, 'maxLoad'));
    actor.setLoad(actor.backpack.fetchTotalLoad());
}

function setCollectiveTotalPAtk(actor) {
    const pAtk = actor.backpack.fetchTotalWeaponPAtk() ?? actor.fetchPAtk();
    const str = EffectStats.baseStat(actor, 'STR');
    let base = Formulas.calcPAtk(actor.fetchLevel(), str, pAtk);
    base = Math.round(base * legacyBuffMultiplier(actor, 'might', 'pAtkMul'));
    base = Math.round(base * EffectStats.multiplier(actor, 'pAtkMul'));
    base += EffectStats.add(actor, 'pAtkAdd');
    actor.setCollectivePAtk(base);
}

function setCollectiveTotalMAtk(actor) {
    const mAtk = actor.backpack.fetchTotalWeaponMAtk() ?? actor.fetchMAtk();
    const int = EffectStats.baseStat(actor, 'INT');
    let base = Formulas.calcMAtk(actor.fetchLevel(), int, mAtk);
    base = Math.round(base * EffectStats.multiplier(actor, 'mAtkMul'));
    base += EffectStats.add(actor, 'mAtkAdd');
    actor.setCollectiveMAtk(base);
}

function setCollectiveTotalPDef(actor) {
    const pDef = actor.backpack.fetchTotalArmorPDef(actor.isSpellcaster()) ?? actor.fetchPDef();
    let base = Formulas.calcPDef(actor.fetchLevel(), pDef);
    base = Math.round(base * legacyBuffMultiplier(actor, 'shield', 'pDefMul'));
    base = Math.round(base * EffectStats.multiplier(actor, 'pDefMul'));
    base += EffectStats.add(actor, 'pDefAdd');
    actor.setCollectivePDef(base);
}

function setCollectiveTotalMDef(actor) {
    const mDef = actor.backpack.fetchTotalArmorMDef() ?? actor.fetchMDef();
    const men = EffectStats.baseStat(actor, 'MEN');
    let base = Formulas.calcMDef(actor.fetchLevel(), men, mDef);
    base = Math.round(base * EffectStats.multiplier(actor, 'mDefMul'));
    base += EffectStats.add(actor, 'mDefAdd');
    actor.setCollectiveMDef(base);
}

function setCollectiveTotalAccur(actor) {
    const accur = actor.backpack.fetchTotalWeaponAccur() ?? actor.fetchAccur();
    const dex = EffectStats.baseStat(actor, 'DEX');
    const base  = Formulas.calcAccur(actor.fetchLevel(), dex, accur) + EffectStats.add(actor, 'pAccuracyCombatAdd');
    actor.setCollectiveAccur(base);
}

function setCollectiveTotalEvasion(actor) {
    const evasion = actor.backpack.fetchTotalArmorEvasion() ?? actor.fetchEvasion();
    const dex = EffectStats.baseStat(actor, 'DEX');
    let base = Formulas.calcEvasion(actor.fetchLevel(), dex, evasion) + EffectStats.add(actor, 'pEvasionRateAdd');
    base = Math.round(base * EffectStats.multiplier(actor, 'pEvasionMul'));
    actor.setCollectiveEvasion(base);
}

function setCollectiveTotalCritical(actor) {
    const critical = actor.backpack.fetchTotalWeaponCritical() ?? actor.fetchCritical();
    const dex = EffectStats.baseStat(actor, 'DEX');
    const base    = (Formulas.calcCritical(dex, critical) * EffectStats.multiplier(actor, 'pCritRateMul')) + EffectStats.add(actor, 'pCritRateAdd');
    actor.setCollectiveCritical(Number.isFinite(base) ? C4RulesNative.clampCritRate(base) : base);
}

function setCollectiveTotalAtkSpd(actor) {
    const atkSpd = actor.backpack.fetchTotalWeaponAtkSpd() ?? actor.fetchAtkSpd();
    const dex = EffectStats.baseStat(actor, 'DEX');
    let base   = Formulas.calcAtkSpd(dex, atkSpd);
    base = Math.round(base * legacyBuffMultiplier(actor, 'haste', 'pAtkSpdMul'));
    base = Math.round(base * EffectStats.multiplier(actor, 'pAtkSpdMul'));
    actor.setCollectiveAtkSpd(Number.isFinite(base) ? C4RulesNative.clampPatkSpd(base) : base);
}

function setCollectiveTotalCastSpd(actor) {
    const wit = EffectStats.baseStat(actor, 'WIT');
    // Kept for the magic critical rate, so a cast does not recompute WIT.
    actor.setCollectiveWit?.(wit);
    let base = Formulas.calcCastSpd(wit);
    base = Math.round(base * EffectStats.multiplier(actor, 'castSpdMul'));
    actor.setCollectiveCastSpd(Number.isFinite(base) ? C4RulesNative.clampCastSpd(base) : base);
}

// Lisvus CharStat.getMoveSpeed applies RUN_SPEED to the active template
// speed, including walking. Keep both modes ready before they are selected.
function movementSpeed(actor, templateSpeed) {
    const dex = EffectStats.baseStat(actor, 'DEX');
    let base = Formulas.calcSpeed(dex, templateSpeed);
    base += legacyBuffAdd(actor, 'windwalk', 'runSpdAdd');
    base += EffectStats.add(actor, 'runSpdAdd');
    const effectMultiplier = EffectStats.multiplier(actor, 'runSpdMul');
    if (effectMultiplier !== 1) {
        base = Math.round(base * effectMultiplier);
    }
    return Number.isFinite(base) ? C4RulesNative.clampRunSpd(base) : base;
}

function setCollectiveTotalWalkSpd(actor) {
    actor.setCollectiveWalkSpd(movementSpeed(actor, actor.fetchWalkSpd()));
}

function setCollectiveTotalRunSpd(actor) {
    actor.setCollectiveRunSpd(movementSpeed(actor, actor.fetchRunSpd()));
}

function hasStructuredBuffStat(actor, typeOrKey, stat) {
    const buff = BuffCatalog.byTypeOrKey(typeOrKey);
    if (!buff) return false;
    return EffectStore.list(actor).some((effect) => (
        effect.key === buff.key && Number.isFinite(Number(effect.stats?.[stat]))
    ));
}

function legacyBuffMultiplier(actor, typeOrKey, stat, fallback = 1) {
    if (hasStructuredBuffStat(actor, typeOrKey, stat)) return fallback;
    return BuffCatalog.statMultiplier(actor, typeOrKey, stat, fallback);
}

function legacyBuffAdd(actor, typeOrKey, stat, fallback = 0) {
    if (hasStructuredBuffStat(actor, typeOrKey, stat)) return fallback;
    return BuffCatalog.statAdd(actor, typeOrKey, stat, fallback);
}

// Everything a rebuild reads that can change on a live actor, as one string:
// level, class, expertise, the legacy buff markers, the worn items (and
// which of their skills' conditions hold), the effects, the passive skills
// and their conditions (EffectStats.inputKey). Base stats and item templates
// never change on a live actor; hennas are rebuilt by their only writer
// (HennaService); the carried load is rewritten by refresh.
function inputKey(actor) {
    const items = actor.backpack?.fetchItems?.() || [];
    let key = `${actor.fetchLevel?.()}:${actor.fetchClassId?.()}:${C4GradePenalty.expertiseIndex(actor)}:`;
    for (const buff of LEGACY_BUFFS) key += BuffCatalog.isActive(actor, buff) ? '+' : '-';
    key += '|';
    for (const item of items) {
        if (item?.fetchEquipped?.()) key += `${item.fetchId?.()}:${item.fetchSelfId?.()}:${item.fetchEnchantLevel?.()}:${item.fetchSlot?.()},`;
    }
    return `${key}|${C4EquipmentItemSkills.conditionKey(actor, items)}|${EffectStats.inputKey(actor)}`;
}

function calculateStats(session, actor) {
    C4GradePenalty.sync(actor);
    actor.backpack?.syncEquipmentItemSkills?.(actor);
    setCollectiveTotalLoad    (actor);
    C4WeightPenalty.sync(actor);
    const inputs = inputKey(actor);
    setCollectiveTotalHp      (actor);
    setCollectiveTotalMp      (actor);
    setCollectiveTotalCp      (actor);
    setCollectiveTotalPAtk    (actor);
    setCollectiveTotalMAtk    (actor);
    setCollectiveTotalPDef    (actor);
    setCollectiveTotalMDef    (actor);
    setCollectiveTotalAccur   (actor);
    setCollectiveTotalEvasion (actor);
    setCollectiveTotalCritical(actor);
    setCollectiveTotalAtkSpd  (actor);
    setCollectiveTotalCastSpd (actor);
    setCollectiveTotalWalkSpd (actor);
    setCollectiveTotalRunSpd  (actor);
    // Kept only when no input moved while the stats were built (a new max HP
    // can flip an HP condition): then a rebuild on this key gives these stats.
    // null (unlike undefined before the first build) remembers a baseline existed.
    actor.statsInputKey = inputKey(actor) === inputs ? inputs : null;
}

// A vitals update (a regen tick, a received hit, a DoT tick) rebuilds the
// stats only when an input changed since the last rebuild, an HP condition
// crossing included. Otherwise it writes only what the rebuild would still
// change: HP, MP and CP clamped to their maxima, and the carried load.
// Returns true when stats were rebuilt; false on the fast clamp-only path.
calculateStats.refresh = (session, actor) => {
    const inputs = actor.statsInputKey;
    if (typeof inputs !== 'string' || !(Number(actor.fetchMaxCp?.()) > 0) || inputKey(actor) !== inputs) {
        calculateStats(session, actor);
        return true;
    }
    actor.setHp(Math.min(actor.fetchHp(), actor.fetchMaxHp()));
    actor.setMp(Math.min(actor.fetchMp(), actor.fetchMaxMp()));
    actor.setCp(Math.min(actor.fetchCp(), actor.fetchMaxCp()));
    actor.setLoad(actor.backpack.fetchTotalLoad());
    if (C4WeightPenalty.penalty(actor) !== (Number(actor.fetchWeightPenalty?.()) || 0)) {
        calculateStats(session, actor);
        return true;
    }
    return false;
};

calculateStats.refreshConditionalCombatStats = (actor) => {
    setCollectiveTotalEvasion(actor);
    setCollectiveTotalCritical(actor);
    setCollectiveTotalAtkSpd(actor);
};
module.exports = calculateStats;
