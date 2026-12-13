'use strict';

const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');

const ROOT_DIR = path.resolve(__dirname, '..');
const STATIC_MERCHANT_COUNT = Object.keys(require('../src/GameServer/Bot/MerchantStoreConfigs')).length;
const { TcpPlayerClient } = require('../scripts/lib/tcp-player-client');
const {
    parseItemsList,
    parseSystemMessage,
    parseNpcInfoHeader,
    parseUserInfoHeader
} = require('../scripts/lib/headless-parsers');
const SendPacket = require('../src/Packet/Send');

const GIRAN = { x: 82698, y: 148638, z: -3473 };
const PARMAN_WH = { name: 'Parman', x: 83263, y: 146736, z: -3464 };
const HELVETIA_SHOP = { name: 'Helvetia', x: 80518, y: 147922, z: -3506 };
const ANSI_ESCAPE_RE = new RegExp(`${String.fromCharCode(27)}\\[[0-9;]*m`, 'g');
const LOG_FAULT_RE = new RegExp([
    '\\bFailure\\s+::',
    'dropped a packet',
    'final buffered flush failed',
    'graceful SQLite close failed',
    'final writes did not finish',
    'drain budget .* ran out',
    'Shutdown\\s+::.*failed',
    'characters unsaved',
    'GameServer\\s+::\\s+exception:',
    'worker fault',
    'unhandled rejection',
    'Uncaught',
    'TypeError',
    'ReferenceError',
    'RangeError',
    'SyntaxError',
    'AssertionError',
    'SQLITE_',
    'FATAL'
].join('|'), 'i');

const STRIPPED_CHILD_ENV_KEYS = [
    'L2NODE_SHARED_CONFIG_FILE',
    'L2NODE_PLAYER_DEBUG',
    'L2NODE_UPDATE_TRIAL',
    'L2NODE_UPDATE_DATABASES',
    'L2NODE_LAUNCHER_STATUS',
    'L2NODE_PERF_SCENARIO',
    'L2NODE_PERF_SCRIPT',
    'L2NODE_PERF_PLAYERS'
];

function sleep(ms) {
    return new Promise((resolve) => setTimeout(resolve, ms));
}

function stripAnsi(text) {
    return String(text || '').replace(ANSI_ESCAPE_RE, '');
}

function findFreePort() {
    return new Promise((resolve, reject) => {
        const srv = net.createServer();
        srv.unref();
        srv.on('error', reject);
        srv.listen(0, '127.0.0.1', () => {
            const addr = srv.address();
            const port = typeof addr === 'object' && addr ? addr.port : 0;
            srv.close((err) => (err ? reject(err) : resolve(port)));
        });
    });
}

async function allocatePortPair() {
    const authPort = await findFreePort();
    let gamePort = await findFreePort();
    while (gamePort === authPort) gamePort = await findFreePort();
    return { authPort, gamePort };
}

function makeIsolatedIni({ dbPath, authPort, gamePort }) {
    const baseIni = fs.readFileSync(path.join(ROOT_DIR, 'config/default.ini'), 'utf8');
    const sections = new Map();
    let cur = '';
    for (const rawLine of baseIni.split('\n')) {
        const secMatch = rawLine.trim().match(/^\[([^\]]+)\]$/);
        if (secMatch) {
            cur = secMatch[1];
            if (!sections.has(cur)) sections.set(cur, []);
            continue;
        }
        if (!sections.has(cur)) sections.set(cur, []);
        sections.get(cur).push(rawLine);
    }
    const setKey = (sec, key, val) => {
        if (!sections.has(sec)) sections.set(sec, []);
        const lines = sections.get(sec);
        const re = new RegExp(`^\\s*${key}\\s*=`);
        const idx = lines.findIndex((line) => re.test(line));
        if (idx >= 0) lines[idx] = `${key} = ${val}`;
        else lines.push(`${key} = ${val}`);
    };
    setKey('Database', 'path', dbPath);
    setKey('AuthServer', 'hostname', '127.0.0.1');
    setKey('AuthServer', 'port', String(authPort));
    setKey('GameServer', 'hostname', '127.0.0.1');
    setKey('GameServer', 'port', String(gamePort));
    setKey('WorldObserver', 'enabled', 'false');
    setKey('BotPopulation', 'enabled', 'true');
    setKey('BotPopulation', 'starterBotsPerRace', '0');
    setKey('BotPopulation', 'maxPlayingPopulation', '0');
    setKey('BotPopulation', 'backgroundResolverEnabled', 'false');
    setKey('BotPopulation', 'backgroundPartyEnabled', 'false');
    setKey('BotPopulation', 'ambientScenesEnabled', 'false');
    setKey('BotPopulation', 'opportunisticRaidsEnabled', 'false');
    setKey('BotPopulation', 'phasePolicyEnabled', 'false');
    setKey('ClanSimulation', 'enabled', 'false');
    setKey('ClanWars', 'enabled', 'false');
    setKey('Sieges', 'enabled', 'false');
    setKey('OpenRouter', 'enabled', 'false');
    setKey('Langfuse', 'enabled', 'false');

    const out = [];
    for (const [sec, lines] of sections.entries()) {
        if (sec) out.push(`[${sec}]`);
        out.push(...lines);
    }
    return out.join('\n');
}

class IsolatedNodeL2 {
    constructor({ label, dbPath, iniDir, emptyGeodataDir }) {
        this.label = label;
        this.dbPath = dbPath;
        this.iniDir = iniDir;
        this.emptyGeodataDir = emptyGeodataDir;
        this.authPort = 0;
        this.gamePort = 0;
        this.iniPath = null;
        this.proc = null;
        this.logs = [];
        this.exited = false;
        this.exitInfo = null;
        this.closedPromise = null;
        this.spawnError = null;
        this.readyAt = 0;
    }

    hasExited() {
        return this.exited || !this.proc || this.proc.exitCode !== null || this.proc.signalCode !== null;
    }

    async startOnce(timeoutMs) {
        const { authPort, gamePort } = await allocatePortPair();
        this.authPort = authPort;
        this.gamePort = gamePort;
        this.iniPath = path.join(this.iniDir, `${this.label}-${gamePort}.ini`);
        fs.writeFileSync(this.iniPath, makeIsolatedIni({ dbPath: this.dbPath, authPort, gamePort }));

        const env = {
            ...process.env,
            L2NODE_CONFIG_FILE: this.iniPath,
            L2NODE_GEODATA_DIR: this.emptyGeodataDir
        };
        for (const key of STRIPPED_CHILD_ENV_KEYS) delete env[key];

        this.logs = [];
        this.exited = false;
        this.exitInfo = null;
        this.spawnError = null;
        this.readyAt = 0;

        const child = spawn(process.execPath, ['--openssl-legacy-provider', 'src/NodeL2.js'], {
            cwd: ROOT_DIR,
            env,
            stdio: ['ignore', 'pipe', 'pipe', 'ipc']
        });
        this.proc = child;

        let authReady = false;
        let gameReady = false;
        const buffers = { stdout: '', stderr: '' };

        const pushLine = (rawLine) => {
            const clean = stripAnsi(rawLine).replace(/\r$/, '');
            if (!clean) return;
            this.logs.push(clean);
            if (clean.includes(`AuthServer :: successful init for 127.0.0.1:${this.authPort}`)) authReady = true;
            if (clean.includes(`GameServer :: successful init for 127.0.0.1:${this.gamePort}`)) gameReady = true;
        };

        const attachStream = (stream, key) => {
            stream.on('data', (chunk) => {
                buffers[key] += chunk.toString('utf8');
                const parts = buffers[key].split('\n');
                buffers[key] = parts.pop();
                for (const part of parts) pushLine(part);
            });
        };
        attachStream(child.stdout, 'stdout');
        attachStream(child.stderr, 'stderr');

        let resolveClosed;
        this.closedPromise = new Promise((resolve) => {
            resolveClosed = resolve;
        });

        child.once('error', (err) => {
            this.spawnError = err;
            this.exited = true;
            this.exitInfo = { code: null, signal: null, error: err };
            resolveClosed(this.exitInfo);
        });
        child.once('exit', (code, signal) => {
            this.exited = true;
            this.exitInfo = { code, signal };
        });
        child.once('close', (code, signal) => {
            if (buffers.stdout) pushLine(buffers.stdout);
            if (buffers.stderr) pushLine(buffers.stderr);
            buffers.stdout = '';
            buffers.stderr = '';
            this.exited = true;
            if (!this.exitInfo) this.exitInfo = { code, signal };
            resolveClosed(this.exitInfo);
        });

        const deadline = Date.now() + timeoutMs;
        while (!(authReady && gameReady)) {
            if (this.spawnError) {
                throw new Error(`[${this.label}] spawn error: ${this.spawnError.message}`);
            }
            if (this.hasExited()) {
                await this.closedPromise;
                const summary = this.logs.slice(-25).join('\n');
                const err = new Error(
                    `[${this.label}] exited early (code=${this.exitInfo?.code} signal=${this.exitInfo?.signal}):\n${summary}`
                );
                err.isAddrInUse = this.logs.some((line) => /EADDRINUSE/i.test(line));
                throw err;
            }
            if (Date.now() > deadline) {
                this.forceKill();
                await this.closedPromise;
                throw new Error(`[${this.label}] boot timed out:\n${this.logs.slice(-25).join('\n')}`);
            }
            await sleep(50);
        }
        this.readyAt = Date.now();
        return this;
    }

    async waitSafeShutdownWindow() {
        if (!this.readyAt || this.hasExited()) return;
        // BotManager.init() schedules a 5000ms timer that spawns static merchant bots via
        // unawaited SQLite chains. Stop immediately if we are safely before that timer;
        // if a slow CI runner reaches the timer boundary, wait for merchants to finish
        // spawning so SIGTERM does not collide with mid-flight SQLite chains.
        if (Date.now() - this.readyAt < 3800) return;
        const settleDeadline = this.readyAt + 17000;
        while (!this.hasExited() && Date.now() < settleDeadline) {
            if (Date.now() - this.readyAt >= 5200) {
                const db = new DatabaseSync(this.dbPath, { readOnly: true });
                let hotCount = 0;
                try {
                    db.exec('PRAGMA busy_timeout = 5000');
                    const row = db.prepare("SELECT COUNT(*) AS n FROM bot_life_state WHERE phase = 'hot'").get();
                    hotCount = Number(row?.n || 0);
                } catch {
                    hotCount = 0;
                } finally {
                    db.close();
                }
                if (hotCount >= STATIC_MERCHANT_COUNT) {
                    await sleep(300);
                    return;
                }
            }
            await sleep(100);
        }
    }

    async start(timeoutMs = 30000, maxAttempts = 3) {
        for (let attempt = 1; attempt <= maxAttempts; attempt += 1) {
            try {
                return await this.startOnce(timeoutMs);
            } catch (err) {
                if (err.isAddrInUse && attempt < maxAttempts) continue;
                throw err;
            }
        }
        throw new Error(`[${this.label}] failed to start after ${maxAttempts} attempts`);
    }

    assertCleanLogs() {
        const bad = this.logs.filter((line) => LOG_FAULT_RE.test(line));
        assert.equal(bad.length, 0, `[${this.label}] unexpected server log faults:\n${bad.join('\n')}`);
    }

    forceKill() {
        if (this.proc && !this.hasExited()) {
            try {
                this.proc.kill('SIGKILL');
            } catch {
                // ignore already-dead process
            }
        }
    }

    async stop({ expectClean = true } = {}) {
        const child = this.proc;
        if (!child) return;

        if (expectClean) {
            await this.waitSafeShutdownWindow();
        }
        if (!this.hasExited()) {
            if (process.platform === 'win32' && child.connected) {
                child.send({ type: 'shutdown', reason: 'smoke_test_restart' });
            } else {
                child.kill('SIGTERM');
            }
            const killTimer = setTimeout(() => {
                this.forceKill();
            }, 20000);
            killTimer.unref();
            try {
                await this.closedPromise;
            } finally {
                clearTimeout(killTimer);
            }
        } else if (this.closedPromise) {
            await this.closedPromise;
        }
        this.proc = null;

        if (expectClean) {
            assert.equal(
                this.exitInfo?.code,
                0,
                `[${this.label}] expected clean graceful shutdown (code=0), got code=${this.exitInfo?.code} signal=${this.exitInfo?.signal}:\n${this.logs.slice(-25).join('\n')}`
            );
            this.assertCleanLogs();
        }
    }
}

function waitPacket(client, predicate, timeoutMs = 6000, label = 'packet') {
    for (const entry of client.received) {
        let matched = false;
        try {
            matched = Boolean(predicate(entry));
        } catch (err) {
            return Promise.reject(new Error(`predicate error while scanning ${label}: ${err.message}`));
        }
        if (matched) return Promise.resolve(entry);
    }
    if (client.closed) return Promise.reject(new Error(`closed while waiting for ${label} (${client.closeReason})`));
    return new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
            client.waiters.delete(waiter);
            reject(new Error(`timed out waiting for ${label} in ${timeoutMs} ms`));
        }, timeoutMs);
        const waiter = {
            onPacket(entry) {
                let matched = false;
                try {
                    matched = Boolean(predicate(entry));
                } catch (err) {
                    clearTimeout(timer);
                    client.waiters.delete(waiter);
                    reject(new Error(`predicate error while waiting for ${label}: ${err.message}`));
                    return;
                }
                if (!matched) return;
                clearTimeout(timer);
                client.waiters.delete(waiter);
                resolve(entry);
            },
            fail(err) {
                clearTimeout(timer);
                client.waiters.delete(waiter);
                reject(err);
            }
        };
        client.waiters.add(waiter);
    });
}

async function fetchItems(client) {
    const seq = client.seq;
    client.requestItems();
    const pkt = await waitPacket(client, (p) => p.seq > seq && p.opcode === 0x1b, 5000, 'ItemsList(0x1b)');
    return parseItemsList(pkt).items;
}

function countSelfId(items, selfId) {
    return items
        .filter((it) => it.selfId === selfId)
        .reduce((sum, it) => sum + Number(it.amount || 0), 0);
}

function sendDropItem(client, objectId, count, loc) {
    const p = new SendPacket(0x12);
    p.writeD(objectId).writeD(count).writeD(loc.locX).writeD(loc.locY).writeD(loc.locZ);
    client.send(p);
}

function sendAction(client, targetId, loc, shift = 0) {
    const p = new SendPacket(0x04);
    p.writeD(targetId).writeD(loc.locX).writeD(loc.locY).writeD(loc.locZ).writeC(shift);
    client.send(p);
}

function sendBypass(client, cmd) {
    const p = new SendPacket(0x21);
    p.writeS(cmd);
    client.send(p);
}

function sendPurchase(client, listId, rows) {
    const p = new SendPacket(0x1f);
    p.writeD(listId).writeD(rows.length);
    for (const r of rows) p.writeD(r.selfId).writeD(r.amount);
    client.send(p);
}

function sendRestart(client) {
    client.send(new SendPacket(0x46));
}

function sendPrivateStoreManageSell(client) {
    client.send(new SendPacket(0x73));
}

function sendPrivateStoreListSell(client, packageSale, rows) {
    const p = new SendPacket(0x74);
    p.writeD(packageSale ? 1 : 0).writeD(rows.length);
    for (const r of rows) p.writeD(r.objectId).writeD(r.count).writeD(r.price);
    client.send(p);
}

function sendPrivateStoreBuy(client, sellerId, rows) {
    const p = new SendPacket(0x79);
    p.writeD(sellerId).writeD(rows.length);
    for (const r of rows) p.writeD(r.objectId).writeD(r.amount).writeD(r.price);
    client.send(p);
}

function sendWarehouseWithdraw(client, rows) {
    const p = new SendPacket(0x32);
    p.writeD(rows.length);
    for (const r of rows) p.writeD(r.objectId).writeD(r.amount);
    client.send(p);
}

function parsePurchaseList(body) {
    assert(body.length >= 11, `PurchaseList packet too short (${body.length})`);
    const adena = body.readUInt32LE(1);
    const listId = body.readUInt32LE(5);
    const count = body.readUInt16LE(9);
    const items = [];
    let off = 11;
    for (let i = 0; i < count && off + 32 <= body.length; i += 1) {
        items.push({
            objectId: body.readUInt32LE(off + 2),
            selfId: body.readUInt32LE(off + 6),
            amount: body.readUInt32LE(off + 10),
            bodyPart: body.readUInt32LE(off + 18),
            enchant: body.readUInt16LE(off + 22),
            price: body.readUInt32LE(off + 28)
        });
        off += 32;
    }
    return { adena, listId, count, items };
}

function parseSellList(body) {
    assert(body.length >= 11, `SellList packet too short (${body.length})`);
    const count = body.readUInt16LE(9);
    const items = [];
    let off = 11;
    for (let i = 0; i < count && off + 32 <= body.length; i += 1) {
        items.push({
            objectId: body.readUInt32LE(off + 2),
            selfId: body.readUInt32LE(off + 6),
            amount: body.readUInt32LE(off + 10),
            bodyPart: body.readUInt32LE(off + 18)
        });
        off += 32;
    }
    return { count, items };
}

function parsePrivateStoreManageListSell(body) {
    assert(body.length >= 17, `PrivateStoreManageListSell packet too short (${body.length})`);
    let off = 13; // opcode(1) + actorId(4) + packageSale(4) + adena(4)
    const availCount = body.readUInt32LE(off);
    off += 4;
    const available = [];
    for (let i = 0; i < availCount && off + 30 <= body.length; i += 1) {
        available.push({
            objectId: body.readUInt32LE(off + 4),
            selfId: body.readUInt32LE(off + 8),
            amount: body.readUInt32LE(off + 12),
            enchant: body.readUInt16LE(off + 16),
            bodyPart: body.readUInt32LE(off + 22)
        });
        off += 30;
    }
    return { available };
}

function parsePrivateStoreListSell(body) {
    assert(body.length >= 17, `PrivateStoreListSell packet too short (${body.length})`);
    const sellerId = body.readUInt32LE(1);
    let off = 13; // opcode(1) + sellerId(4) + packageSale(4) + adena(4)
    const count = body.readUInt32LE(off);
    off += 4;
    const items = [];
    for (let i = 0; i < count && off + 34 <= body.length; i += 1) {
        items.push({
            objectId: body.readUInt32LE(off + 4),
            selfId: body.readUInt32LE(off + 8),
            amount: body.readUInt32LE(off + 12),
            enchant: body.readUInt16LE(off + 18),
            bodyPart: body.readUInt32LE(off + 22),
            price: body.readUInt32LE(off + 26)
        });
        off += 34;
    }
    return { sellerId, items };
}

function parseWarehouseWithdrawList(body) {
    assert(body.length >= 9, `WareHouseWithdrawalList packet too short (${body.length})`);
    const count = body.readUInt16LE(7);
    const items = [];
    let off = 9;
    for (let i = 0; i < count && off + 32 <= body.length; i += 1) {
        items.push({
            objectId: body.readUInt32LE(off + 2),
            selfId: body.readUInt32LE(off + 6),
            amount: body.readUInt32LE(off + 10),
            bodyPart: body.readUInt32LE(off + 18),
            enchant: body.readUInt16LE(off + 22)
        });
        off += 32;
    }
    return { items };
}

async function talkToNpc(client, npcId, label) {
    const selSeq = client.seq;
    sendAction(client, npcId, client.actorLoc, 0);
    const first = await waitPacket(
        client,
        (p) => p.seq > selSeq && (p.opcode === 0x29 || p.opcode === 0xa6 || p.opcode === 0x0f),
        5000,
        `TargetSelected(${label})`
    );
    if (first.opcode === 0x0f) return first;
    const talkSeq = client.seq;
    sendAction(client, npcId, client.actorLoc, 0);
    return waitPacket(client, (p) => p.seq > talkSeq && p.opcode === 0x0f, 6000, `NpcHtml(${label})`);
}

async function teleportAndFindNpc(client, npcTarget) {
    const tpSeq = client.seq;
    sendBypass(client, `admin-teleport ${npcTarget.x} ${npcTarget.y} ${npcTarget.z}`);
    const tpPkt = await waitPacket(
        client,
        (p) => p.seq > tpSeq && p.opcode === 0x28 && p.body.length >= 5 && p.body.readUInt32LE(1) === client.actorId,
        5000,
        'TeleportToLocation(0x28)'
    );
    // TeleportTo.js fires arrive() after 1000ms and sends fresh NpcInfo synchronously
    // (immediateNpcInfo: true); filtering p.seq > tpPkt.seq ensures we never match stale
    // login NpcInfo and proves arrive() actually completed before sending Appeared.
    const npcPkt = await waitPacket(client, (p) => {
        if (p.seq <= tpPkt.seq || p.opcode !== 0x16) return false;
        const info = parseNpcInfoHeader(p);
        if (!info) return false;
        if (info.npcName && info.npcName.toLowerCase() === npcTarget.name.toLowerCase()) return true;
        return Math.abs(info.locX - npcTarget.x) <= 40 && Math.abs(info.locY - npcTarget.y) <= 40;
    }, 8000, `NpcInfo(${npcTarget.name}) after arrive`);

    const appSeq = client.seq;
    client.appeared();
    const uiPkt = await waitPacket(client, (p) => {
        if (p.seq <= appSeq || p.opcode !== 0x04) return false;
        const ui = parseUserInfoHeader(p);
        return Boolean(ui && ui.objectId === client.actorId);
    }, 5000, `UserInfo(0x04) at ${npcTarget.name}`);
    const ui = parseUserInfoHeader(uiPkt);
    assert(
        Math.hypot(ui.locX - npcTarget.x, ui.locY - npcTarget.y) <= 50,
        `expected actor at ${npcTarget.name} (${npcTarget.x},${npcTarget.y}), got (${ui.locX},${ui.locY})`
    );
    return parseNpcInfoHeader(npcPkt);
}

function seedAccounts(dbPath) {
    const db = new DatabaseSync(dbPath);
    try {
        db.exec('PRAGMA busy_timeout = 5000');
        db.prepare('INSERT OR IGNORE INTO accounts (username, password) VALUES (?, ?)').run('headless_1', 'pw');
        db.prepare('INSERT OR IGNORE INTO accounts (username, password) VALUES (?, ?)').run('headless_2', 'pw');
    } finally {
        db.close();
    }
}

async function createChar(port, dbPath, account, charName) {
    const c = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: 10000 });
    try {
        await c.authenticate({ account });
        const beforeCreate = c.seq;
        await c.createChar({ name: charName, race: 0, sex: 0, classId: 0 });
        // Character creation also refreshes the lobby. Closing with that reply
        // unread can reset the TCP connection on Windows.
        await waitPacket(c, p => p.seq > beforeCreate && p.name === 'CharSelectInfo', 10000, 'updated character list');
    } finally {
        c.close();
    }
    const db = new DatabaseSync(dbPath, { readOnly: true });
    try {
        db.exec('PRAGMA busy_timeout = 5000');
        const rows = db.prepare('SELECT id, name FROM characters WHERE username = ? ORDER BY id ASC').all(account);
        const slot = rows.findIndex((r) => r.name.toLowerCase() === charName.toLowerCase());
        assert(slot >= 0, `created character ${charName} must exist in SQLite`);
        return { slot, id: rows[slot].id };
    } finally {
        db.close();
    }
}

function seedInventoryAndWarehouse(dbPath, c1Id, c2Id) {
    const db = new DatabaseSync(dbPath);
    try {
        db.exec('PRAGMA busy_timeout = 5000');
        db.prepare('UPDATE characters SET isGM = 1, locX = ?, locY = ?, locZ = ? WHERE id = ?')
            .run(GIRAN.x, GIRAN.y, GIRAN.z, c1Id);
        db.prepare('UPDATE characters SET isGM = 0, locX = ?, locY = ?, locZ = ? WHERE id = ?')
            .run(GIRAN.x + 25, GIRAN.y, GIRAN.z, c2Id);

        db.prepare('DELETE FROM items WHERE characterId IN (?, ?)').run(c1Id, c2Id);
        db.prepare('DELETE FROM account_warehouse_items WHERE accountName IN (?, ?)').run('headless_1', 'headless_2');

        const insItem = db.prepare(
            'INSERT INTO items (selfId, name, amount, enchant, equipped, slot, petData, characterId) VALUES (?, ?, ?, ?, 0, ?, NULL, ?)'
        );
        insItem.run(57, 'Adena', 500000, 0, 0, c1Id);
        insItem.run(1, 'Short Sword', 1, 7, 7, c1Id);
        insItem.run(1, 'Short Sword', 1, 7, 7, c1Id);
        insItem.run(875, 'Ring of Knowledge', 1, 0, 4, c1Id);
        insItem.run(881, 'Elven Ring', 1, 0, 4, c1Id);
        insItem.run(356, 'Tunic of Magic', 1, 0, 15, c1Id);
        insItem.run(2505, 'Iron Canine', 1, 0, 0, c1Id);
        insItem.run(57, 'Adena', 500000, 0, 0, c2Id);

        const insWh = db.prepare(
            'INSERT INTO account_warehouse_items (accountName, selfId, name, amount, enchant, petData) VALUES (?, ?, ?, ?, ?, NULL)'
        );
        insWh.run('headless_1', 17, 'Wooden Arrow', 50000, 0);
        insWh.run('headless_1', 2, 'Long Sword', 1, 5);
    } finally {
        db.close();
    }
}

async function loginClient(port, account, slot) {
    const client = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: 10000 });
    try {
        await client.login({ account, slot });
        const items = await fetchItems(client);
        return { client, items };
    } catch (err) {
        client.close();
        throw err;
    }
}

async function main() {
    const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'l2solo-live-smoke-'));
    const dbPath = path.join(tmpRoot, 'world.sqlite');
    const emptyGeodataDir = path.join(tmpRoot, 'geodata-empty');
    fs.mkdirSync(emptyGeodataDir, { recursive: true });

    let server = null;
    const cleanupOnSignal = (sig) => {
        if (server) server.forceKill();
        try {
            fs.rmSync(tmpRoot, { recursive: true, force: true });
        } catch {
            // best-effort cleanup on signal exit
        }
        process.exit(sig === 'SIGINT' ? 130 : 143);
    };
    process.once('SIGINT', cleanupOnSignal);
    process.once('SIGTERM', cleanupOnSignal);

    try {
        // ============================================================
        // Phase 1: Boot fresh isolated NodeL2 server & run live TCP contour
        // ============================================================
        server = new IsolatedNodeL2({ label: 'boot-1', dbPath, iniDir: tmpRoot, emptyGeodataDir });
        await server.start();

        seedAccounts(dbPath);
        const char1 = await createChar(server.gamePort, dbPath, 'headless_1', 'HeadlessChar1');
        const char2 = await createChar(server.gamePort, dbPath, 'headless_2', 'HeadlessChar2');
        seedInventoryAndWarehouse(dbPath, char1.id, char2.id);

        let c1 = null;
        let c2 = null;
        let ring1Id;
        let ring2Id;
        let storeSwordId;
        let buyerAdenaExpected;
        let sellerAdenaExpected;
        let boughtNpcSelfId;
        let boughtNpcQtyExpected;

        try {
            const s1 = await loginClient(server.gamePort, 'headless_1', char1.slot);
            c1 = s1.client;
            const s2 = await loginClient(server.gamePort, 'headless_2', char2.slot);
            c2 = s2.client;

            let inv1 = s1.items;
            const swords = inv1.filter((it) => it.selfId === 1 && it.enchant === 7);
            assert.equal(swords.length, 2, 'HeadlessChar1 must start with two +7 Short Swords');
            const [dropSword, storeSword] = swords;
            storeSwordId = storeSword.objectId;
            const ring1 = inv1.find((it) => it.selfId === 875);
            const ring2 = inv1.find((it) => it.selfId === 881);
            const fullBody = inv1.find((it) => it.selfId === 356);
            const petGear = inv1.find((it) => it.selfId === 2505);
            assert(ring1 && ring2 && fullBody && petGear, 'all seeded gear must appear in ItemsList');
            ring1Id = ring1.objectId;
            ring2Id = ring2.objectId;

            // 1. Drop +7 weapon -> pickup -> verify enchant preserved
            {
                const seq = c1.seq;
                sendDropItem(c1, dropSword.objectId, 1, c1.actorLoc);
                const spawned = await waitPacket(
                    c1,
                    (p) => p.seq > seq && p.opcode === 0x0b && p.body.length >= 21 && p.body.readUInt32LE(5) === 1,
                    5000,
                    'SpawnItem(0x0b)'
                );
                const groundId = spawned.body.readUInt32LE(1);
                const dropLoc = {
                    locX: spawned.body.readInt32LE(9),
                    locY: spawned.body.readInt32LE(13),
                    locZ: spawned.body.readInt32LE(17)
                };
                const pickSeq = c1.seq;
                sendAction(c1, groundId, dropLoc, 0);
                await waitPacket(c1, (p) => p.seq > pickSeq && p.opcode === 0x1b, 5000, 'ItemsList after pickup');
                inv1 = await fetchItems(c1);
                const postDropSwords = inv1.filter((it) => it.selfId === 1 && it.enchant === 7);
                assert.equal(postDropSwords.length, 2, 'picked-up sword must preserve +7 enchant');
            }

            // 2. UseItem unequips worn ring (no paired-slot dup), then equip both rings
            {
                let seq = c1.seq;
                c1.useItem(ring1Id);
                await waitPacket(c1, (p) => p.seq > seq && p.opcode === 0x1b, 5000, 'ItemsList equip ring1');
                inv1 = await fetchItems(c1);
                let r1 = inv1.find((it) => it.objectId === ring1Id);
                assert.equal(r1.equipped, 1);
                assert.equal(r1.bodyPart, 0x10);

                seq = c1.seq;
                c1.useItem(ring1Id);
                await waitPacket(c1, (p) => p.seq > seq && p.opcode === 0x1b, 5000, 'ItemsList unequip ring1');
                inv1 = await fetchItems(c1);
                r1 = inv1.find((it) => it.objectId === ring1Id);
                assert.equal(r1.equipped, 0, 'UseItem on worn ring must unequip it');

                seq = c1.seq;
                c1.useItem(ring1Id);
                await waitPacket(c1, (p) => p.seq > seq && p.opcode === 0x1b, 5000, 'ItemsList re-equip ring1');
                seq = c1.seq;
                c1.useItem(ring2Id);
                await waitPacket(c1, (p) => p.seq > seq && p.opcode === 0x1b, 5000, 'ItemsList equip ring2');
                inv1 = await fetchItems(c1);
                r1 = inv1.find((it) => it.objectId === ring1Id);
                const r2 = inv1.find((it) => it.objectId === ring2Id);
                assert.equal(r1.equipped, 1);
                assert.equal(r1.bodyPart, 0x10);
                assert.equal(r2.equipped, 1);
                assert.equal(r2.bodyPart, 0x20);
            }

            // 3. Live P2P PrivateStoreSell + canonical C4 bodyPart bitmasks (0x9a / 0x9b)
            {
                const seq9a = c1.seq;
                sendPrivateStoreManageSell(c1);
                const pkt9a = await waitPacket(c1, (p) => p.seq > seq9a && p.opcode === 0x9a, 5000, 'PrivateStoreManageListSell(0x9a)');
                const manage = parsePrivateStoreManageListSell(pkt9a.body);
                assert.equal(manage.available.find((x) => x.objectId === storeSwordId)?.bodyPart, 0x80);
                assert.equal(manage.available.find((x) => x.objectId === fullBody.objectId)?.bodyPart, 0x8000);
                assert.equal(manage.available.find((x) => x.objectId === petGear.objectId)?.bodyPart, 0x20000);

                const pubSeq = c1.seq;
                sendPrivateStoreListSell(c1, false, [{ objectId: storeSwordId, count: 1, price: 5000 }]);
                await waitPacket(
                    c1,
                    (p) => p.seq > pubSeq && p.opcode === 0x9c && p.body.length >= 5 && p.body.readUInt32LE(1) === c1.actorId,
                    5000,
                    'PrivateStoreMsg(0x9c) for seller'
                );

                const selSeq = c2.seq;
                sendAction(c2, c1.actorId, c2.actorLoc, 0);
                const firstClick = await waitPacket(
                    c2,
                    (p) => p.seq > selSeq && (p.opcode === 0x29 || p.opcode === 0xa6 || p.opcode === 0x9b),
                    5000,
                    'TargetSelected(seller)'
                );
                let pkt9b = firstClick.opcode === 0x9b ? firstClick : null;
                if (!pkt9b) {
                    const openSeq = c2.seq;
                    sendAction(c2, c1.actorId, c2.actorLoc, 0);
                    pkt9b = await waitPacket(
                        c2,
                        (p) => p.seq > openSeq && p.opcode === 0x9b && p.body.length >= 5 && p.body.readUInt32LE(1) === c1.actorId,
                        5000,
                        'PrivateStoreListSell(0x9b)'
                    );
                }
                const storeList = parsePrivateStoreListSell(pkt9b.body);
                assert.equal(storeList.sellerId, c1.actorId);
                assert.equal(storeList.items.length, 1);
                assert.equal(storeList.items[0].bodyPart, 0x80);
                assert.equal(storeList.items[0].enchant, 7);

                const sellerAdenaBefore = countSelfId(await fetchItems(c1), 57);
                const buyerAdenaBefore = countSelfId(await fetchItems(c2), 57);

                const sellerBuySeq = c1.seq;
                const buyerBuySeq = c2.seq;
                sendPrivateStoreBuy(c2, c1.actorId, [{ objectId: storeSwordId, amount: 1, price: 5000 }]);
                await Promise.all([
                    waitPacket(c1, (p) => p.seq > sellerBuySeq && p.opcode === 0x1b, 5000, 'ItemsList seller after P2P buy'),
                    waitPacket(c2, (p) => p.seq > buyerBuySeq && p.opcode === 0x1b, 5000, 'ItemsList buyer after P2P buy')
                ]);

                inv1 = await fetchItems(c1);
                const inv2 = await fetchItems(c2);
                const boughtSword = inv2.find((x) => x.selfId === 1 && x.enchant === 7);
                assert(boughtSword && boughtSword.amount === 1, 'buyer must receive +7 sword with amount=1');
                assert(!inv1.some((x) => x.objectId === storeSwordId), 'sold sword must be removed from seller inventory');
                assert.equal(inv1.filter((x) => x.selfId === 1 && x.enchant === 7).length, 1, 'seller must have exactly one +7 sword remaining');
                assert.equal(countSelfId(inv1, 57), sellerAdenaBefore + 5000);
                assert.equal(countSelfId(inv2, 57), buyerAdenaBefore - 5000);
                buyerAdenaExpected = buyerAdenaBefore - 5000;
            }

            // 4. Real Giran Warehouse Keeper Parman: overweight reject (SysMsg 422) & valid +5 withdraw
            {
                const whNpc = await teleportAndFindNpc(c1, PARMAN_WH);
                await talkToNpc(c1, whNpc.objectId, 'Parman');

                const openWhSeq = c1.seq;
                sendBypass(c1, 'warehouse withdraw');
                const whListPkt = await waitPacket(c1, (p) => p.seq > openWhSeq && p.opcode === 0x42, 5000, 'WareHouseWithdrawalList(0x42)');
                const wh = parseWarehouseWithdrawList(whListPkt.body);
                const arrowsRow = wh.items.find((x) => x.selfId === 17);
                const swordRow = wh.items.find((x) => x.selfId === 2 && x.enchant === 5);
                assert(arrowsRow && swordRow, 'warehouse must list seeded heavy arrows and +5 Long Sword');

                const overSeq = c1.seq;
                sendWarehouseWithdraw(c1, [{ objectId: arrowsRow.objectId, amount: 50000 }]);
                await waitPacket(
                    c1,
                    (p) => p.seq > overSeq && p.opcode === 0x64 && parseSystemMessage(p).msgId === 422,
                    5000,
                    'SystemMessage(422)'
                );
                inv1 = await fetchItems(c1);
                assert(!inv1.some((x) => x.selfId === 17), 'overweight arrows must not enter inventory');

                const okSeq = c1.seq;
                sendWarehouseWithdraw(c1, [{ objectId: swordRow.objectId, amount: 1 }]);
                await waitPacket(c1, (p) => p.seq > okSeq && p.opcode === 0x1b, 5000, 'ItemsList after warehouse withdraw');
                inv1 = await fetchItems(c1);
                assert(inv1.some((x) => x.selfId === 2 && x.enchant === 5), '+5 Long Sword must enter inventory');
            }

            // 5. Real Giran Grocer Helvetia: SellList/PurchaseList bodyPart + Purchase->Restart session reset
            {
                const shopNpc = await teleportAndFindNpc(c1, HELVETIA_SHOP);
                await talkToNpc(c1, shopNpc.objectId, 'Helvetia');

                const sellSeq = c1.seq;
                sendBypass(c1, 'sell-shop');
                const sellPkt = await waitPacket(c1, (p) => p.seq > sellSeq && p.opcode === 0x10, 5000, 'SellList(0x10)');
                const sell = parseSellList(sellPkt.body);
                assert.equal(sell.items.find((x) => x.objectId === fullBody.objectId)?.bodyPart, 0x8000);
                assert.equal(sell.items.find((x) => x.objectId === petGear.objectId)?.bodyPart, 0x20000);

                await talkToNpc(c1, shopNpc.objectId, 'Helvetia re-talk');
                const buyListSeq = c1.seq;
                sendBypass(c1, 'buy-shop npc');
                const buyPkt = await waitPacket(c1, (p) => p.seq > buyListSeq && p.opcode === 0x11, 5000, 'PurchaseList(0x11)');
                const buyList = parsePurchaseList(buyPkt.body);
                assert(buyList.items.length > 0, 'NPC BuyList must be populated');
                for (const item of buyList.items) {
                    assert(item.bodyPart === 0 || item.bodyPart >= 2, `item ${item.selfId} must not emit broken 2**0=1 bodyPart`);
                }

                const targetOffer = buyList.items[0];
                boughtNpcSelfId = targetOffer.selfId;
                const invBeforeBuy = await fetchItems(c1);
                const qtyBeforeBuy = countSelfId(invBeforeBuy, boughtNpcSelfId);
                const adenaBeforeBuy = countSelfId(invBeforeBuy, 57);

                const rSeq = c1.seq;
                sendPurchase(c1, buyList.listId, [{ selfId: boughtNpcSelfId, amount: 1 }]);
                sendRestart(c1);
                const restartPkt = await waitPacket(c1, (p) => p.seq > rSeq && p.opcode === 0x5f, 5000, 'Restart(0x5f)');
                await waitPacket(
                    c1,
                    (p) => p.seq > restartPkt.seq && p.opcode === 0x13,
                    5000,
                    'CharSelectInfo(0x13) after Restart'
                );

                await c1.enterWorld({ slot: char1.slot });
                const invAfterRestart = await fetchItems(c1);
                boughtNpcQtyExpected = qtyBeforeBuy + 1;
                sellerAdenaExpected = adenaBeforeBuy - targetOffer.price;
                assert.equal(
                    countSelfId(invAfterRestart, boughtNpcSelfId),
                    boughtNpcQtyExpected,
                    'in-flight Purchase must complete and persist across Restart'
                );
                assert.equal(
                    countSelfId(invAfterRestart, 57),
                    sellerAdenaExpected,
                    'Adena deduction for in-flight Purchase must match offer price'
                );

                const staleSeq = c1.seq;
                sendPurchase(c1, buyList.listId, [{ selfId: boughtNpcSelfId, amount: 1 }]);
                await waitPacket(c1, (p) => p.seq > staleSeq && p.opcode === 0x25, 5000, 'ActionFailed(0x25) stale shop');
                const invAfterStale = await fetchItems(c1);
                assert.equal(
                    countSelfId(invAfterStale, boughtNpcSelfId),
                    boughtNpcQtyExpected,
                    'stale shop listId must not award extra stack units after Restart'
                );
                assert.equal(
                    countSelfId(invAfterStale, 57),
                    sellerAdenaExpected,
                    'stale shop listId must not deduct Adena after Restart'
                );
            }

            await c1.logoutAndClose({ timeoutMs: 6000 });
            await c2.logoutAndClose({ timeoutMs: 6000 });
            server.assertCleanLogs();
        } finally {
            c1?.close();
            c2?.close();
        }

        // ============================================================
        // Phase 2: Real SIGTERM graceful restart -> verify SQLite persistence
        // ============================================================
        await server.stop({ expectClean: true });
        server = null;

        server = new IsolatedNodeL2({ label: 'boot-2-restart', dbPath, iniDir: tmpRoot, emptyGeodataDir });
        await server.start();

        let rc1 = null;
        let rc2 = null;
        try {
            const r1 = await loginClient(server.gamePort, 'headless_1', char1.slot);
            rc1 = r1.client;
            const r2 = await loginClient(server.gamePort, 'headless_2', char2.slot);
            rc2 = r2.client;
            const inv1 = r1.items;
            const inv2 = r2.items;

            assert.equal(
                inv1.filter((x) => x.selfId === 1 && x.enchant === 7).length,
                1,
                'seller must have exactly one persisted +7 sword after drop/pickup and P2P sale'
            );
            assert(!inv1.some((x) => x.objectId === storeSwordId), 'sold sword must remain absent from seller after restart');
            assert(inv2.some((x) => x.selfId === 1 && x.enchant === 7 && x.amount === 1), 'P2P-bought +7 sword must survive restart');
            assert.equal(countSelfId(inv2, 57), buyerAdenaExpected, 'buyer Adena must survive restart');
            assert.equal(countSelfId(inv1, 57), sellerAdenaExpected, 'seller Adena must survive restart');
            assert.equal(countSelfId(inv1, boughtNpcSelfId), boughtNpcQtyExpected, 'NPC-purchased item must survive restart');

            const persistedR1 = inv1.find((x) => x.objectId === ring1Id);
            const persistedR2 = inv1.find((x) => x.objectId === ring2Id);
            assert(persistedR1 && persistedR1.equipped === 1 && persistedR1.bodyPart === 0x10, 'ring1 must persist in slot 4 (0x10)');
            assert(persistedR2 && persistedR2.equipped === 1 && persistedR2.bodyPart === 0x20, 'ring2 must persist in slot 5 (0x20)');

            const seq = rc1.seq;
            rc1.useItem(ring1Id);
            await waitPacket(rc1, (p) => p.seq > seq && p.opcode === 0x1b, 5000, 'ItemsList post-restart ring1 unequip');
            const postUnequip = await fetchItems(rc1);
            assert.equal(postUnequip.find((x) => x.objectId === ring1Id)?.equipped, 0, 'post-restart UseItem must unequip ring1');
            assert.equal(postUnequip.find((x) => x.objectId === ring2Id)?.equipped, 1, 'ring2 must remain equipped');

            assert(inv1.some((x) => x.selfId === 2 && x.enchant === 5), 'withdrawn +5 Long Sword must survive restart');
            const db = new DatabaseSync(dbPath, { readOnly: true });
            try {
                db.exec('PRAGMA busy_timeout = 5000');
                const whArrow = db.prepare('SELECT amount FROM account_warehouse_items WHERE accountName = ? AND selfId = 17').get('headless_1');
                assert.equal(whArrow?.amount, 50000, 'rejected overweight arrows must stay intact in account_warehouse_items');
                const whSword = db.prepare('SELECT COUNT(*) AS n FROM account_warehouse_items WHERE accountName = ? AND selfId = 2').get('headless_1');
                assert.equal(whSword.n, 0, 'withdrawn +5 Long Sword must be removed from account_warehouse_items');
                const badNonStack = db.prepare(
                    'SELECT COUNT(*) AS n FROM items WHERE characterId IN (?, ?) AND selfId IN (1, 2, 356, 875, 881, 2505) AND amount != 1'
                ).get(char1.id, char2.id);
                assert.equal(badNonStack.n, 0, 'zero non-stackable items may have amount != 1');
            } finally {
                db.close();
            }

            await rc1.logoutAndClose({ timeoutMs: 6000 });
            await rc2.logoutAndClose({ timeoutMs: 6000 });
            server.assertCleanLogs();
        } finally {
            rc1?.close();
            rc2?.close();
        }

        await server.stop({ expectClean: true });
        server = null;
        console.log('Player item live-TCP + SIGTERM restart smoke test passed');
    } finally {
        process.removeListener('SIGINT', cleanupOnSignal);
        process.removeListener('SIGTERM', cleanupOnSignal);
        if (server) await server.stop({ expectClean: false }).catch(() => {});
        fs.rmSync(tmpRoot, { recursive: true, force: true });
    }
}

main().catch((err) => {
    console.error(err);
    process.exit(1);
});
