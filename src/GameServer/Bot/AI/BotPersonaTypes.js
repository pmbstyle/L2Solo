'use strict';

// Thin worker-safe facade over the Rust (`l2-bot-travel-core::persona_pk`) persona type catalog and rolls.
const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botPersonaTypesCatalog',
    'botPersonaHash',
    'botPersonaRandom',
    'botPersonaFamiliesOf',
    'botPersonaIsDwarf',
    'botPersonaInCircle',
    'botPersonaCandidates',
    'botPersonaChooseType',
    'botPersonaRollTraits',
    'botPersonaRollInclinations',
    'botPersonaTalents',
    'botPersonaUnderstanding'
]);
const addon = loadNative();
const catalog = addon.botPersonaTypesCatalog();

const TRAITS = Object.freeze(catalog.traits);
const INCLINATIONS = Object.freeze(catalog.inclinations);
const TYPE_IDS = Object.freeze(catalog.typeIds);
const TYPES = Object.freeze(Object.fromEntries(catalog.types.map((t) => [t.id, Object.freeze({
    drive: t.drive,
    share: t.share,
    circle: Object.freeze(t.circle),
    traits: Object.freeze(t.traits),
    inclinations: Object.freeze(t.inclinations)
})])));
const CLASS_FAMILIES = Object.freeze(
    Object.fromEntries(catalog.classFamilies.map((entry) => [entry.classId, Object.freeze(entry.families)]))
);
const countsBuf = new Float64Array(TYPE_IDS.length);

const hash = (seed, salt = '') => addon.botPersonaHash(String(seed), String(salt));
const random = (seed, salt = '') => addon.botPersonaRandom(String(seed), String(salt));
const familiesOf = (classId) => addon.botPersonaFamiliesOf(Number(classId));
const isDwarf = (classId) => addon.botPersonaIsDwarf(Number(classId));
const inCircle = (typeId, classId) => addon.botPersonaInCircle(String(typeId), Number(classId));
const candidates = (classId, drive = null) => addon.botPersonaCandidates(
    Number(classId),
    drive == null ? undefined : String(drive)
);

function chooseType(classId, seed, counts = {}, total = 1, { drive = null, salt = 'type' } = {}) {
    for (let i = 0; i < TYPE_IDS.length; i++) countsBuf[i] = Number(counts?.[TYPE_IDS[i]] || 0);
    return addon.botPersonaChooseType(
        Number(classId),
        String(seed),
        countsBuf,
        Number(total),
        drive == null ? undefined : String(drive),
        String(salt)
    );
}

const rollTraits = (typeId, seed, salt = '') => addon.botPersonaRollTraits(String(typeId), String(seed), String(salt));
const rollInclinations = (typeId, seed, salt = '') => addon.botPersonaRollInclinations(String(typeId), String(seed), String(salt));

function talents(traits) {
    return addon.botPersonaTalents(
        Number(traits.assertiveness),
        Number(traits.ambition),
        Number(traits.caution),
        Number(traits.resilience),
        Number(traits.empathy),
        Number(traits.sociability)
    );
}

function understanding(drive, traits, inclinations, characterId) {
    return addon.botPersonaUnderstanding(
        String(drive ?? ''),
        Number(traits?.caution || 0),
        Number(inclinations?.speculation || 0),
        Number(characterId) || 0
    );
}

module.exports = {
    TRAITS,
    INCLINATIONS,
    TYPES,
    TYPE_IDS,
    CLASS_FAMILIES,
    hash,
    random,
    familiesOf,
    isDwarf,
    inCircle,
    candidates,
    chooseType,
    rollTraits,
    rollInclinations,
    talents,
    understanding
};
