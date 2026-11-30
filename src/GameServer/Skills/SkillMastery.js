const EffectStats = invoke('GameServer/Effects/EffectStats');
const Formulas = invoke('GameServer/Formulas');

// Lisvus Formulas.calcSkillMastery / L2Character.doCast. Focus Skill
// Mastery multiplies the learned passive's chance; it is not a flat bonus.
function succeeds(actor, skill, rng = Math.random) {
    const semantic = skill.fetchSemantic?.() || {};
    if (semantic.isPotion || semantic.operateType === 'toggle'
        || skill.fetchPassive?.() || semantic.skillType === 'fishing') return false;
    const base = EffectStats.add(actor, 'skillMastery');
    if (base <= 0) return false;
    const stat = actor.isSpellcaster?.() ? 'INT' : 'STR';
    const chance = base * EffectStats.multiplier(actor, 'skillMasteryMul')
        * Formulas.calcBaseMod[stat](EffectStats.baseStat(actor, stat));
    return Math.floor(rng() * 100) < chance;
}

module.exports = { succeeds };
