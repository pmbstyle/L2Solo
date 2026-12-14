const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botRolesTables', 'botRolesRoleClassId', 'botRolesKitClassId', 'botRolesIsSpoiler', 'botRolesIsCrafterClass',
    'botRolesInferRole', 'botRolesTableRoleFor', 'botRolesCombatRoleFor', 'botRolesIsRole', 'botRolesUsesCasterWeaponCombat',
    'botRolesIsSummoner', 'botRolesIsNecromancer', 'botRolesIsHealingBuffer', 'botRolesIsPartyMusicFighter',
    'botRolesIsPartyCasterSupport', 'botRolesShouldRestForMana', 'botRolesNeedsPartyManaRecovery',
    'botRolesIsRangedRole', 'botRolesIsRangedActor', 'botRolesHasMeleeWeapon', 'botRolesPartyRoleStance'
]);
const ClassProgression = invoke('GameServer/ClassProgression');
const DataCache = invoke('GameServer/DataCache');
const addon = loadNative();
const tables = addon.botRolesTables();
const ROLE_CLASSES = tables.roleClasses;
const SUMMONER_CLASSES = new Set(tables.summonerClasses);
const NECROMANCER_CLASSES = new Set(tables.necromancerClasses);
const STATIC_INFER_ROLES = tables.staticInferRoles;
const STATIC_STRICT_ROLES = tables.staticStrictRoles;
const SPLIT_KIT_MASK = new Uint8Array(120);
const DWARF_MASK = new Uint8Array(120);
const DYNAMIC_INFER_MASK = new Uint8Array(120);
for (const c of tables.splitKitClasses) { SPLIT_KIT_MASK[c] = 1; DYNAMIC_INFER_MASK[c] = 1; }
for (const c of tables.dwarfClasses) { DWARF_MASK[c] = 1; DYNAMIC_INFER_MASK[c] = 1; }

function classIdOf(value) {
    if (typeof value === 'number' || typeof value === 'string') return value;
    if (value && typeof value.fetchClassId === 'function') return value.fetchClassId();
    if (value?.classId !== null && value?.classId !== undefined) return Number(value.classId);
    if (value?.stats?.classId !== null && value?.stats?.classId !== undefined) return Number(value.stats.classId);
    if (value?.stats?.classProgressionClassId !== null && value?.stats?.classProgressionClassId !== undefined) {
        return Number(value.stats.classProgressionClassId);
    }
    return null;
}

function normClassId(value) {
    const raw = classIdOf(value);
    if (raw === null || raw === undefined || raw === '') return null;
    const n = Number(raw);
    return Number.isInteger(n) && n >= 0 ? n : null;
}

function levelOf(value) {
    if (!value || typeof value !== 'object') return null;
    const lv = Number(typeof value.fetchLevel === 'function' ? value.fetchLevel() : value.level ?? value.stats?.level);
    return Number.isFinite(lv) && lv > 0 ? lv : null;
}

function botCharacterIdOf(value) {
    if (!value || typeof value !== 'object') return null;
    const actor = typeof value.fetchId === 'function';
    if (actor ? value.session?.botSession !== true : value.accountName && !String(value.accountName).startsWith('bot_')) return null;
    const id = Number(actor ? value.fetchId() : value.characterId);
    return Number.isInteger(id) && id > 0 ? id : null;
}

function className(value) {
    const classId = normClassId(value);
    return classId === null ? null : ClassProgression.firstClassRow(DataCache.classTemplates || [], classId)?.template?.class || null;
}

function inferRole(value) {
    const cid = normClassId(value);
    if (cid === null) return 'dps';
    if (cid < STATIC_INFER_ROLES.length && !DYNAMIC_INFER_MASK[cid]) return STATIC_INFER_ROLES[cid];
    return addon.botRolesInferRole(cid, levelOf(value), botCharacterIdOf(value));
}

function kitClassId(value) {
    const cid = normClassId(value);
    if (cid === null || cid >= SPLIT_KIT_MASK.length || !SPLIT_KIT_MASK[cid]) return null;
    return addon.botRolesKitClassId(cid, levelOf(value), botCharacterIdOf(value)) ?? null;
}

function isRole(value, role) {
    const cid = normClassId(value);
    if (cid === null || typeof role !== 'string' || !role) return false;
    if (cid < STATIC_STRICT_ROLES.length && !DWARF_MASK[cid]) return STATIC_STRICT_ROLES[cid] === role;
    return addon.botRolesIsRole(cid, levelOf(value), botCharacterIdOf(value), role);
}

const presentation = (value) => ({ classId: normClassId(value), className: className(value), role: inferRole(value) });

function tableRoleFor(state = {}) {
    const explicitRole = state.party?.role || state.stats?.role || null;
    const fallback = Number(state.stats?.classId || state.classId || 0);
    return addon.botRolesTableRoleFor(
        explicitRole ? String(explicitRole) : null,
        Number.isInteger(fallback) && fallback >= 0 ? fallback : null,
        normClassId(state.stats?.classId ?? state.classId ?? null),
        botCharacterIdOf({ characterId: state.characterId })
    );
}

function hasMeleeWeapon(actor) {
    const weapon = actor?.backpack?.fetchEquippedWeapon?.();
    return !weapon ? false : addon.botRolesHasMeleeWeapon(
        String(weapon.fetchKind?.() || ''), String(weapon.fetchName?.() || ''),
        Number(weapon.fetchPAtk?.()) || 0, Number(weapon.fetchMAtk?.()) || 0
    );
}

module.exports = {
    classIdOf, ROLE_CLASSES, SUMMONER_CLASSES, NECROMANCER_CLASSES, className, presentation, inferRole,
    tableRoleFor, hasMeleeWeapon, botCharacterId: botCharacterIdOf,
    roleClassId: (v) => addon.botRolesRoleClassId(normClassId(v)) ?? null,
    kitClassId,
    isSpoiler: (v) => addon.botRolesIsSpoiler(normClassId(v), levelOf(v), botCharacterIdOf(v)),
    isCrafterClass: (v) => addon.botRolesIsCrafterClass(normClassId(v)),
    combatRoleFor: (v) => addon.botRolesCombatRoleFor(normClassId(v), levelOf(v), botCharacterIdOf(v)),
    isRole,
    isHealer: (v) => isRole(v, 'healer'),
    usesCasterWeaponCombat: (v) => addon.botRolesUsesCasterWeaponCombat(normClassId(v), levelOf(v), botCharacterIdOf(v)),
    isTank: (v) => isRole(v, 'tank'),
    isSummoner: (v) => addon.botRolesIsSummoner(normClassId(v), levelOf(v), botCharacterIdOf(v)),
    isNecromancer: (v) => addon.botRolesIsNecromancer(normClassId(v)),
    canBuff: (v) => isRole(v, 'buffer'),
    isHealingBuffer: (v) => addon.botRolesIsHealingBuffer(normClassId(v)),
    isPartyMusicFighter: (v) => addon.botRolesIsPartyMusicFighter(normClassId(v)),
    isPartyCasterSupport: (v) => addon.botRolesIsPartyCasterSupport(normClassId(v), levelOf(v), botCharacterIdOf(v)),
    shouldRestForMana: (v) => addon.botRolesShouldRestForMana(normClassId(v), levelOf(v), botCharacterIdOf(v)),
    needsPartyManaRecovery: (v) => addon.botRolesNeedsPartyManaRecovery(normClassId(v), levelOf(v), botCharacterIdOf(v)),
    isRanged: (roleOrActor) => {
        const r = typeof roleOrActor === 'string' ? roleOrActor : inferRole(roleOrActor);
        return r === 'archer' || r === 'mage';
    },
    partyRoleStance: (role) => addon.botRolesPartyRoleStance(typeof role === 'string' ? role : '')
};
