'use strict';

const net = require('net');
const SendPacket = require('./send');
const Frame = require('./frame');
const AccountName = require('./account-name');
const { serverPacketName } = require('./server-packet-names');
const {
    parseItemsList,
    parseEnchantResult,
    parseChooseInventoryItem,
    parseSystemMessage,
    parseUserInfoHeader,
    parseCharSelectInfo
} = require('./headless-parsers');

const KEEP = 20000;
const MIN_INT32 = -0x80000000;
const MAX_INT32 = 0x7fffffff;
const MAX_UINT32 = 0xffffffff;
const CHAR_CREATE_FAIL_REASONS = Object.freeze({
    0: 'CREATION_FAILED',
    1: 'TOO_MANY_CHARACTERS',
    2: 'NAME_ALREADY_EXISTS',
    3: '16_ENG_CHARS',
    4: 'INCORRECT_NAME'
});

function requireNumericInput(value, label) {
    if ((typeof value !== 'number' && typeof value !== 'string') || (typeof value === 'string' && value.trim() === '')) {
        throw new RangeError(`invalid ${label}: ${String(value)}`);
    }
    return Number(value);
}

function requireIntRange(value, label, min, max) {
    const num = requireNumericInput(value, label);
    if (!Number.isInteger(num) || num < min || num > max) {
        throw new RangeError(`invalid ${label} (expected integer in [${min}, ${max}]): ${value}`);
    }
    return num;
}

function requireTimeoutMs(value, label = 'timeoutMs') {
    const num = requireNumericInput(value, label);
    if (!Number.isFinite(num) || num < 0 || num > MAX_INT32) {
        throw new RangeError(`invalid ${label} (expected number in [0, ${MAX_INT32}]): ${value}`);
    }
    return Math.floor(num);
}

class TcpPlayerClient {
    constructor({ host = '127.0.0.1', port = 7777, timeoutMs = 5000 } = {}) {
        this.host = String(host || '127.0.0.1');
        this.port = requireIntRange(port, 'port', 1, 65535);
        this.timeoutMs = requireTimeoutMs(timeoutMs, 'timeoutMs');
        this.socket = null;
        this._connectPromise = null;
        this._connectTimer = null;
        this._rejectConnect = null;
        this.rxBuf = Buffer.alloc(0);
        this.received = [];
        this.seq = 0;
        this.waiters = new Set();
        this.closed = false;
        this.closeReason = null;
        this.actorLoc = { locX: 0, locY: 0, locZ: 0 };
        this.actorId = null;
        this.actorName = null;
    }

    _clearConnectState(promise = null) {
        if (this._connectTimer) {
            clearTimeout(this._connectTimer);
            this._connectTimer = null;
        }
        if (!promise || this._connectPromise === promise) {
            this._connectPromise = null;
            this._rejectConnect = null;
        }
    }

    connect(timeoutMs = this.timeoutMs) {
        if (this.socket && !this.socket.destroyed && !this.closed) {
            return this._connectPromise || Promise.resolve();
        }
        let waitMs;
        try {
            waitMs = requireTimeoutMs(timeoutMs, 'timeoutMs');
        } catch (error) {
            return Promise.reject(error);
        }
        this._clearConnectState();
        this.closed = false;
        this.closeReason = null;
        this.rxBuf = Buffer.alloc(0);
        this.actorLoc = { locX: 0, locY: 0, locZ: 0 };
        this.actorId = null;
        this.actorName = null;

        const promise = new Promise((resolve, reject) => {
            let settled = false;
            const socket = net.createConnection({ host: this.host, port: this.port });
            this.socket = socket;
            const isCurrent = () => this.socket === socket;
            const finishReject = (error) => {
                if (settled) return;
                settled = true;
                this._clearConnectState(promise);
                reject(error);
            };
            this._rejectConnect = finishReject;

            this._connectTimer = setTimeout(() => {
                if (!isCurrent() || settled) return;
                const error = new Error(`connect timeout after ${waitMs} ms (${this.host}:${this.port})`);
                this.closed = true;
                this.closeReason = 'connect_timeout';
                this.socket = null;
                this._failWaiters(error);
                finishReject(error);
                socket.destroy();
            }, waitMs);

            socket.once('connect', () => {
                if (!isCurrent() || settled) return;
                settled = true;
                this._clearConnectState(promise);
                resolve();
            });
            socket.on('data', (chunk) => {
                if (!isCurrent()) return;
                this._onData(chunk);
            });
            socket.on('error', (error) => {
                // Keep listener attached even on superseded sockets so late errors never crash Node.
                if (!isCurrent()) return;
                if (!this.closed) {
                    this.closed = true;
                    this.closeReason = `socket_error:${error.message}`;
                    this._failWaiters(error);
                }
                finishReject(error);
            });
            socket.once('close', (hadError) => {
                if (!isCurrent()) return;
                this.socket = null;
                this.closed = true;
                this.closeReason ||= hadError ? 'socket_closed_error' : 'socket_closed';
                this._failWaiters(new Error(`connection closed (${this.closeReason})`));
                finishReject(new Error(`connection closed before connect (${this.closeReason})`));
            });
        });
        this._connectPromise = promise;
        return promise;
    }

    close() {
        const rejectConnect = this._rejectConnect;
        this._clearConnectState();
        const reason = this.closeReason || 'client_closed';
        const error = new Error(`connection closed (${reason})`);
        if (!this.closed) {
            this.closed = true;
            this.closeReason = reason;
            this._failWaiters(error);
        }
        const oldSocket = this.socket;
        this.socket = null;
        if (rejectConnect) rejectConnect(error);
        if (oldSocket && !oldSocket.destroyed) {
            oldSocket.destroy();
        }
    }

    async logoutAndClose({ timeoutMs = 1500 } = {}) {
        try {
            if (this.socket && !this.socket.destroyed && !this.closed && this.actorId !== null) {
                const sinceSeq = this.seq;
                this.logout();
                await this._waitAfterSeq('LogoutSuccess', sinceSeq, timeoutMs);
            }
        } catch (_) {
            // Best-effort graceful logout; always destroy socket in finally.
        } finally {
            this.close();
        }
    }

    _failWaiters(error) {
        for (const waiter of [...this.waiters]) waiter.fail(error);
    }

    _onData(chunk) {
        this.rxBuf = this.rxBuf.length === 0 ? Buffer.from(chunk) : Buffer.concat([this.rxBuf, chunk]);
        while (!this.closed && this.rxBuf.length >= 2) {
            const size = this.rxBuf.readUInt16LE(0);
            if (size < 2) {
                const error = new Error(`invalid frame size ${size}`);
                this.rxBuf = Buffer.alloc(0);
                if (!this.closed) {
                    this.closed = true;
                    this.closeReason = `invalid_frame_size:${size}`;
                }
                const oldSocket = this.socket;
                this.socket = null;
                this._failWaiters(error);
                if (oldSocket && !oldSocket.destroyed) oldSocket.destroy();
                return;
            }
            if (this.rxBuf.length < size) break;
            const frame = Buffer.from(this.rxBuf.subarray(0, size));
            this.rxBuf = size === this.rxBuf.length ? Buffer.alloc(0) : this.rxBuf.subarray(size);
            const opcode = frame.length > 2 ? frame[2] : -1;
            const subOpcode = opcode === 0xfe && frame.length > 4 ? frame.readUInt16LE(3) : undefined;
            const named = opcode >= 0 ? serverPacketName(opcode, subOpcode) : 'empty';
            const name = named === 'Unknown' ? `0x${opcode.toString(16).padStart(2, '0')}` : named;
            const entry = {
                seq: ++this.seq,
                name,
                opcode,
                subOpcode,
                at: Date.now(),
                buffer: frame,
                body: frame.subarray(2)
            };
            if (name === 'UserInfo') {
                const info = parseUserInfoHeader(entry);
                if (info && (!this.actorId || info.objectId === this.actorId)) {
                    this.actorLoc = { locX: info.locX, locY: info.locY, locZ: info.locZ };
                    if (info.objectId) this.actorId = info.objectId;
                    if (info.name !== null) this.actorName = info.name;
                }
            } else if (name === 'TeleportToLocation' && entry.body.length >= 17) {
                const targetId = entry.body.readUInt32LE(1);
                if (this.actorId && targetId === this.actorId) {
                    this.actorLoc = {
                        locX: entry.body.readInt32LE(5),
                        locY: entry.body.readInt32LE(9),
                        locZ: entry.body.readInt32LE(13)
                    };
                }
            }
            this.received.push(entry);
            if (this.received.length > KEEP) this.received.shift();
            for (const waiter of [...this.waiters]) waiter.onPacket(entry);
        }
    }

    send(packet) {
        if (!this.socket || this.socket.destroyed || this.closed) {
            throw new Error(`cannot send on closed socket (${this.closeReason || 'not connected'})`);
        }
        const body = Buffer.isBuffer(packet) ? packet : packet?.buffer;
        if (!Buffer.isBuffer(body) || body.length < 1) {
            throw new TypeError('packet must be a non-empty Buffer or SendPacket');
        }
        if (!Frame.fits(body)) {
            throw new RangeError(`headless client packet 0x${Number(body[0]).toString(16)} of ${body.length} B does not fit a frame (${Frame.MAX_FRAME} B)`);
        }
        this.socket.write(Frame.frame(body));
    }

    sendRaw(opcode, payload = Buffer.alloc(0)) {
        const value = requireIntRange(opcode, 'raw opcode', 0, 0xff);
        this.send(Buffer.concat([Buffer.from([value]), Buffer.from(payload)]));
    }

    receivedAfter(sinceSeq = 0) {
        return this.received.filter((entry) => entry.seq > sinceSeq);
    }

    packet(nameOrNames, { since = 0, sinceSeq = 0, timeoutMs = this.timeoutMs, match = () => true } = {}) {
        let waitMs;
        try {
            waitMs = requireTimeoutMs(timeoutMs, 'timeoutMs');
        } catch (error) {
            return Promise.reject(error);
        }
        const allowed = Array.isArray(nameOrNames) ? new Set(nameOrNames) : null;
        const label = Array.isArray(nameOrNames) ? nameOrNames.join('/') : nameOrNames;
        const nameMatches = allowed ? (entry) => allowed.has(entry.name) : (entry) => entry.name === nameOrNames;
        const matches = (entry) => entry.seq > sinceSeq && entry.at >= since && nameMatches(entry) && match(entry);
        try {
            const found = this.received.find(matches);
            if (found) return Promise.resolve(found);
        } catch (error) {
            return Promise.reject(error);
        }
        if (this.closed) {
            return Promise.reject(new Error(`no ${label} from the server (disconnected: ${this.closeReason})`));
        }
        return new Promise((resolve, reject) => {
            const timer = setTimeout(() => {
                this.waiters.delete(waiter);
                reject(new Error(`no ${label} from the server in ${waitMs} ms`));
            }, waitMs);
            const waiter = {
                onPacket: (entry) => {
                    let ok = false;
                    try {
                        ok = Boolean(matches(entry));
                    } catch (error) {
                        clearTimeout(timer);
                        this.waiters.delete(waiter);
                        reject(error);
                        return;
                    }
                    if (!ok) return;
                    clearTimeout(timer);
                    this.waiters.delete(waiter);
                    resolve(entry);
                },
                fail: (error) => {
                    clearTimeout(timer);
                    this.waiters.delete(waiter);
                    reject(new Error(`no ${label} from the server (${error.message})`));
                }
            };
            this.waiters.add(waiter);
        });
    }

    namesSince(since, limit = 40) {
        return this.received.filter((entry) => entry.at >= since).slice(-limit).map((entry) => entry.name);
    }

    _waitAfterSeq(nameOrNames, sinceSeq, timeoutMs) {
        return this.packet(nameOrNames, { sinceSeq, timeoutMs });
    }

    async authenticate({ protocol = 656, account, timeoutMs = this.timeoutMs } = {}) {
        if (account === undefined || account === null || account === '') throw new Error('account is required');
        const proto = requireIntRange(protocol, 'protocol', 1, MAX_INT32);
        const waitMs = requireTimeoutMs(timeoutMs, 'timeoutMs');
        await this.connect(waitMs);

        let sinceSeq = this.seq;
        this.send(new SendPacket(0x00).writeD(proto));
        await this._waitAfterSeq('CipherInit', sinceSeq, waitMs);

        const accountName = String(account);
        sinceSeq = this.seq;
        this.send(new SendPacket(0x08).writeS(accountName).writeD(0).writeD(0));
        let charInfo;
        try {
            charInfo = await this._waitAfterSeq('CharSelectInfo', sinceSeq, waitMs);
        } catch (error) {
            const wireName = accountName.split('\0')[0];
            const peerClosed = this.closed && (
                this.closeReason === 'socket_closed'
                || this.closeReason === 'socket_closed_error'
                || String(this.closeReason || '').startsWith('socket_error:')
            );
            if (peerClosed && !AccountName.resolve(wireName)) {
                throw new Error(
                    `${error.message} (AuthLogin rejects account ${JSON.stringify(accountName)}: requires 1..${AccountName.MAX_LENGTH} chars from [A-Za-z0-9_])`,
                    { cause: error }
                );
            }
            throw error;
        }
        return { characters: parseCharSelectInfo(charInfo) };
    }

    async createChar({ name, race = 0, sex = 0, classId = 0, hair = 0, hairColor = 0, face = 0, timeoutMs = this.timeoutMs } = {}) {
        if (!name) throw new Error('character name is required');
        const waitMs = requireTimeoutMs(timeoutMs, 'timeoutMs');
        const sinceSeq = this.seq;
        const packet = new SendPacket(0x0b)
            .writeS(String(name))
            .writeD(requireIntRange(race, 'race', 0, MAX_INT32))
            .writeD(requireIntRange(sex, 'sex', 0, MAX_INT32))
            .writeD(requireIntRange(classId, 'classId', 0, MAX_INT32))
            .writeD(0).writeD(0).writeD(0).writeD(0).writeD(0).writeD(0)
            .writeD(requireIntRange(hair, 'hair', 0, MAX_INT32))
            .writeD(requireIntRange(hairColor, 'hairColor', 0, MAX_INT32))
            .writeD(requireIntRange(face, 'face', 0, MAX_INT32));
        this.send(packet);
        const reply = await this._waitAfterSeq(['CharCreateSuccess', 'CharCreateFail'], sinceSeq, waitMs);
        if (reply.name === 'CharCreateFail') {
            const code = reply.body.length >= 5 ? reply.body.readInt32LE(1) : null;
            const reason = CHAR_CREATE_FAIL_REASONS[code] || String(code);
            throw new Error(`character creation failed (${reason})`);
        }
        return { ok: true, name: String(name), classId: Number(classId) };
    }

    async enterWorld({ slot = 0, waitItems = true, timeoutMs = this.timeoutMs } = {}) {
        const slotNum = requireIntRange(slot, 'character slot', 0, MAX_INT32);
        const waitMs = requireTimeoutMs(timeoutMs, 'timeoutMs');
        let sinceSeq = this.seq;
        this.send(new SendPacket(0x0d).writeD(slotNum));
        await this._waitAfterSeq('CharSelected', sinceSeq, waitMs);

        this.actorId = null;
        this.actorName = null;
        this.actorLoc = { locX: 0, locY: 0, locZ: 0 };
        sinceSeq = this.seq;
        this.send(new SendPacket(0x03));
        await this._waitAfterSeq('UserInfo', sinceSeq, waitMs);
        const itemsEntry = waitItems ? await this._waitAfterSeq('ItemsList', sinceSeq, waitMs) : null;
        return {
            actorId: this.actorId,
            actorName: this.actorName,
            loc: { ...this.actorLoc },
            inventory: itemsEntry ? parseItemsList(itemsEntry) : null
        };
    }

    async login({ protocol = 656, account, slot = 0, waitItems = true, timeoutMs = this.timeoutMs } = {}) {
        const slotNum = requireIntRange(slot, 'character slot', 0, MAX_INT32);
        const waitMs = requireTimeoutMs(timeoutMs, 'timeoutMs');
        const { characters } = await this.authenticate({ protocol, account, timeoutMs: waitMs });
        if (slotNum >= characters.count) {
            throw new Error(`character slot ${slotNum} out of range (account "${account}" has ${characters.count} character(s))`);
        }
        const entered = await this.enterWorld({ slot: slotNum, waitItems, timeoutMs: waitMs });
        return { characters, ...entered };
    }

    say(text, kind = 0, target = null) {
        const chatKind = requireIntRange(kind, 'chat kind', 0, MAX_INT32);
        const packet = new SendPacket(0x38).writeS(String(text)).writeD(chatKind);
        if (chatKind === 2) packet.writeS(String(target || ''));
        this.send(packet);
    }

    bypass(command) {
        this.send(new SendPacket(0x21).writeS(String(command)));
    }

    useItem(objectId) {
        this.send(new SendPacket(0x14).writeD(requireIntRange(objectId, 'objectId', 1, MAX_UINT32)));
    }

    enchantItem(targetObjectId) {
        this.send(new SendPacket(0x58).writeD(requireIntRange(targetObjectId, 'targetObjectId', 1, MAX_UINT32)));
    }

    requestItems() {
        this.send(new SendPacket(0x0f));
    }

    skillUse(skillId, { ctrl = false, shift = false } = {}) {
        this.send(new SendPacket(0x2f)
            .writeD(requireIntRange(skillId, 'skillId', 1, MAX_UINT32))
            .writeD(ctrl ? 1 : 0)
            .writeC(shift ? 1 : 0));
    }

    appeared() {
        this.send(new SendPacket(0x30));
    }

    autoShot(selfId, enabled = true) {
        this.send(new SendPacket(0xd0)
            .writeH(0x05)
            .writeD(requireIntRange(selfId, 'selfId', 1, MAX_UINT32))
            .writeD(enabled ? 1 : 0));
    }

    purchase(listId, items) {
        const list = requireIntRange(listId, 'purchase listId', 0, MAX_UINT32);
        if (!Array.isArray(items) || items.length === 0) {
            throw new Error('purchase requires a non-empty items array');
        }
        const packet = new SendPacket(0x1f).writeD(list).writeD(items.length);
        for (const entry of items) {
            const selfId = requireIntRange(Array.isArray(entry) ? entry[0] : entry?.selfId, 'purchase item selfId', 1, MAX_UINT32);
            const amount = requireIntRange(Array.isArray(entry) ? entry[1] : entry?.amount, 'purchase item amount', 1, MAX_UINT32);
            packet.writeD(selfId).writeD(amount);
        }
        this.send(packet);
    }

    walk(to, from = this.actorLoc) {
        const origin = from || this.actorLoc;
        this.send(new SendPacket(0x01)
            .writeD(requireIntRange(to?.locX, 'to.locX', MIN_INT32, MAX_INT32))
            .writeD(requireIntRange(to?.locY, 'to.locY', MIN_INT32, MAX_INT32))
            .writeD(requireIntRange(to?.locZ, 'to.locZ', MIN_INT32, MAX_INT32))
            .writeD(requireIntRange(origin?.locX, 'from.locX', MIN_INT32, MAX_INT32))
            .writeD(requireIntRange(origin?.locY, 'from.locY', MIN_INT32, MAX_INT32))
            .writeD(requireIntRange(origin?.locZ, 'from.locZ', MIN_INT32, MAX_INT32)));
    }

    action(objectId, loc = this.actorLoc, shift = false) {
        const origin = loc || this.actorLoc;
        this.send(new SendPacket(0x04)
            .writeD(requireIntRange(objectId, 'objectId', 1, MAX_UINT32))
            .writeD(requireIntRange(origin?.locX, 'loc.locX', MIN_INT32, MAX_INT32))
            .writeD(requireIntRange(origin?.locY, 'loc.locY', MIN_INT32, MAX_INT32))
            .writeD(requireIntRange(origin?.locZ, 'loc.locZ', MIN_INT32, MAX_INT32))
            .writeC(shift ? 1 : 0));
    }

    attack(objectId, loc = this.actorLoc, shift = false) {
        const origin = loc || this.actorLoc;
        this.send(new SendPacket(0x0a)
            .writeD(requireIntRange(objectId, 'objectId', 1, MAX_UINT32))
            .writeD(requireIntRange(origin?.locX, 'loc.locX', MIN_INT32, MAX_INT32))
            .writeD(requireIntRange(origin?.locY, 'loc.locY', MIN_INT32, MAX_INT32))
            .writeD(requireIntRange(origin?.locZ, 'loc.locZ', MIN_INT32, MAX_INT32))
            .writeC(shift ? 1 : 0));
    }

    logout() {
        this.send(new SendPacket(0x09));
    }

    // Party requests (`RequestJoinParty` 0x29, `RequestAnswerJoinParty` 0x2a,
    // `RequestWithDrawalParty` 0x2b, `RequestOustPartyMember` 0x2c,
    // `RequestDismissParty` 0x2d).
    askForTeamUp(name, distribution = 0) {
        this.send(new SendPacket(0x29).writeS(String(name)).writeD(requireIntRange(distribution, 'distribution', MIN_INT32, MAX_INT32)));
    }

    answerForTeamUp(answer) {
        this.send(new SendPacket(0x2a).writeD(requireIntRange(answer, 'answer', MIN_INT32, MAX_INT32)));
    }

    dismissParty() {
        this.send(new SendPacket(0x2b));
    }

    oustPartyMember(name) {
        this.send(new SendPacket(0x2c).writeS(String(name)));
    }

    requestDismissParty() {
        this.send(new SendPacket(0x2d));
    }

    // Player trade (`TradeRequest` 0x15, `AddTradeItem` 0x16, `TradeDone` 0x17,
    // `AnswerTradeRequest` 0x44).
    tradeRequest(targetObjectId) {
        this.send(new SendPacket(0x15).writeD(requireIntRange(targetObjectId, 'targetObjectId', 1, MAX_INT32)));
    }

    answerTradeRequest(response) {
        this.send(new SendPacket(0x44).writeD(requireIntRange(response, 'response', MIN_INT32, MAX_INT32)));
    }

    addTradeItem(objectId, count, tradeId = 0) {
        this.send(new SendPacket(0x16)
            .writeD(requireIntRange(tradeId, 'tradeId', MIN_INT32, MAX_INT32))
            .writeD(requireIntRange(objectId, 'objectId', 1, MAX_INT32))
            .writeD(requireIntRange(count, 'count', 1, MAX_INT32)));
    }

    tradeDone(response) {
        this.send(new SendPacket(0x17).writeD(requireIntRange(response, 'response', MIN_INT32, MAX_INT32)));
    }

    async enchant(scrollObjectId, targetObjectId, { timeoutMs = this.timeoutMs, settleMs = 250 } = {}) {
        const scrollId = requireIntRange(scrollObjectId, 'scrollObjectId', 1, MAX_UINT32);
        const targetId = requireIntRange(targetObjectId, 'targetObjectId', 1, MAX_UINT32);
        const waitMs = requireTimeoutMs(timeoutMs, 'timeoutMs');
        const waitSettleMs = requireTimeoutMs(settleMs, 'settleMs');
        const chooseSeq = this.seq;
        this.useItem(scrollId);
        const choose = await this._waitAfterSeq('ChooseInventoryItem', chooseSeq, waitMs);

        const enchantSeq = this.seq;
        this.enchantItem(targetId);
        const resultEntry = await this._waitAfterSeq('EnchantResult', enchantSeq, waitMs);
        if (waitSettleMs > 0) await new Promise((resolve) => setTimeout(resolve, waitSettleMs));
        const after = this.receivedAfter(enchantSeq);
        const postItems = after.filter((entry) => entry.name === 'ItemsList' && entry.seq > resultEntry.seq);
        const itemsEntry = postItems[postItems.length - 1] || null;
        return {
            choose: parseChooseInventoryItem(choose),
            result: parseEnchantResult(resultEntry),
            results: after.filter((entry) => entry.name === 'EnchantResult').map(parseEnchantResult),
            inventory: itemsEntry ? parseItemsList(itemsEntry) : null,
            packetNames: after.map((entry) => entry.name),
            systemMessages: after.filter((entry) => entry.name === 'SystemMessage').map(parseSystemMessage)
        };
    }
}

module.exports = {
    TcpPlayerClient,
    MIN_INT32,
    MAX_INT32,
    MAX_UINT32
};
