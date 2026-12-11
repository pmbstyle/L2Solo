'use strict';

// Per-connection, transaction-safe cache of the persisted JSON columns on
// bot_life_state (statsJson, mindJson, inventorySummary). Allows whole-row
// writers (writeColdCommitUnsafe and saveBotLifeState) to omit unchanged JSON
// columns from UPDATE SET, skipping JSON binding, SQLite json_patch /
// json_remove work, generated-column recomputation, and stats triggers.
//
// Invalidation guarantees:
// 1. SQLite TEMP TRIGGERs on main.bot_life_state and main.character_hennas
//    automatically invalidate the exact affected column(s) or row on EVERY
//    statement executed on this connection (all 45+ Database.js updates,
//    raw Database.execute, ON DELETE CASCADE from characters, henna changes).
// 2. Writes inside performTransaction() stage updates in txPending and promote
//    them into rows ONLY after COMMIT succeeds; ROLLBACK discards txPending
//    and evicts touched ids from rows.
// 3. Untracked manual transactions (connection.isTransaction without
//    beginTransaction) bypass cache reads and evict on write/invalidation.
// 4. PRAGMA data_version clears the cache if any external connection commits
//    a write to the same SQLite database file.
// 5. Keyed by WeakMap<connection, state> so closed connections GC cleanly.

const BIT_STATS = 1;
const BIT_MIND = 2;
const BIT_INVENTORY = 4;
const BIT_DELETE = 8;
const BIT_HENNA = 16;
const BIT_INSERT = 32;
const MAX_ENTRIES = 8192;

const states = new WeakMap();

function readDataVersion(state) {
    try {
        return Number(state.dataVersionStmt.get()?.data_version || 0);
    } catch {
        return -1;
    }
}

function syncDataVersion(state) {
    const version = readDataVersion(state);
    if (version <= 0 || version !== state.dataVersion) {
        state.dataVersion = version;
        state.rows.clear();
        if (state.txPending) state.txPending.clear();
    }
}

function setBounded(map, id, entry) {
    if (!map.has(id) && map.size >= MAX_ENTRIES) {
        const oldest = map.keys().next().value;
        map.delete(oldest);
    }
    map.set(id, entry);
}

function emptyEntry() {
    return {
        exists: true,
        statsJson: null,
        coldStatsInput: null,
        saveStatsInput: null,
        mindJson: null,
        inventorySummary: null,
        hennaSynced: false
    };
}

function applyMask(entry, mask) {
    if (!entry || (mask & (BIT_DELETE | BIT_INSERT))) return null;
    const next = { ...entry };
    if (mask & BIT_STATS) {
        next.statsJson = null;
        next.coldStatsInput = null;
        next.saveStatsInput = null;
        next.hennaSynced = false;
    }
    if (mask & BIT_MIND) next.mindJson = null;
    if (mask & BIT_INVENTORY) next.inventorySummary = null;
    if (mask & BIT_HENNA) next.hennaSynced = false;
    if (next.statsJson === null && next.coldStatsInput === null
        && next.saveStatsInput === null && next.mindJson === null && next.inventorySummary === null) {
        return null;
    }
    return next;
}

function onTrigger(connection, state, rawId, rawMask) {
    const id = Number(rawId);
    const mask = Number(rawMask);
    if (mask & BIT_INSERT) state.insertCount += 1;
    if (!Number.isSafeInteger(id) || id <= 0) return;
    if (state.txActive) {
        const current = state.txPending.has(id) ? state.txPending.get(id) : (state.rows.get(id) || null);
        state.txPending.set(id, applyMask(current, mask));
        return;
    }
    if (connection.isTransaction) {
        state.rows.delete(id);
        return;
    }
    const current = state.rows.get(id);
    if (!current) return;
    const next = applyMask(current, mask);
    if (next) state.rows.set(id, next);
    else state.rows.delete(id);
}

function attach(connection) {
    if (!connection) return;
    const tables = new Set(connection.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .all().map((row) => row.name));
    if (!tables.has('bot_life_state')) return;
    const state = {
        rows: new Map(),
        txActive: false,
        txPending: null,
        dataVersionStmt: connection.prepare('PRAGMA data_version'),
        dataVersion: 0,
        insertCount: 0
    };
    state.dataVersion = readDataVersion(state);
    connection.function('bot_life_json_invalidate', (characterId, mask) => {
        onTrigger(connection, state, characterId, mask);
        return null;
    });
    connection.exec(`
        CREATE TEMP TRIGGER IF NOT EXISTS bot_life_json_ins AFTER INSERT ON main.bot_life_state
        BEGIN SELECT bot_life_json_invalidate(NEW.characterId, ${BIT_INSERT}); END;
        CREATE TEMP TRIGGER IF NOT EXISTS bot_life_json_del AFTER DELETE ON main.bot_life_state
        BEGIN SELECT bot_life_json_invalidate(OLD.characterId, ${BIT_DELETE}); END;
        CREATE TEMP TRIGGER IF NOT EXISTS bot_life_json_upd_id AFTER UPDATE OF characterId ON main.bot_life_state
        WHEN OLD.characterId IS NOT NEW.characterId
        BEGIN
            SELECT bot_life_json_invalidate(OLD.characterId, ${BIT_DELETE});
            SELECT bot_life_json_invalidate(NEW.characterId, ${BIT_INSERT});
        END;
        CREATE TEMP TRIGGER IF NOT EXISTS bot_life_json_upd_stats AFTER UPDATE OF statsJson ON main.bot_life_state
        BEGIN SELECT bot_life_json_invalidate(NEW.characterId, ${BIT_STATS}); END;
        CREATE TEMP TRIGGER IF NOT EXISTS bot_life_json_upd_mind AFTER UPDATE OF mindJson ON main.bot_life_state
        BEGIN SELECT bot_life_json_invalidate(NEW.characterId, ${BIT_MIND}); END;
        CREATE TEMP TRIGGER IF NOT EXISTS bot_life_json_upd_inv AFTER UPDATE OF inventorySummary ON main.bot_life_state
        BEGIN SELECT bot_life_json_invalidate(NEW.characterId, ${BIT_INVENTORY}); END;
    `);
    if (tables.has('character_hennas')) {
        connection.exec(`
            CREATE TEMP TRIGGER IF NOT EXISTS bot_life_json_henna_ins AFTER INSERT ON main.character_hennas
            BEGIN SELECT bot_life_json_invalidate(NEW.characterId, ${BIT_HENNA}); END;
            CREATE TEMP TRIGGER IF NOT EXISTS bot_life_json_henna_upd AFTER UPDATE ON main.character_hennas
            BEGIN
                SELECT bot_life_json_invalidate(OLD.characterId, ${BIT_HENNA});
                SELECT bot_life_json_invalidate(NEW.characterId, ${BIT_HENNA});
            END;
            CREATE TEMP TRIGGER IF NOT EXISTS bot_life_json_henna_del AFTER DELETE ON main.character_hennas
            BEGIN SELECT bot_life_json_invalidate(OLD.characterId, ${BIT_HENNA}); END;
        `);
    }
    states.set(connection, state);
}

function beginTransaction(connection) {
    const state = states.get(connection);
    if (!state) return;
    syncDataVersion(state);
    state.txActive = true;
    state.txPending = new Map();
}

function commitTransaction(connection) {
    const state = states.get(connection);
    if (!state || !state.txActive) return;
    for (const [id, entry] of state.txPending) {
        if (entry === null) state.rows.delete(id);
        else setBounded(state.rows, id, entry);
    }
    state.txPending = null;
    state.txActive = false;
}

function rollbackTransaction(connection) {
    const state = states.get(connection);
    if (!state || !state.txActive) return;
    for (const id of state.txPending.keys()) state.rows.delete(id);
    state.txPending = null;
    state.txActive = false;
}

function clear(connection) {
    const state = states.get(connection);
    if (!state) return;
    state.rows.clear();
    if (state.txPending) state.txPending.clear();
    state.txActive = false;
    state.txPending = null;
}

function invalidate(connection, characterId) {
    const state = states.get(connection);
    if (!state) return;
    const id = Number(characterId);
    if (!Number.isSafeInteger(id) || id <= 0) return;
    if (state.txActive) state.txPending.set(id, null);
    else state.rows.delete(id);
}

function get(connection, characterId) {
    const state = states.get(connection);
    if (!state) return null;
    const id = Number(characterId);
    if (!Number.isSafeInteger(id) || id <= 0) return null;
    if (!state.txActive) {
        if (connection.isTransaction) return null;
        syncDataVersion(state);
        return state.rows.get(id) || null;
    }
    if (state.txPending.has(id)) return state.txPending.get(id);
    return state.rows.get(id) || null;
}

function recordColdCommit(connection, characterId, patch = {}) {
    const state = states.get(connection);
    if (!state) return;
    const id = Number(characterId);
    if (!Number.isSafeInteger(id) || id <= 0) return;
    if (!state.txActive && connection.isTransaction) {
        state.rows.delete(id);
        return;
    }
    const base = state.txActive
        ? (state.txPending.has(id) ? state.txPending.get(id) : state.rows.get(id))
        : state.rows.get(id);
    const next = base ? { ...base, exists: true } : emptyEntry();
    if (typeof patch.inventorySummary === 'string') next.inventorySummary = patch.inventorySummary;
    if (typeof patch.mindJson === 'string') next.mindJson = patch.mindJson;
    if (typeof patch.coldStatsInput === 'string') {
        next.coldStatsInput = patch.coldStatsInput;
        next.statsJson = null;
        next.saveStatsInput = null;
        next.hennaSynced = false;
    }
    if (state.txActive) state.txPending.set(id, next);
    else setBounded(state.rows, id, next);
}

function recordSave(connection, characterId, values = {}) {
    const state = states.get(connection);
    if (!state) return;
    const id = Number(characterId);
    if (!Number.isSafeInteger(id) || id <= 0) return;
    if (!state.txActive && connection.isTransaction) {
        state.rows.delete(id);
        return;
    }
    const base = state.txActive
        ? (state.txPending.has(id) ? state.txPending.get(id) : state.rows.get(id))
        : state.rows.get(id);
    const next = base ? { ...base, exists: true } : emptyEntry();
    if (typeof values.inventorySummary === 'string') next.inventorySummary = values.inventorySummary;
    if (typeof values.mindJson === 'string') next.mindJson = values.mindJson;
    if (typeof values.statsJson === 'string') {
        next.statsJson = values.statsJson;
        next.coldStatsInput = null;
        next.saveStatsInput = typeof values.saveStatsInput === 'string'
            && values.saveStatsInput !== values.statsJson
            ? values.saveStatsInput : null;
        next.hennaSynced = values.hennaSynced === true;
    }
    if (state.txActive) state.txPending.set(id, next);
    else setBounded(state.rows, id, next);
}

function insertCount(connection) {
    return states.get(connection)?.insertCount || 0;
}

function size(connection) {
    return states.get(connection)?.rows.size || 0;
}

module.exports = {
    attach,
    beginTransaction,
    commitTransaction,
    rollbackTransaction,
    clear,
    invalidate,
    get,
    recordColdCommit,
    recordSave,
    insertCount,
    size
};
