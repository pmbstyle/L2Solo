#!/usr/bin/env node
'use strict';

// Pure-JS SQLite World-Time Rebase CLI for L2Solo.
// Shifts all persisted virtual epoch-ms and coarse epoch-bucket timestamps in
// world.sqlite + world.history.sqlite from an accelerated virtual clock back
// to target real-time (default Date.now()), allowing an accelerated world to
// resume seamlessly at 1x without preload.

const fs = require('node:fs');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');

const MINUTE_MS = 60 * 1000;
const HOUR_MS = 60 * MINUTE_MS;
const DAY_MS = 24 * HOUR_MS;
const MIN_EPOCH_MS = 1_500_000_000_000; // 2017-07-14
const MAX_EPOCH_MS = 4_102_444_800_000; // 2100-01-01

// Columns that are NEVER timestamps (even if numeric/large, e.g. RNG seeds or counters).
const NON_TIME_COLUMNS = new Set([
    'id', 'characterId', 'objectId', 'selfId', 'clanId', 'partyId', 'spotId', 'castleId',
    'seed', 'exp', 'sp', 'adena', 'amount', 'price', 'unitPrice', 'totalPrice', 'reservedAmount',
    'hp', 'maxHp', 'mp', 'maxMp', 'cp', 'locX', 'locY', 'locZ', 'level', 'classId', 'race',
    'karma', 'pvp', 'pk', 'version', 'revision', 'simulationRevision', 'inventoryRevision',
    'skillsRevision', 'hennaRevision', 'nameGeneratorVersion', 'appearanceVersion',
    'deathCount', 'attempt', 'count', 'recRemain', 'recSpent', 'recRevision'
]);

const SCALAR_TIME_COL_RX = /^(at|until|timestamp|nextResolveAt|lastResolvedAt|activityStartedAt|lastHotAt|replayFloor|respawnTime|.*(At|Time|Until|Expiry|Expires|Timestamp|Respawn|Due|Seen|Since))$/;
const JSON_COL_RX = /(Json$|^state$|^payload$|^effects$|^skillCooldowns$|^deathContext$|^terms$)/;
const JSON_TIME_KEY_RX = /^(at|until|timestamp|lastTick|economyClock|huntedThrough|respawnTime|replayFloor|clanMembershipVersion|clanGoalInvalidationVersion|clanLevelSpVersion|.*(At|Time|Until|Expiry|Expires|Timestamp|Respawn|Due|Seen|Since|Clock|Through))$/;
const JSON_SKIP_KEYS = new Set(['generatedIndex', 'seed', 'exp', 'sp', 'adena', 'amount', 'price', 'id', 'characterId', 'objectId', 'selfId', 'clanId']);
const JSON_EPOCH_MAP_PARENTS = new Set(['cooldowns', 'skillCooldowns', 'memberCooldowns', 'bossCooldowns', 'lastHelpAt']);

const COARSE_BUCKET_TABLES = {
    characters: 'recDay',
    character_recommendations: 'day',
    castle_tax_income: 'minute',
    economy_flow_hour: 'hour',
    pvp_conflict_hour: 'hour'
};

function requireArgValue(argv, idx, flag) {
    if (idx + 1 >= argv.length) {
        throw new Error(`Missing value for ${flag}`);
    }
    return argv[idx + 1];
}

function parseArgs(argv) {
    const out = {
        world: null,
        history: null,
        outDir: null,
        inPlace: false,
        noBackup: false,
        dryRun: false,
        verify: true,
        rawTargetNow: null,
        rawVirtualNow: null
    };
    for (let i = 0; i < argv.length; i++) {
        const a = argv[i];
        if (a === '--world') { out.world = requireArgValue(argv, i, a); i += 1; }
        else if (a === '--history') { out.history = requireArgValue(argv, i, a); i += 1; }
        else if (a === '--out-dir') { out.outDir = requireArgValue(argv, i, a); i += 1; }
        else if (a === '--in-place') out.inPlace = true;
        else if (a === '--no-backup') out.noBackup = true;
        else if (a === '--dry-run') out.dryRun = true;
        else if (a === '--no-verify') out.verify = false;
        else if (a === '--target-now') { out.rawTargetNow = requireArgValue(argv, i, a); i += 1; }
        else if (a === '--virtual-now') { out.rawVirtualNow = requireArgValue(argv, i, a); i += 1; }
        else if (a === '--help' || a === '-h') out.help = true;
    }
    return out;
}

function parseEpochMs(flag, raw) {
    if (typeof raw !== 'string' || !raw.trim()) {
        throw new Error(`Invalid ${flag} epoch-ms value: ${String(raw)}`);
    }
    const parsed = Number(raw);
    if (!Number.isFinite(parsed)) {
        throw new Error(`Invalid ${flag} epoch-ms value: ${raw} (must be a finite number)`);
    }
    const ms = Math.floor(parsed);
    if (ms < MIN_EPOCH_MS || ms > MAX_EPOCH_MS) {
        throw new Error(`Invalid ${flag} epoch-ms value: ${raw} (must be between ${MIN_EPOCH_MS} and ${MAX_EPOCH_MS})`);
    }
    return ms;
}

function defaultHistoryPath(worldPath) {
    const dir = path.dirname(worldPath);
    const base = path.basename(worldPath);
    if (base.endsWith('.sqlite')) return path.join(dir, base.replace(/\.sqlite$/, '.history.sqlite'));
    return `${worldPath}.history.sqlite`;
}

function assertDistinctDestination(srcPath, dstPath) {
    const absSrc = path.resolve(srcPath);
    const absDst = path.resolve(dstPath);
    if (absSrc === absDst) {
        throw new Error(`Refusing to overwrite source database ${absSrc}; choose a distinct --out-dir or use --in-place`);
    }
    const realSrc = fs.realpathSync(absSrc);
    const dstDir = path.dirname(absDst);
    if (fs.existsSync(dstDir)) {
        const realDstViaParent = path.join(fs.realpathSync(dstDir), path.basename(absDst));
        if (realSrc === realDstViaParent) {
            throw new Error(`Refusing to overwrite source database ${absSrc} (resolved via symlink); choose a distinct --out-dir or use --in-place`);
        }
    }
    if (fs.existsSync(absDst) && fs.realpathSync(absDst) === realSrc) {
        throw new Error(`Refusing to overwrite source database ${absSrc} (destination points to source); choose a distinct --out-dir or use --in-place`);
    }
}

function copySqliteBundle(srcPath, dstPath) {
    assertDistinctDestination(srcPath, dstPath);
    fs.mkdirSync(path.dirname(dstPath), { recursive: true });
    assertDistinctDestination(srcPath, dstPath);
    // Copy via SQLite VACUUM INTO so WAL frames are never dropped.
    // VACUUM INTO creates a clean, self-contained single-file snapshot even if -wal exists.
    if (fs.existsSync(dstPath)) fs.rmSync(dstPath, { force: true });
    for (const suf of ['-wal', '-shm']) {
        if (fs.existsSync(dstPath + suf)) fs.rmSync(dstPath + suf, { force: true });
    }
    const srcDb = new DatabaseSync(srcPath, { readOnly: true });
    try {
        const escaped = dstPath.replace(/'/g, "''");
        srcDb.exec(`VACUUM INTO '${escaped}'`);
    } finally {
        srcDb.close();
    }
}

// Derived projection tables maintained automatically by SQLite triggers from primary tables;
// rebasing them directly after their source table would double-shift their timestamps.
const TRIGGER_DERIVED_TABLES = new Set([
    'bot_party_candidate_projection'
]);

function detectVirtualNow(worldDb, historyDb) {
    // Use present-time mutation timestamps (never lead-ahead lastResolvedAt or future deadlines).
    const probes = [
        [worldDb, 'bot_life_state', 'updatedAt'],
        [worldDb, 'afk_trade_shops', 'updatedAt'],
        [worldDb, 'afk_trade_lines', 'updatedAt'],
        [worldDb, 'bot_background_parties', 'updatedAt'],
        [worldDb, 'clan_simulation_clans', 'updatedAt'],
        [worldDb, 'interaction_journal', 'at']
    ];
    if (historyDb) {
        probes.push([historyDb, 'bot_life_events', 'createdAt']);
        probes.push([historyDb, 'market_trades', 'occurredAt']);
        probes.push([historyDb, 'afk_trade_events', 'createdAt']);
    }
    let best = 0;
    const sources = [];
    for (const [db, table, col] of probes) {
        try {
            const exists = db.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?").get(table);
            if (!exists) continue;
            const row = db.prepare(`SELECT MAX("${col}") AS m FROM "${table}"`).get();
            const val = Number(row?.m || 0);
            if (val >= MIN_EPOCH_MS && val <= MAX_EPOCH_MS) {
                sources.push({ table, col, val });
                if (val > best) best = val;
            }
        } catch (_) { /* optional table/col */ }
    }
    return { virtualNow: best, sources };
}

function inWindow(value, minAllowed, maxAllowed) {
    return typeof value === 'number' && Number.isFinite(value)
        && value >= minAllowed && value <= maxAllowed;
}

function shiftJsonValue(node, deltaMs, minAllowed, maxAllowed, parentKey, stats) {
    if (Array.isArray(node)) {
        for (let i = 0; i < node.length; i++) {
            const next = shiftJsonValue(node[i], deltaMs, minAllowed, maxAllowed, parentKey, stats);
            if (next !== node[i]) node[i] = next;
        }
        return node;
    }
    if (node && typeof node === 'object') {
        const isEpochMap = JSON_EPOCH_MAP_PARENTS.has(parentKey) || (typeof parentKey === 'string' && JSON_TIME_KEY_RX.test(parentKey));
        for (const key of Object.keys(node)) {
            if (JSON_SKIP_KEYS.has(key)) continue;
            const val = node[key];
            if (typeof val === 'number') {
                if ((isEpochMap || JSON_TIME_KEY_RX.test(key)) && inWindow(val, minAllowed, maxAllowed)) {
                    node[key] = Math.max(1, val + deltaMs);
                    stats.jsonFields += 1;
                }
            } else if (typeof val === 'string') {
                if ((key === 'skillCooldowns' || key === 'effects') && (val.startsWith('[') || val.startsWith('{'))) {
                    try {
                        const inner = JSON.parse(val);
                        const before = stats.jsonFields;
                        shiftJsonValue(inner, deltaMs, minAllowed, maxAllowed, key, stats);
                        if (stats.jsonFields > before) node[key] = JSON.stringify(inner);
                    } catch (_) { /* ignore malformed nested json */ }
                } else if (JSON_TIME_KEY_RX.test(key) && /^\d{13}$/.test(val)) {
                    const num = Number(val);
                    if (inWindow(num, minAllowed, maxAllowed)) {
                        node[key] = String(Math.max(1, num + deltaMs));
                        stats.jsonFields += 1;
                    }
                }
            } else if (val && typeof val === 'object') {
                shiftJsonValue(val, deltaMs, minAllowed, maxAllowed, key, stats);
            }
        }
        return node;
    }
    return node;
}

function hasCoarseBucket(table, colNames) {
    const col = COARSE_BUCKET_TABLES[table];
    return Boolean(col && colNames.has(col));
}

function rebaseCoarseBuckets(db, table, colNames, buckets, dryRun, tableStats) {
    if (table === 'characters' && colNames.has('recDay') && buckets.deltaDays !== 0) {
        if (dryRun) {
            const c = db.prepare(
                'SELECT COUNT(*) AS n FROM "characters" WHERE typeof("recDay") IN (\'integer\',\'real\') AND "recDay" >= ? AND "recDay" <= ?'
            ).get(buckets.minDay, buckets.maxDay);
            tableStats.scalarCells += Number(c?.n || 0);
        } else {
            const res = db.prepare(
                'UPDATE "characters" SET "recDay" = MAX(0, "recDay" + ?) WHERE typeof("recDay") IN (\'integer\',\'real\') AND "recDay" >= ? AND "recDay" <= ?'
            ).run(buckets.deltaDays, buckets.minDay, buckets.maxDay);
            tableStats.scalarCells += Number(res?.changes || 0);
        }
        return;
    }

    if (table === 'character_recommendations' && colNames.has('day') && buckets.deltaDays !== 0) {
        if (dryRun) {
            const c = db.prepare(
                'SELECT COUNT(*) AS n FROM "character_recommendations" WHERE typeof("day") IN (\'integer\',\'real\') AND "day" >= ? AND "day" <= ?'
            ).get(buckets.minDay, buckets.maxDay);
            tableStats.scalarCells += Number(c?.n || 0);
        } else {
            const rows = db.prepare(
                'SELECT id, day, sourceId, targetId, reason, createdAt FROM "character_recommendations" WHERE typeof("day") IN (\'integer\',\'real\') AND "day" >= ? AND "day" <= ?'
            ).all(buckets.minDay, buckets.maxDay);
            if (rows.length) {
                db.prepare(
                    'DELETE FROM "character_recommendations" WHERE typeof("day") IN (\'integer\',\'real\') AND "day" >= ? AND "day" <= ?'
                ).run(buckets.minDay, buckets.maxDay);
                const ins = db.prepare(
                    'INSERT OR IGNORE INTO "character_recommendations" (id, day, sourceId, targetId, reason, createdAt) VALUES (?, ?, ?, ?, ?, ?)'
                );
                for (const r of rows) {
                    ins.run(r.id, Math.max(0, r.day + buckets.deltaDays), r.sourceId, r.targetId, r.reason, r.createdAt);
                }
                tableStats.scalarCells += rows.length;
            }
        }
        return;
    }

    if (table === 'castle_tax_income' && colNames.has('minute') && buckets.deltaMinutes !== 0) {
        if (dryRun) {
            const c = db.prepare(
                'SELECT COUNT(*) AS n FROM "castle_tax_income" WHERE typeof("minute") IN (\'integer\',\'real\') AND "minute" >= ? AND "minute" <= ?'
            ).get(buckets.minMinute, buckets.maxMinute);
            tableStats.scalarCells += Number(c?.n || 0);
        } else {
            const rows = db.prepare(
                'SELECT minute, castleId, amount FROM "castle_tax_income" WHERE typeof("minute") IN (\'integer\',\'real\') AND "minute" >= ? AND "minute" <= ?'
            ).all(buckets.minMinute, buckets.maxMinute);
            if (rows.length) {
                db.prepare(
                    'DELETE FROM "castle_tax_income" WHERE typeof("minute") IN (\'integer\',\'real\') AND "minute" >= ? AND "minute" <= ?'
                ).run(buckets.minMinute, buckets.maxMinute);
                const upsert = db.prepare(
                    'INSERT INTO "castle_tax_income" (minute, castleId, amount) VALUES (?, ?, ?) ON CONFLICT (minute, castleId) DO UPDATE SET amount = amount + excluded.amount'
                );
                for (const r of rows) {
                    upsert.run(Math.max(0, r.minute + buckets.deltaMinutes), r.castleId, r.amount);
                }
                tableStats.scalarCells += rows.length;
            }
        }
        return;
    }

    if (table === 'economy_flow_hour' && colNames.has('hour') && buckets.deltaHours !== 0) {
        if (dryRun) {
            const c = db.prepare(
                'SELECT COUNT(*) AS n FROM "economy_flow_hour" WHERE typeof("hour") IN (\'integer\',\'real\') AND "hour" >= ? AND "hour" <= ?'
            ).get(buckets.minHour, buckets.maxHour);
            tableStats.scalarCells += Number(c?.n || 0);
        } else {
            const rows = db.prepare(
                'SELECT hour, operation, store, selfId, delta, events FROM "economy_flow_hour" WHERE typeof("hour") IN (\'integer\',\'real\') AND "hour" >= ? AND "hour" <= ?'
            ).all(buckets.minHour, buckets.maxHour);
            if (rows.length) {
                db.prepare(
                    'DELETE FROM "economy_flow_hour" WHERE typeof("hour") IN (\'integer\',\'real\') AND "hour" >= ? AND "hour" <= ?'
                ).run(buckets.minHour, buckets.maxHour);
                const upsert = db.prepare(
                    'INSERT INTO "economy_flow_hour" (hour, operation, store, selfId, delta, events) VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT (hour, operation, store, selfId) DO UPDATE SET delta = delta + excluded.delta, events = events + excluded.events'
                );
                for (const r of rows) {
                    upsert.run(Math.max(0, r.hour + buckets.deltaHours), r.operation, r.store, r.selfId, r.delta, r.events);
                }
                tableStats.scalarCells += rows.length;
            }
        }
        return;
    }

    if (table === 'pvp_conflict_hour' && colNames.has('hour') && buckets.deltaHours !== 0) {
        if (dryRun) {
            const c = db.prepare(
                'SELECT COUNT(*) AS n FROM "pvp_conflict_hour" WHERE typeof("hour") IN (\'integer\',\'real\') AND "hour" >= ? AND "hour" <= ?'
            ).get(buckets.minHour, buckets.maxHour);
            tableStats.scalarCells += Number(c?.n || 0);
        } else {
            const rows = db.prepare(
                'SELECT hour, source, action, outcome, conflicts, kills, pkKills, playerInvolved FROM "pvp_conflict_hour" WHERE typeof("hour") IN (\'integer\',\'real\') AND "hour" >= ? AND "hour" <= ?'
            ).all(buckets.minHour, buckets.maxHour);
            if (rows.length) {
                db.prepare(
                    'DELETE FROM "pvp_conflict_hour" WHERE typeof("hour") IN (\'integer\',\'real\') AND "hour" >= ? AND "hour" <= ?'
                ).run(buckets.minHour, buckets.maxHour);
                const upsert = db.prepare(
                    'INSERT INTO "pvp_conflict_hour" (hour, source, action, outcome, conflicts, kills, pkKills, playerInvolved) VALUES (?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT (hour, source, action, outcome) DO UPDATE SET conflicts = conflicts + excluded.conflicts, kills = kills + excluded.kills, pkKills = pkKills + excluded.pkKills, playerInvolved = playerInvolved + excluded.playerInvolved'
                );
                for (const r of rows) {
                    upsert.run(
                        Math.max(0, r.hour + buckets.deltaHours),
                        r.source, r.action, r.outcome,
                        r.conflicts, r.kills, r.pkKills, r.playerInvolved
                    );
                }
                tableStats.scalarCells += rows.length;
            }
        }
    }
}

function rebaseDatabase(dbPath, deltaMs, minAllowed, maxAllowed, buckets, dryRun) {
    const db = new DatabaseSync(dbPath, { readOnly: dryRun });
    const summary = {
        file: dbPath,
        tablesTouched: 0,
        scalarCells: 0,
        jsonRows: 0,
        jsonFields: 0,
        details: []
    };
    try {
        const tables = db.prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name"
        ).all().map((r) => r.name);

        if (!dryRun) db.exec('BEGIN IMMEDIATE');
        try {
            for (const table of tables) {
                if (TRIGGER_DERIVED_TABLES.has(table)) continue;
                const countRow = db.prepare(`SELECT COUNT(*) AS n FROM "${table}"`).get();
                if (!Number(countRow?.n || 0)) continue;

                const cols = db.prepare(`PRAGMA table_info("${table}")`).all();
                const colNames = new Set(cols.map((c) => c.name));
                const pkCols = cols.filter((c) => Number(c.pk) > 0).sort((a, b) => a.pk - b.pk).map((c) => c.name);
                const hasRowid = (() => {
                    try {
                        db.prepare(`SELECT rowid FROM "${table}" LIMIT 1`).get();
                        return true;
                    } catch (_) {
                        return false;
                    }
                })();

                const scalarCols = [];
                const jsonCols = [];
                for (const c of cols) {
                    const name = c.name;
                    if (NON_TIME_COLUMNS.has(name)) continue;
                    if ((table === 'world_meta' || table === 'history_meta') && name === 'value') {
                        scalarCols.push({ name, stringOnly: true });
                        jsonCols.push(name);
                        continue;
                    }
                    if (SCALAR_TIME_COL_RX.test(name)) {
                        scalarCols.push({ name, stringOnly: false });
                    }
                    if (JSON_COL_RX.test(name)) {
                        jsonCols.push(name);
                    }
                }
                const hasBucket = hasCoarseBucket(table, colNames);
                if (!scalarCols.length && !jsonCols.length && !hasBucket) continue;

                const tableStats = { table, scalarCells: 0, jsonRows: 0, jsonFields: 0 };

                // 1. Shift scalar timestamp columns cleanly.
                for (const col of scalarCols) {
                    if (col.stringOnly) {
                        const rows = db.prepare(`SELECT key, value FROM "${table}"`).all();
                        const upd = dryRun ? null : db.prepare(`UPDATE "${table}" SET value = ? WHERE key = ?`);
                        for (const r of rows) {
                            if (typeof r.value === 'string' && /^\d{13}$/.test(r.value)) {
                                const num = Number(r.value);
                                if (inWindow(num, minAllowed, maxAllowed)) {
                                    if (!dryRun) upd.run(String(Math.max(1, num + deltaMs)), r.key);
                                    tableStats.scalarCells += 1;
                                }
                            }
                        }
                    } else if (dryRun) {
                        const c = db.prepare(
                            `SELECT COUNT(*) AS n FROM "${table}" WHERE typeof("${col.name}") IN ('integer','real') AND "${col.name}" >= ? AND "${col.name}" <= ?`
                        ).get(minAllowed, maxAllowed);
                        tableStats.scalarCells += Number(c?.n || 0);
                    } else {
                        const res = db.prepare(
                            `UPDATE "${table}" SET "${col.name}" = MAX(1, "${col.name}" + ?) WHERE typeof("${col.name}") IN ('integer','real') AND "${col.name}" >= ? AND "${col.name}" <= ?`
                        ).run(deltaMs, minAllowed, maxAllowed);
                        tableStats.scalarCells += Number(res?.changes || 0);
                    }
                }

                // 2. Shift epoch-ms fields inside JSON columns.
                if (jsonCols.length && (hasRowid || pkCols.length)) {
                    const keyExpr = hasRowid ? 'rowid AS __rk' : pkCols.map((k) => `"${k}"`).join(', ');
                    const selectSql = `SELECT ${keyExpr}, ${jsonCols.map((c) => `"${c}"`).join(', ')} FROM "${table}"`;
                    const rows = db.prepare(selectSql).all();
                    const whereClause = hasRowid ? 'rowid = ?' : pkCols.map((k) => `"${k}" = ?`).join(' AND ');
                    const updateStmts = new Map();
                    for (const r of rows) {
                        let rowModified = false;
                        for (const col of jsonCols) {
                            const raw = r[col];
                            if (typeof raw !== 'string' || !raw.length) continue;
                            const first = raw[0];
                            if (first !== '{' && first !== '[') continue;
                            let parsed;
                            try { parsed = JSON.parse(raw); } catch (_) { continue; }
                            const before = tableStats.jsonFields;
                            shiftJsonValue(parsed, deltaMs, minAllowed, maxAllowed, col, tableStats);
                            if (tableStats.jsonFields > before) {
                                rowModified = true;
                                if (!dryRun) {
                                    let stmt = updateStmts.get(col);
                                    if (!stmt) {
                                        stmt = db.prepare(`UPDATE "${table}" SET "${col}" = ? WHERE ${whereClause}`);
                                        updateStmts.set(col, stmt);
                                    }
                                    const keyVals = hasRowid ? [r.__rk] : pkCols.map((k) => r[k]);
                                    stmt.run(JSON.stringify(parsed), ...keyVals);
                                }
                            }
                        }
                        if (rowModified) tableStats.jsonRows += 1;
                    }
                }

                // 3. Shift coarse epoch-bucketed time columns (UTC day / hour / minute).
                if (hasBucket) {
                    rebaseCoarseBuckets(db, table, colNames, buckets, dryRun, tableStats);
                }

                if (tableStats.scalarCells || tableStats.jsonFields) {
                    summary.tablesTouched += 1;
                    summary.scalarCells += tableStats.scalarCells;
                    summary.jsonRows += tableStats.jsonRows;
                    summary.jsonFields += tableStats.jsonFields;
                    summary.details.push(tableStats);
                }
            }
            if (!dryRun) db.exec('COMMIT');
        } catch (error) {
            if (!dryRun) {
                try { db.exec('ROLLBACK'); } catch (_) { /* ignore rollback error */ }
            }
            throw error;
        }
    } finally {
        db.close();
    }
    return summary;
}

function verifyRebased(worldPath, historyPath, targetNow) {
    const worldDb = new DatabaseSync(worldPath, { readOnly: true });
    const historyDb = historyPath && fs.existsSync(historyPath) ? new DatabaseSync(historyPath, { readOnly: true }) : null;
    try {
        const after = detectVirtualNow(worldDb, historyDb);
        const driftMs = after.virtualNow - targetNow;
        let nextResolveRange = null;
        try {
            nextResolveRange = worldDb.prepare(
                'SELECT COUNT(*) AS n, MIN(nextResolveAt) AS minDue, MAX(nextResolveAt) AS maxDue, SUM(CASE WHEN nextResolveAt <= ? THEN 1 ELSE 0 END) AS dueSoon FROM bot_life_state WHERE phase = \'cold\''
            ).get(targetNow + 60000);
        } catch (_) { /* optional */ }
        let siegeRange = null;
        try {
            const rows = worldDb.prepare('SELECT castleId, state FROM castle_sieges').all();
            siegeRange = rows.map((r) => {
                const st = JSON.parse(r.state || '{}');
                return { castleId: r.castleId, startsInMin: st.startsAt ? Number(((st.startsAt - targetNow) / 60000).toFixed(1)) : null };
            });
        } catch (_) { /* optional */ }
        return {
            ok: Math.abs(driftMs) <= 10000,
            afterVirtualNow: after.virtualNow,
            targetNow,
            residualDriftMs: driftMs,
            coldBots: nextResolveRange,
            sieges: siegeRange
        };
    } finally {
        worldDb.close();
        historyDb?.close();
    }
}

function main() {
    const args = parseArgs(process.argv.slice(2));
    if (args.help || !args.world) {
        console.log('Usage: node scripts/world-time-rebase.js --world <world.sqlite> [--history <history.sqlite>] [--out-dir <dir> | --in-place] [--target-now <ms>] [--virtual-now <ms>] [--dry-run]');
        process.exit(args.help ? 0 : 1);
    }

    const targetNow = args.rawTargetNow !== null
        ? parseEpochMs('--target-now', args.rawTargetNow)
        : Math.floor(Date.now());
    const explicitVirtualNow = args.rawVirtualNow !== null
        ? parseEpochMs('--virtual-now', args.rawVirtualNow)
        : null;

    const srcWorld = path.resolve(args.world);
    if (!fs.existsSync(srcWorld)) throw new Error(`world database not found: ${srcWorld}`);
    const srcHistory = args.history ? path.resolve(args.history) : defaultHistoryPath(srcWorld);
    const hasHistory = fs.existsSync(srcHistory);

    if (!args.dryRun && !args.outDir && !args.inPlace) {
        throw new Error('Specify either --out-dir <dir> (safe copy) or --in-place (modifies source after backup), or --dry-run');
    }

    // Validate output destinations before creating or removing any files.
    let targetWorld = srcWorld;
    let targetHistory = hasHistory ? srcHistory : null;
    if (!args.dryRun && args.outDir) {
        const outDir = path.resolve(args.outDir);
        targetWorld = path.join(outDir, path.basename(srcWorld));
        assertDistinctDestination(srcWorld, targetWorld);
        if (hasHistory) {
            targetHistory = path.join(outDir, path.basename(srcHistory));
            assertDistinctDestination(srcHistory, targetHistory);
        }
    }

    // Detect virtualNow from source before copying/mutating so bad inputs fail fast cleanly.
    const probeWorld = new DatabaseSync(srcWorld, { readOnly: true });
    const probeHistory = hasHistory ? new DatabaseSync(srcHistory, { readOnly: true }) : null;
    let detected;
    let virtualNow;
    try {
        detected = detectVirtualNow(probeWorld, probeHistory);
        virtualNow = explicitVirtualNow !== null ? explicitVirtualNow : detected.virtualNow;
    } finally {
        probeWorld.close();
        probeHistory?.close();
    }

    if (!Number.isFinite(virtualNow) || virtualNow < MIN_EPOCH_MS || virtualNow > MAX_EPOCH_MS) {
        throw new Error(`Could not detect valid virtualNow epoch-ms (got ${virtualNow})`);
    }

    if (!args.dryRun && args.outDir) {
        copySqliteBundle(srcWorld, targetWorld);
        if (hasHistory) copySqliteBundle(srcHistory, targetHistory);
    } else if (!args.dryRun && args.inPlace && !args.noBackup) {
        const stamp = new Date().toISOString().replace(/[:.]/g, '-');
        copySqliteBundle(srcWorld, `${srcWorld}.pre-rebase-${stamp}.bak`);
        if (hasHistory) copySqliteBundle(srcHistory, `${srcHistory}.pre-rebase-${stamp}.bak`);
    }

    const deltaMs = targetNow - virtualNow;
    const minAllowed = Math.max(MIN_EPOCH_MS, virtualNow - 365 * DAY_MS);
    const maxAllowed = Math.min(MAX_EPOCH_MS, virtualNow + 365 * DAY_MS);
    const buckets = {
        deltaDays: Math.floor(targetNow / DAY_MS) - Math.floor(virtualNow / DAY_MS),
        deltaHours: Math.floor(targetNow / HOUR_MS) - Math.floor(virtualNow / HOUR_MS),
        deltaMinutes: Math.floor(targetNow / MINUTE_MS) - Math.floor(virtualNow / MINUTE_MS),
        minDay: Math.floor(minAllowed / DAY_MS),
        maxDay: Math.floor(maxAllowed / DAY_MS),
        minHour: Math.floor(minAllowed / HOUR_MS),
        maxHour: Math.floor(maxAllowed / HOUR_MS),
        minMinute: Math.floor(minAllowed / MINUTE_MS),
        maxMinute: Math.floor(maxAllowed / MINUTE_MS)
    };

    const worldSummary = rebaseDatabase(targetWorld, deltaMs, minAllowed, maxAllowed, buckets, args.dryRun);
    const historySummary = targetHistory ? rebaseDatabase(targetHistory, deltaMs, minAllowed, maxAllowed, buckets, args.dryRun) : null;
    const verification = (!args.dryRun && args.verify) ? verifyRebased(targetWorld, targetHistory, targetNow) : null;

    const report = {
        dryRun: args.dryRun,
        targetWorld,
        targetHistory,
        virtualNow,
        targetNow,
        deltaMs,
        deltaMin: Number((deltaMs / 60000).toFixed(2)),
        detectedSources: detected.sources,
        world: worldSummary,
        history: historySummary,
        verification
    };

    console.log(JSON.stringify(report, null, 2));
    if (verification && !verification.ok) {
        process.exitCode = 2;
    }
}

if (require.main === module) {
    try {
        main();
    } catch (error) {
        console.error(`world-time-rebase failed: ${error.message}`);
        process.exit(1);
    }
}
