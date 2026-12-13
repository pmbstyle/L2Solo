const BotEquipmentCompatibility = invoke('GameServer/Bot/AI/BotEquipmentCompatibility');

const CASTER_WEAPON_NAME = /\b(staff|wand|rod|spellbook|voodoo|scroll|arcana mace|branch of the mother tree|heavy doom (?:hammer|axe)|pa'agrian (?:hammer|axe))\b/i;

function isCasterRole(role, classId) {
    return BotEquipmentCompatibility.isCasterRole(role, classId);
}

function isFistClass(classId) {
    return [47, 48].includes(BotEquipmentCompatibility.baseClassId(classId));
}

function isCasterWeapon(kind, name = '', pAtk = 0, mAtk = 0) {
    if (kind === 'Weapon.Etc') return true;
    if (!['Weapon.Sword', 'Weapon.Blunt'].includes(kind)) return false;
    if (CASTER_WEAPON_NAME.test(String(name || ''))) return true;

    const physical = Math.max(0, Number(pAtk) || 0);
    const magical = Math.max(0, Number(mAtk) || 0);
    // Starter weapons have tiny, naturally close P.Atk/M.Atk values (for
    // example Broadsword 11/9).  Treating that ratio alone as a caster signal
    // makes a newly promoted Sword Singer or Bladedancer abandon a perfectly
    // ordinary melee weapon.  Real hybrid caster swords/blunts either lead in
    // M.Atk or start at the established D-grade combat-stat band (keeping the
    // 0.80 threshold prevents enchanted D-grade physical swords from crossing
    // over when enchant adds equal P.Atk and M.Atk).
    return magical > 0 && (
        magical >= physical ||
        (physical >= 40 && magical >= physical * 0.8)
    );
}

function scoreWeapon(pAtk, mAtk, role, classId) {
    const physical = Number(pAtk) || 0;
    const magical = Number(mAtk) || 0;
    return isCasterRole(role, classId)
        ? magical * 3 + physical
        : physical * 2 + magical;
}

function weaponKindsFor(role, classId) {
    return BotEquipmentCompatibility.weaponKindsFor(role, classId);
}

function isCompatibleWeapon(kind, role, classId) {
    return weaponKindsFor(role, classId).includes(kind);
}

function isSuitableWeapon(kind, name, pAtk, mAtk, role, classId) {
    if (!isCompatibleWeapon(kind, role, classId)) return false;
    // The class's retail starter weapon is usable as it is (a caster's gloves).
    if (BotEquipmentCompatibility.isStarterWeaponKind(kind, classId)) return true;
    if (isCasterRole(role, classId)) return isCasterWeapon(kind, name, pAtk, mAtk);
    return !isCasterWeapon(kind, name, pAtk, mAtk);
}

// A bot with no weapon worn and none its role uses owned wears the best weapon it
// does own rather than fight barehanded: a C4 player wears any weapon he has. Which
// one is our choice: the role's own weapon score, then the cheaper, then the lower id.
// A weapon its role uses replaces it once owned (the callers, hot BotEquipmentUpgrade
// and cold GearAcquisitionPlanner, offer this only when no role weapon is owned).
// rows: the owned weapons of a grade the level allows, { kind, pAtk, mAtk, price, id }
// plus the caller's own fields; a pet's weapon is never worn. Returns a row or null.
function stopgapWeapon(rows, role, classId) {
    let best = null, bestScore = 0;
    for (const row of rows) {
        // A priced weapon only: the free ones are quest weapons (Neti's Dagger, Old Knight's Sword).
        if (!String(row.kind || '').startsWith('Weapon.') || row.kind === 'Weapon.Pet' || !(Number(row.price) > 0)) continue;
        const score = scoreWeapon(row.pAtk, row.mAtk, role, classId);
        if (!best || score > bestScore || score === bestScore
            && (row.price < best.price || row.price === best.price && row.id < best.id)) {
            best = row;
            bestScore = score;
        }
    }
    return best;
}

module.exports = {
    isCasterRole,
    isCasterWeapon,
    isFistClass,
    isCompatibleWeapon,
    isSuitableWeapon,
    scoreWeapon,
    stopgapWeapon,
    weaponKindsFor
};
