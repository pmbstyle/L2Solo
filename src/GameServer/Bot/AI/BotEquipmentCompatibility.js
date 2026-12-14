'use strict';

const NativeAddon = require('../../../NativeAddon');

const loadAddon = NativeAddon.createRequiredLoader([
    'botEquipCompatIsWeaponSlot',
    'botEquipCompatEquipmentSlotKey',
    'botEquipCompatEquipmentReplacementConflict',
    'botEquipCompatArmorKindFor',
    'botEquipCompatArmorStyleFor',
    'botEquipCompatAllowsTwoHandedWeapon',
    'botEquipCompatBaseClassId',
    'botEquipCompatInterimClassIdFor',
    'botEquipCompatIsCasterRole',
    'botEquipCompatIsInterimWeaponKind',
    'botEquipCompatIsStarterWeaponKind',
    'botEquipCompatPreferredWeaponKindsFor',
    'botEquipCompatProfileFor',
    'botEquipCompatUsesShield',
    'botEquipCompatWeaponHintFor',
    'botEquipCompatWeaponKindsFor'
]);

const classArg = (classId) => {
    if (classId === null || classId === undefined || classId === '') return null;
    const value = Number(classId);
    return Number.isInteger(value) && value >= 0 ? value : null;
};
const strArg = (value) => (typeof value === 'string' ? value : null);
const slotArg = (slot) => Number(slot || 0);

function profileFor(role, classId) {
    const out = loadAddon().botEquipCompatProfileFor(strArg(role), classArg(classId));
    return { ...out, baseClassId: out.baseClassId ?? null };
}

module.exports = {
    isWeaponSlot: (slot) => loadAddon().botEquipCompatIsWeaponSlot(slotArg(slot)),
    equipmentSlotKey: (slot) => loadAddon().botEquipCompatEquipmentSlotKey(slotArg(slot)),
    equipmentReplacementConflict: (slot, wornSlot) =>
        loadAddon().botEquipCompatEquipmentReplacementConflict(slotArg(slot), slotArg(wornSlot)),
    armorKindFor: (role, classId) => loadAddon().botEquipCompatArmorKindFor(strArg(role), classArg(classId)),
    armorStyleFor: (role, classId) => loadAddon().botEquipCompatArmorStyleFor(strArg(role), classArg(classId)),
    allowsTwoHandedWeapon: (kind, role, classId) =>
        loadAddon().botEquipCompatAllowsTwoHandedWeapon(strArg(kind), strArg(role), classArg(classId)),
    baseClassId: (classId) => loadAddon().botEquipCompatBaseClassId(classArg(classId)) ?? null,
    interimClassIdFor: (classId) => loadAddon().botEquipCompatInterimClassIdFor(classArg(classId)),
    isCasterRole: (role, classId) => loadAddon().botEquipCompatIsCasterRole(strArg(role), classArg(classId)),
    isInterimWeaponKind: (kind, classId) =>
        loadAddon().botEquipCompatIsInterimWeaponKind(strArg(kind), classArg(classId)),
    isStarterWeaponKind: (kind, classId) =>
        loadAddon().botEquipCompatIsStarterWeaponKind(strArg(kind), classArg(classId)),
    preferredWeaponKindsFor: (role, classId) =>
        loadAddon().botEquipCompatPreferredWeaponKindsFor(strArg(role), classArg(classId)),
    profileFor,
    usesShield: (role, classId) => loadAddon().botEquipCompatUsesShield(strArg(role), classArg(classId)),
    weaponHintFor: (role, classId) => loadAddon().botEquipCompatWeaponHintFor(strArg(role), classArg(classId)),
    weaponKindsFor: (role, classId) => loadAddon().botEquipCompatWeaponKindsFor(strArg(role), classArg(classId))
};
