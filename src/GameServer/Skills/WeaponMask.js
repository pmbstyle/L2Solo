const NativeAddon = require('../../NativeAddon');

const requireSkillsAddon = NativeAddon.createRequiredLoader([
    'skillsWeaponType',
    'skillsWeaponMask'
]);

const MASK_BY_KIND = Object.freeze({
    'Weapon.Sword': 4,
    'Weapon.Blunt': 8,
    'Weapon.Knife': 16,
    'Weapon.Bow': 32,
    'Weapon.Pole': 64,
    'Weapon.Fist': 256,
    'Weapon.Dual': 512,
    'Weapon.DualFist': 1024,
    'Weapon.GreatSword': 2048,
    'Weapon.BigBlunt': 16384
});

function weaponType(kind, slot) {
    if (kind == null) return kind;
    const slotNum = slot == null ? undefined : Number(slot);
    return requireSkillsAddon().skillsWeaponType(String(kind || ''), Number.isInteger(slotNum) ? slotNum : undefined);
}

function weaponMaskFor(actor) {
    const weapon = actor?.backpack?.fetchEquippedWeapon?.();
    const kind = String(actor?.backpack?.fetchTotalWeaponKind?.() || '');
    const slot = weapon?.fetchSlot?.();
    const slotNum = slot == null ? undefined : Number(slot);
    const hasShield = (actor?.backpack?.fetchEquippedArmors?.() || [])
        .some(item => item?.fetchKind?.() === 'Armor.Shield');
    return requireSkillsAddon().skillsWeaponMask(kind, Number.isInteger(slotNum) ? slotNum : undefined, hasShield);
}

module.exports = { weaponMaskFor, weaponType, MASK_BY_KIND };
