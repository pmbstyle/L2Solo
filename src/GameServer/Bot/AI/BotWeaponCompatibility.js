const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botGearIsCasterRole', 'botGearIsCasterWeapon', 'botGearIsFistClass', 'botGearIsCompatibleWeapon',
    'botGearIsSuitableWeapon', 'botGearScoreWeapon', 'botGearStopgapWeapon', 'botGearWeaponKindsFor'
]);
const optClassId = (v) => (v === null || v === undefined || v === '' ? null : ((n) => (Number.isInteger(n) && n >= 0 ? n : null))(Number(v)));
const str = (v) => (typeof v === 'string' ? v : '');
const num = (v) => Number(v) || 0;

function stopgapWeapon(rows, role, classId) {
    if (!Array.isArray(rows) || !rows.length) return null;
    const idx = loadNative().botGearStopgapWeapon(
        rows.map((r) => ({ kind: String(r?.kind || ''), pAtk: num(r?.pAtk), mAtk: num(r?.mAtk), price: Number(r?.price), id: Number(r?.id) })),
        str(role), optClassId(classId)
    );
    return idx === null || idx === undefined ? null : rows[idx];
}

module.exports = {
    isCasterRole: (role, classId) => loadNative().botGearIsCasterRole(str(role), optClassId(classId)),
    isCasterWeapon: (kind, name = '', pAtk = 0, mAtk = 0) => loadNative().botGearIsCasterWeapon(str(kind), name == null ? '' : String(name), num(pAtk), num(mAtk)),
    isFistClass: (classId) => loadNative().botGearIsFistClass(optClassId(classId)),
    isCompatibleWeapon: (kind, role, classId) => loadNative().botGearIsCompatibleWeapon(str(kind), str(role), optClassId(classId)),
    isSuitableWeapon: (kind, name, pAtk, mAtk, role, classId) => loadNative().botGearIsSuitableWeapon(str(kind), name == null ? '' : String(name), num(pAtk), num(mAtk), str(role), optClassId(classId)),
    scoreWeapon: (pAtk, mAtk, role, classId) => loadNative().botGearScoreWeapon(num(pAtk), num(mAtk), str(role), optClassId(classId)),
    stopgapWeapon,
    weaponKindsFor: (role, classId) => loadNative().botGearWeaponKindsFor(str(role), optClassId(classId))
};
