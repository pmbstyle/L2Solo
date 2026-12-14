// ARCH-NOTE: the clan worker's missing-money survival fallback reads
// an existing persona or null. Resolve the live database only at an actual
// SQL operation so that pure lookup keeps the worker dependency guard intact.
let database;
const persistenceDatabase = () => database ||= invoke('Database');
const { isMainThread } = require('node:worker_threads');

const Types = require('./BotPersonaTypes');
const TableChannel = require('../Population/ColdTableChannel');

const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botPersonaPrimaryDrives',
    'botPersonaTextCard',
    'botPersonaGenerate',
    'botPersonaFromTableRow',
    'botPersonaNormalize'
]);
const addon = loadNative();

const TABLE = 'bot_personas';
// 2: eleven types chosen by class and share, +-0.2 triangular spread,
// inclinations (migration 52 rewrote the v1 rows).
const VERSION = 2;
const TRAITS = Types.TRAITS;
const INCLINATIONS = Types.INCLINATIONS;
const TYPE_IDS = Types.TYPE_IDS;
const PRIMARY_DRIVES = Object.freeze(addon.botPersonaPrimaryDrives());
const COLUMNS = 'characterId, version, seed, primaryDrive, archetype, traitsJson, inclinationsJson, textCard, createdAt, updatedAt';

// The one persona source (BotPersona.of): every stored row, loaded at boot on
// the main thread (loadAll); in the cold worker filled from the 'personas'
// table of ColdTableChannel (useRowSource).
const cache = new Map();
// ARCH-NOTE: PERF: 1,733 native worker rows retained 2,254,480 B before
// this LRU and 182,344 B after (same traits/talents/voice); main is unchanged.
const WORKER_CACHE_LIMIT = 64;
// Stored personas per type, for the share of a new bot's type.
let typeCounts = {};
let rowSource = null;
const pending = new Map();
let initialized = false;
let initPromise = null;

const countsBuf = new Float64Array(TYPE_IDS.length);
const rowBuf = new Float64Array(10);

function now() { return Date.now(); }

function parseJson(value, fallback = {}) {
    if (!value) return fallback;
    try { return JSON.parse(value); } catch { return fallback; }
}

function text(value) { return typeof value === 'string' ? value.trim() : ''; }

function idOf(subject) {
    if (typeof subject === 'number' || typeof subject === 'string') return Number(subject) || 0;
    return Number(subject?.characterId || subject?.actor?.fetchId?.() || subject?.id || 0);
}

function seedFor(subject = {}) {
    const generated = subject?.stats?.generatedIndex;
    if (generated !== undefined && generated !== null && generated !== '') return String(generated);
    return String(idOf(subject) || '0');
}

function classIdOf(subject = {}) {
    const classId = subject.classId ?? subject.stats?.classId ?? subject.actor?.fetchClassId?.();
    return classId === undefined || classId === null ? null : Number(classId);
}

function buildTextCard(persona) {
    const t = persona.traits;
    return addon.botPersonaTextCard(
        String(persona.archetype),
        String(persona.primaryDrive),
        Number(t.sociability),
        Number(t.commitment),
        Number(t.caution),
        Number(t.assertiveness),
        Number(t.empathy),
        Number(t.resilience)
    );
}

function normalize(row) {
    const traits = parseJson(row?.traitsJson, {}) || {};
    for (let i = 0; i < 7; i++) {
        const value = Number(traits[TRAITS[i]]);
        if (!Number.isFinite(value)) return null;
        rowBuf[i] = value;
    }
    const inclinations = parseJson(row?.inclinationsJson, {}) || {};
    for (let i = 0; i < 3; i++) {
        const raw = inclinations[INCLINATIONS[i]];
        rowBuf[7 + i] = raw === null || raw === undefined ? NaN : (Number(raw) || 0);
    }
    return addon.botPersonaNormalize(
        Number(row?.characterId || 0),
        Number(row?.version),
        text(row?.seed),
        String(row?.primaryDrive ?? ''),
        text(row?.archetype),
        rowBuf,
        text(row?.textCard),
        Number(row?.createdAt || 0),
        Number(row?.updatedAt || 0)
    ) ?? null;
}

// The row the cold worker receives: [characterId, seed, drive, type, 7 traits, 3 inclinations].
function tableRow(persona) {
    return [persona.characterId, persona.seed, persona.primaryDrive, persona.archetype,
        ...TRAITS.map((trait) => persona.traits[trait]), ...INCLINATIONS.map((name) => persona.inclinations[name])];
}

function fromTableRow(row) {
    for (let i = 0; i < 10; i++) rowBuf[i] = Number(row[4 + i]);
    return addon.botPersonaFromTableRow(Number(row[0]), String(row[1]), String(row[2]), String(row[3]), rowBuf);
}

// A persona for a new bot: its type by its class and the deficit of each type
// against its share (counts: stored personas per type; total: the population
// the shares are of), then traits and inclinations rolled by its seed.
function generated(subject = {}, { counts = {}, total = 1, archetype: selectedType = null } = {}) {
    const characterId = idOf(subject);
    if (!characterId) return null;
    for (let i = 0; i < TYPE_IDS.length; i++) countsBuf[i] = Number(counts?.[TYPE_IDS[i]] || 0);
    return addon.botPersonaGenerate(
        characterId,
        Number(classIdOf(subject)),
        seedFor(subject),
        countsBuf,
        Number(total),
        selectedType == null ? undefined : String(selectedType)
    ) ?? null;
}

function remember(persona) {
    const known = cache.has(persona.characterId);
    cache.set(persona.characterId, persona);
    if (known) return;
    typeCounts[persona.archetype] = (typeCounts[persona.archetype] || 0) + 1;
    TableChannel.shared.changed('personas', tableRow(persona));
}

// Shares are of the configured population, or of the stored one once larger.
function populationTotal() {
    const configured = Number(invoke('GameServer/Bot/Population/PopulationConfig').maxPlayingPopulation) || 0;
    return Math.max(cache.size + 1, configured);
}

function save(persona) {
    return persistenceDatabase().execute([
        `INSERT INTO ${TABLE} (${COLUMNS}) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(characterId) DO NOTHING`,
        [persona.characterId, persona.version, persona.seed, persona.primaryDrive, persona.archetype,
            JSON.stringify(persona.traits), JSON.stringify(persona.inclinations), persona.textCard,
            persona.createdAt, persona.updatedAt]
    ]);
}

const BotPersona = {
    VERSION,
    TRAITS,
    INCLINATIONS,
    PRIMARY_DRIVES,
    TYPES: Types.TYPES,

    init() {
        if (initialized) return Promise.resolve(true);
        if (initPromise) return initPromise;
        initPromise = persistenceDatabase().execute(['SELECT 1', []], 'schema:bot-personas').then(() => {
            initialized = true;
            return true;
        }).catch((err) => {
            utils.infoWarn('BotPersona', 'persona table unavailable: %s', err.message);
            initPromise = null;
            return false;
        });
        return initPromise;
    },

    // Main thread, once at boot: every stored persona into the cache, the
    // counts per type, and the 'personas' table for the background workers.
    loadAll() {
        return persistenceDatabase().execute([`SELECT ${COLUMNS} FROM ${TABLE}`, []], 'bot-personas:load-all').then((rows) => {
            cache.clear();
            typeCounts = {};
            for (const row of rows || []) {
                const persona = normalize(row);
                if (persona) remember(persona);
            }
            TableChannel.shared.register('personas', {
                key: (row) => row[0],
                allRows: () => [...cache.values()].map(tableRow)
            });
            initialized = true;
            return cache.size;
        });
    },

    // Cold worker: where a persona missing from the cache comes from.
    useRowSource(source) {
        rowSource = source;
    },

    // The bot's stored persona: subject.persona, else the cache by character
    // id, else the row the worker received; null when the bot has none.
    // Never generated: a persona is chosen once, when the bot is created.
    of(subject) {
        if (subject?.persona && typeof subject.persona === 'object') return subject.persona;
        const id = idOf(subject);
        if (!id) return null;
        const cached = cache.get(id);
        if (cached) {
            if (!isMainThread) { cache.delete(id); cache.set(id, cached); }
            return cached;
        }
        const row = rowSource?.(id);
        if (!row) return null;
        const persona = fromTableRow(row);
        cache.set(id, persona);
        // Worker rows are authoritative; a discarded derived persona is
        // rebuilt from that same row, never rolled or queried from the DB.
        if (!isMainThread && cache.size > WORKER_CACHE_LIMIT) cache.delete(cache.keys().next().value);
        return persona;
    },

    // A persona for a subject without a stored row (tests and tools; a new
    // bot's row is made by ensure). options: { counts, total }.
    generate: generated,
    tableRow,
    fromTableRow,
    textCardFor: buildTextCard,

    typeCounts() { return { ...typeCounts }; },

    snapshot(characterId) { return cache.get(Number(characterId || 0)) || null; },

    size() { return cache.size; },

    forget(characterId) {
        // Main's boot cache also supplies population shares and table rows.
        return !isMainThread && cache.delete(Number(characterId || 0));
    },

    load(characterId) {
        const id = Number(characterId || 0);
        if (!id) return Promise.resolve(null);
        const cached = cache.get(id);
        if (cached) return Promise.resolve(cached);
        return this.init().then((ready) => {
            if (!ready) return null;
            return persistenceDatabase().execute([`SELECT ${COLUMNS} FROM ${TABLE} WHERE characterId = ? LIMIT 1`, [id]]).then((rows) => {
                const persona = normalize(rows?.[0]);
                if (persona) remember(persona);
                return persona;
            });
        }).catch((err) => {
            utils.infoWarn('BotPersona', 'failed to load persona for %d: %s', id, err.message);
            return null;
        });
    },

    // The stored persona, or a new bot's persona made and stored once.
    ensure(subject, { archetype = null } = {}) {
        const id = idOf(subject);
        if (!id) return Promise.resolve(null);
        const cached = cache.get(id);
        if (cached) return Promise.resolve(cached);
        if (pending.has(id)) return pending.get(id);
        const work = this.load(id).then((existing) => {
            if (existing) return existing;
            const timestamp = now();
            const persona = { ...generated(subject, { counts: typeCounts, total: populationTotal(), archetype }), createdAt: timestamp, updatedAt: timestamp };
            return save(persona).then(() => {
                remember(persona);
                return persona;
            });
        }).catch((err) => {
            utils.infoWarn('BotPersona', 'failed to persist persona for %d: %s', id, err.message);
            return null;
        }).finally(() => pending.delete(id));
        pending.set(id, work);
        return work;
    },

    // Generated cold bots are the only population currently eligible here.
    // Static merchant/craft services have different account prefixes and do
    // not receive a simulated player persona.
    backfillGenerated(limit = 100) {
        const safeLimit = Math.max(1, Math.min(500, Number(limit) || 100));
        return this.init().then((ready) => {
            if (!ready) return { created: 0, exhausted: false };
            return persistenceDatabase().execute([
                `SELECT states.characterId, states.statsJson
                FROM bot_life_state states
                LEFT JOIN ${TABLE} personas ON personas.characterId = states.characterId
                WHERE personas.characterId IS NULL
                AND states.accountName LIKE 'bot_pop_%'
                AND json_extract(COALESCE(states.statsJson, '{}'), '$.generatedCold') = 1
                LIMIT ${safeLimit}`,
                []
            ]).then((rows) => {
                const candidates = rows || [];
                return candidates.reduce((chain, row) => chain.then((result) => (
                    this.ensure({ characterId: row.characterId, stats: parseJson(row.statsJson, {}) || {} })
                        .then((persona) => ({
                            created: result.created + (persona ? 1 : 0),
                            failed: result.failed + (persona ? 0 : 1)
                        }))
                )), Promise.resolve({ created: 0, failed: 0 })).then((result) => ({
                    created: result.created,
                    // Do not confuse a failed save with the end of the
                    // migration; transient database errors need another pass.
                    exhausted: candidates.length < safeLimit && result.failed === 0
                }));
            });
        }).catch((err) => {
            utils.infoWarn('BotPersona', 'generated persona backfill failed: %s', err.message);
            return { created: 0, exhausted: false };
        });
    },

    reset() {
        cache.clear();
        pending.clear();
        typeCounts = {};
        rowSource = null;
        initialized = false;
        initPromise = null;
    }
};

module.exports = BotPersona;
