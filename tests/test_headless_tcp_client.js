'use strict';

const assert = require('node:assert/strict');
const { spawn, spawnSync } = require('node:child_process');
const EventEmitter = require('node:events');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');
require('../src/Global');
const SendPacket = invoke('Packet/Send');
const Frame = invoke('Packet/Frame');
const ServerResponse = invoke('GameServer/Network/Response');
const {
    TcpPlayerClient,
    parseItemsList,
    parseSystemMessage,
    parseUserInfoHeader,
    parseCharInfoHeader,
    parseNpcInfoHeader,
    parseCliArgs,
    parseRawArgs,
    validateCommand,
    summarizePacket,
    npcHtml,
    bypasses,
    carries,
    objectIdAt
} = require('../scripts/headless-tcp-client');

function buildMockItemsList(items, popup = 0) {
    const packet = new SendPacket(0x1b).writeH(popup).writeH(items.length);
    for (const item of items) {
        packet
            .writeH(item.class1 || 0)
            .writeD(item.objectId)
            .writeD(item.selfId)
            .writeD(item.amount ?? 1)
            .writeH(item.class2 || 0)
            .writeH(0)
            .writeH(item.equipped ? 1 : 0)
            .writeD(item.bodyPart || 0)
            .writeH(item.enchant || 0)
            .writeH(0);
    }
    return packet.fetchBuffer();
}

function buildMockUserInfo({ locX, locY, locZ, boatId = 0, objectId = 2000246, name = 'headless-char-1' }) {
    return new SendPacket(0x04)
        .writeD(locX)
        .writeD(locY)
        .writeD(locZ)
        .writeD(boatId)
        .writeD(objectId)
        .writeS(name)
        .fetchBuffer();
}

function buildMockCharInfo({ locX, locY, locZ, boatId = 0, objectId = 2000999, name = 'AllyBot' }) {
    return new SendPacket(0x03)
        .writeD(locX)
        .writeD(locY)
        .writeD(locZ)
        .writeD(boatId)
        .writeD(objectId)
        .writeS(name)
        .fetchBuffer();
}

function buildMockNpcInfo({ objectId = 1032887, dispSelfId = 1010410, attackable = 1, locX = 72192, locY = 125424, locZ = -3657, name = 'Road Scavenger Leader' }) {
    const packet = new SendPacket(0x16)
        .writeD(objectId)
        .writeD(dispSelfId)
        .writeD(attackable)
        .writeD(locX)
        .writeD(locY)
        .writeD(locZ);
    for (let i = 0; i < 12; i++) packet.writeD(0);
    for (let i = 0; i < 4; i++) packet.writeF(1.0);
    for (let i = 0; i < 3; i++) packet.writeD(0);
    for (let i = 0; i < 5; i++) packet.writeC(0);
    packet.writeS(name).writeS('');
    return packet.fetchBuffer();
}

function withTcpServer(onSocket) {
    const server = net.createServer(onSocket);
    return new Promise((resolve) => {
        server.listen(0, '127.0.0.1', () => resolve(server));
    });
}

(async () => {
    // 1. Login handshake, UserInfo actor tracking & foreign-UserInfo guard, TeleportToLocation tracking,
    //    coalesced + split deframing, unsigned WireD items, walk/action/attack/skillUse/appeared/autoShot/purchase,
    //    0xfe extended opcodes, UseItem/Enchant race, and graceful logoutAndClose.
    const observedMoves = [];
    const observedActions = [];
    const observedAttacks = [];
    const observedSkills = [];
    const observedAutoShots = [];
    const observedPurchases = [];
    let sawAppeared = false;
    let sawLogout = false;
    const server = await withTcpServer((socket) => {
        let rx = Buffer.alloc(0);
        let enchantAttempt = 0;
        let currentEnchant = 3;
        socket.on('data', (chunk) => {
            rx = Buffer.concat([rx, chunk]);
            while (rx.length >= 2) {
                const len = rx.readUInt16LE(0);
                if (len < 2 || rx.length < len) break;
                const body = Buffer.from(rx.subarray(2, len));
                rx = rx.subarray(len);
                const opcode = body[0];

                if (opcode === 0x00) {
                    socket.write(Frame.frame(new SendPacket(0x00).writeC(1).writeD(0).writeD(0).fetchBuffer()));
                } else if (opcode === 0x08) {
                    socket.write(Frame.frame(new SendPacket(0x13).writeD(1).fetchBuffer()));
                } else if (opcode === 0x0b) {
                    let end = 1;
                    while (end + 1 < body.length && !(body[end] === 0 && body[end + 1] === 0)) end += 2;
                    const charName = body.toString('ucs2', 1, end);
                    if (charName === 'TakenName') {
                        socket.write(Frame.frame(ServerResponse.charCreateFail(2)));
                    } else {
                        socket.write(Frame.frame(new SendPacket(0x19).writeD(1).fetchBuffer()));
                    }
                } else if (opcode === 0x0d) {
                    socket.write(Frame.frame(new SendPacket(0x15).writeS('headless-char-1').fetchBuffer()));
                } else if (opcode === 0x03) {
                    const userInfo = Frame.frame(buildMockUserInfo({
                        locX: -14220,
                        locY: 123540,
                        locZ: -3120,
                        boatId: 0,
                        objectId: 2000246,
                        name: 'headless-char-1'
                    }));
                    const itemsList = Frame.frame(buildMockItemsList([
                        { objectId: 4113684, selfId: 955, amount: 2600993176, enchant: 0 },
                        { objectId: 0x80000001, selfId: 2499, amount: 1, enchant: 32767, bodyPart: 0x80000000 }
                    ]));
                    const splitAt = Math.floor(itemsList.length / 2);
                    socket.write(Buffer.concat([userInfo, itemsList.subarray(0, splitAt)]));
                    setTimeout(() => {
                        if (!socket.destroyed) socket.write(itemsList.subarray(splitAt));
                    }, 15);
                } else if (opcode === 0x01) {
                    observedMoves.push({
                        to: { locX: body.readInt32LE(1), locY: body.readInt32LE(5), locZ: body.readInt32LE(9) },
                        from: { locX: body.readInt32LE(13), locY: body.readInt32LE(17), locZ: body.readInt32LE(21) }
                    });
                    socket.write(Frame.frame(new SendPacket(0x01).writeD(2000246).fetchBuffer()));
                } else if (opcode === 0x04) {
                    observedActions.push({
                        objectId: body.readUInt32LE(1),
                        locX: body.readInt32LE(5),
                        locY: body.readInt32LE(9),
                        locZ: body.readInt32LE(13),
                        shift: body[17]
                    });
                } else if (opcode === 0x0a) {
                    observedAttacks.push({
                        objectId: body.readUInt32LE(1),
                        locX: body.readInt32LE(5),
                        locY: body.readInt32LE(9),
                        locZ: body.readInt32LE(13),
                        shift: body[17]
                    });
                } else if (opcode === 0x2f) {
                    observedSkills.push({
                        skillId: body.readUInt32LE(1),
                        ctrl: body.readInt32LE(5),
                        shift: body[9]
                    });
                } else if (opcode === 0x30) {
                    sawAppeared = true;
                    // Send foreign UserInfo (must be ignored by actorId/actorLoc), foreign teleport (must be ignored),
                    // then own TeleportToLocation (must update actorLoc).
                    const foreignUi = Frame.frame(buildMockUserInfo({
                        locX: 1, locY: 2, locZ: 3, objectId: 9999999, name: 'Stranger'
                    }));
                    const foreignTp = Frame.frame(ServerResponse.teleportToLocation(9999999, { locX: 9, locY: 9, locZ: 9, head: 0 }));
                    const ownTp = Frame.frame(ServerResponse.teleportToLocation(2000246, { locX: 84000, locY: 202824, locZ: -3600, head: 0 }));
                    socket.write(Buffer.concat([foreignUi, foreignTp, ownTp]));
                } else if (opcode === 0xd0) {
                    observedAutoShots.push({
                        sub: body.readUInt16LE(1),
                        selfId: body.readUInt32LE(3),
                        enabled: body.readInt32LE(7)
                    });
                    socket.write(Frame.frame(new SendPacket(0xfe).writeH(0x12).writeD(body.readUInt32LE(3)).writeD(body.readInt32LE(7)).fetchBuffer()));
                } else if (opcode === 0x1f) {
                    const listId = body.readUInt32LE(1);
                    const count = body.readUInt32LE(5);
                    const pairs = [];
                    for (let i = 0, o = 9; i < count; i++, o += 8) {
                        pairs.push([body.readUInt32LE(o), body.readUInt32LE(o + 4)]);
                    }
                    observedPurchases.push({ listId, pairs });
                } else if (opcode === 0x09) {
                    sawLogout = true;
                    socket.write(Frame.frame(new SendPacket(0x7e).fetchBuffer()));
                } else if (opcode === 0x0f) {
                    const exMax = Frame.frame(new SendPacket(0xfe).writeH(0x2e).writeD(80).fetchBuffer());
                    const exShot = Frame.frame(new SendPacket(0xfe).writeH(0x12).writeD(1463).writeD(1).fetchBuffer());
                    const exUnknown = Frame.frame(new SendPacket(0xfe).writeH(0x99).writeD(1).fetchBuffer());
                    socket.write(Buffer.concat([exMax, exShot, exUnknown]));
                } else if (opcode === 0x38) {
                    socket.write(Frame.frame(new SendPacket(0x4a).writeD(2000246).writeD(0).writeS('headless-char-1').writeS('hello world').fetchBuffer()));
                } else if (opcode === 0x21) {
                    const html = '<html><a action="bypass -h admin_help">Admin</a><a action="bypass -h npc_5_Chat 1">Go</a></html>';
                    socket.write(Frame.frame(new SendPacket(0x0f).writeD(5).writeS(html).writeD(0).fetchBuffer()));
                } else if (opcode === 0x14) {
                    // Simulate real server UseItem: ChooseInventoryItem first, then trailing UserInfo + pre-enchant ItemsList.
                    socket.write(Frame.frame(new SendPacket(0x6f).writeD(955).fetchBuffer()));
                    const staleEnchant = currentEnchant;
                    setTimeout(() => {
                        if (socket.destroyed) return;
                        const ui = Frame.frame(buildMockUserInfo({
                            locX: -14220, locY: 123540, locZ: -3120, objectId: 2000246, name: 'headless-char-1'
                        }));
                        const staleItems = Frame.frame(buildMockItemsList([
                            { objectId: 4113683, selfId: 2499, amount: 1, enchant: staleEnchant, bodyPart: 128 }
                        ]));
                        socket.write(Buffer.concat([ui, staleItems]));
                    }, 10);
                } else if (opcode === 0x58) {
                    enchantAttempt += 1;
                    const attempt = enchantAttempt;
                    setTimeout(() => {
                        if (socket.destroyed) return;
                        if (attempt === 1) {
                            const oldLevel = currentEnchant;
                            currentEnchant += 1;
                            const sys = Frame.frame(ServerResponse.consoleText(63, [
                                { kind: 1, value: oldLevel },
                                { kind: 3, value: 2499 }
                            ]));
                            const res = Frame.frame(new SendPacket(0x81).writeD(0).fetchBuffer());
                            const items = Frame.frame(buildMockItemsList([
                                { objectId: 4113683, selfId: 2499, amount: 1, enchant: currentEnchant, bodyPart: 128 }
                            ]));
                            socket.write(Buffer.concat([sys, res, items]));
                        } else {
                            socket.write(Frame.frame(new SendPacket(0x81).writeD(2).fetchBuffer()));
                        }
                    }, 30);
                }
            }
        });
    });

    try {
        const { port } = server.address();
        const client = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: 2000 });
        try {
            const session = await client.login({ account: 'headless_1', slot: 0 });
            assert.equal(session.actorId, 2000246);
            assert.equal(session.actorName, 'headless-char-1');
            assert.deepEqual(session.loc, { locX: -14220, locY: 123540, locZ: -3120 });
            assert.equal(session.inventory.items.length, 2);

            const scroll = session.inventory.items.find((item) => item.objectId === 4113684);
            assert.equal(scroll.amount, 2600993176);

            const sword = session.inventory.items.find((item) => item.objectId === 0x80000001);
            assert.equal(sword.selfId, 2499);
            assert.equal(sword.bodyPart, 0x80000000);
            assert.equal(sword.enchant, 32767);

            assert.throws(() => client.send({ buffer: Buffer.alloc(70000, 0x38) }), RangeError);
            assert.throws(() => client.send(Buffer.alloc(0)), TypeError);
            assert.throws(() => client.send(null), TypeError);
            assert.throws(() => client.sendRaw(0x100), RangeError);
            assert.throws(() => client.purchase(0, []), /non-empty items/);
            assert.throws(() => client.purchase(-1, [[57, 1]]), RangeError);
            assert.throws(() => client.purchase(0, [[0, 1]]), RangeError);
            assert.throws(() => client.purchase(0, [[57, 0]]), RangeError);

            // Raw Buffer send() must frame the exact slice, not Buffer.prototype.buffer (8 KB slab).
            const rawBufSeq = client.seq;
            client.send(Buffer.from([0x0f]));
            await client.packet('ExStorageMaxCount', { sinceSeq: rawBufSeq });

            // createChar success & fast CharCreateFail rejection without waiting for timeout.
            const created = await client.createChar({ name: 'NewHero', race: 0, sex: 0, classId: 10 });
            assert.deepEqual(created, { ok: true, name: 'NewHero', classId: 10 });
            await assert.rejects(client.createChar({ name: 'TakenName' }), /NAME_ALREADY_EXISTS/);

            // Walk / action / attack default to tracked actorLoc from UserInfo.
            const moveSeq = client.seq;
            client.walk({ locX: -14000, locY: 123600, locZ: -3100 });
            await client.packet('MoveToLocation', { sinceSeq: moveSeq });
            client.action(9001);
            client.attack(9002, undefined, true);
            client.skillUse(1230, { ctrl: true, shift: false });
            client.purchase(7, [[6608, 1], { selfId: 3952, amount: 500 }]);

            const autoSeq = client.seq;
            client.autoShot(3952, true);
            const autoReply = await client.packet('AutoSoulShot', { sinceSeq: autoSeq });
            assert.equal(autoReply.subOpcode, 0x12);

            // 0xfe extended server packet naming.
            const exSeq = client.seq;
            client.requestItems();
            const exMax = await client.packet('ExStorageMaxCount', { sinceSeq: exSeq });
            const exShot = await client.packet('AutoSoulShot', { sinceSeq: exSeq });
            const exUnknown = await client.packet('Ex0x99', { sinceSeq: exSeq });
            assert.equal(exMax.subOpcode, 0x2e);
            assert.equal(exShot.subOpcode, 0x12);
            assert.equal(exUnknown.subOpcode, 0x99);

            assert.deepEqual(observedMoves, [{
                to: { locX: -14000, locY: 123600, locZ: -3100 },
                from: { locX: -14220, locY: 123540, locZ: -3120 }
            }]);
            assert.deepEqual(observedActions, [{
                objectId: 9001, locX: -14220, locY: 123540, locZ: -3120, shift: 0
            }]);
            assert.deepEqual(observedAttacks, [{
                objectId: 9002, locX: -14220, locY: 123540, locZ: -3120, shift: 1
            }]);
            assert.deepEqual(observedSkills, [{ skillId: 1230, ctrl: 1, shift: 0 }]);
            assert.deepEqual(observedAutoShots, [{ sub: 5, selfId: 3952, enabled: 1 }]);
            assert.deepEqual(observedPurchases, [{ listId: 7, pairs: [[6608, 1], [3952, 500]] }]);

            // Appeared + foreign UserInfo/Teleport + truncated null-objectId UserInfo ignored + own TeleportToLocation updates actorLoc.
            const tpSeq = client.seq;
            client.appeared();
            await client.packet('TeleportToLocation', {
                sinceSeq: tpSeq,
                match: (e) => e.body.readUInt32LE(1) === 2000246
            });
            // Truncated 13-byte UserInfo (objectId === null) must NOT overwrite actorLoc after login.
            client._onData(Frame.frame(new SendPacket(0x04).writeD(1).writeD(2).writeD(3).buffer));
            assert.equal(sawAppeared, true);
            assert.equal(client.actorId, 2000246);
            assert.equal(client.actorName, 'headless-char-1');
            assert.deepEqual(client.actorLoc, { locX: 84000, locY: 202824, locZ: -3600 });

            // Strict numeric validation rejects NaN/null/booleans/blank strings,
            // and enchant() validates targetObjectId/timeoutMs before sending 0x14 UseItem.
            assert.throws(() => client.useItem(NaN), RangeError);
            assert.throws(() => client.useItem(true), RangeError);
            assert.throws(() => client.useItem(''), RangeError);
            assert.throws(() => client.useItem(0x100000000), RangeError);
            assert.throws(() => client.sendRaw(false), RangeError);
            assert.throws(() => client.sendRaw(null), RangeError);
            assert.throws(() => client.walk({ locX: null, locY: '', locZ: false }), RangeError);
            assert.throws(() => client.walk({ locX: 9999999999, locY: 0, locZ: 0 }), RangeError);
            assert.throws(() => new TcpPlayerClient({ timeoutMs: null }), RangeError);
            assert.throws(() => new TcpPlayerClient({ port: true }), RangeError);
            const preBadEnchSeq = client.seq;
            await assert.rejects(client.enchant(4113684, NaN), RangeError);
            await assert.rejects(client.enchant(4113684, 4113683, { timeoutMs: -1 }), RangeError);
            await assert.rejects(client.createChar({ name: 'ShouldNotSend', timeoutMs: -1 }), RangeError);
            await assert.rejects(client.enterWorld({ slot: 0, timeoutMs: -1 }), RangeError);
            await assert.rejects(client.authenticate({ account: 'headless_1', timeoutMs: NaN }), RangeError);
            await new Promise((resolve) => setTimeout(resolve, 40));
            assert.equal(client.receivedAfter(preBadEnchSeq).filter((e) => (
                e.name === 'ChooseInventoryItem' || e.name === 'CharCreateSuccess'
                || e.name === 'CharSelected' || e.name === 'CipherInit'
            )).length, 0);
            await assert.rejects(client.authenticate(), /account is required/);
            await assert.rejects(client.createChar(), /character name is required/);
            await assert.rejects(client.login(), /account is required/);

            const sinceSay = client.seq;
            client.say('hello world');
            const speakEntry = await client.packet('Speak', { sinceSeq: sinceSay });
            assert.equal(objectIdAt(speakEntry, 3), 2000246);
            assert.ok(carries(speakEntry, 'hello world'));

            const sinceBypass = client.seq;
            client.bypass('admin_help');
            const htmlEntry = await client.packet('NpcHtml', { sinceSeq: sinceBypass });
            const parsedHtml = npcHtml(htmlEntry);
            assert.equal(parsedHtml.npcId, 5);
            assert.deepEqual(bypasses(parsedHtml.html), ['admin_help', 'npc_5_Chat 1']);

            // Enchant success must pick the ItemsList AFTER EnchantResult (enchant 4), ignoring UseItem's stale ItemsList (enchant 3).
            const enchantOutcome = await client.enchant(4113684, 4113683, { settleMs: 60 });
            assert.deepEqual(enchantOutcome.choose, { itemId: 955 });
            assert.deepEqual(enchantOutcome.result, { code: 0, label: 'success' });
            assert.equal(enchantOutcome.inventory.items[0].enchant, 4);
            assert.deepEqual(enchantOutcome.systemMessages, [{
                msgId: 63,
                args: [
                    { kind: 1, type: 'number', value: 3 },
                    { kind: 3, type: 'item', value: 2499 }
                ],
                text: null
            }]);
            assert.ok(client.namesSince(0).includes('EnchantResult'));

            // Enchant failure without post-result ItemsList must return inventory: null, not UseItem's stale ItemsList.
            const failOutcome = await client.enchant(4113684, 4113683, { settleMs: 60 });
            assert.deepEqual(failOutcome.result, { code: 2, label: 'fail' });
            assert.equal(failOutcome.inventory, null);

            // Graceful logoutAndClose sends 0x09, waits for LogoutSuccess, and closes cleanly.
            await client.logoutAndClose({ timeoutMs: 1000 });
            assert.equal(sawLogout, true);
            assert.equal(client.closed, true);
        } finally {
            client.close();
        }
    } finally {
        server.close();
    }

    // 2. Ring-buffer rollover: monotonic seq stays valid once received.length hits KEEP (20000).
    {
        const ringClient = new TcpPlayerClient();
        ringClient.received = Array.from({ length: 20000 }, (_, idx) => ({
            seq: idx + 1,
            name: 'Noise',
            opcode: 0xff,
            at: 1,
            buffer: Buffer.alloc(0),
            body: Buffer.alloc(0)
        }));
        ringClient.seq = 20000;
        const markSeq = ringClient.seq;
        ringClient._onData(Frame.frame(buildMockItemsList([{ objectId: 77, selfId: 57, amount: 99 }])));
        assert.equal(ringClient.received.length, 20000);
        assert.equal(ringClient.seq, 20001);
        const afterRing = ringClient.receivedAfter(markSeq);
        assert.equal(afterRing.length, 1);
        assert.equal(afterRing[0].name, 'ItemsList');
        const waited = await ringClient._waitAfterSeq('ItemsList', markSeq, 100);
        assert.equal(waited.seq, 20001);
    }

    // 3. Login fails fast on empty account / out-of-range slot without sending 0x0d.
    let sawCharSelectPacket = false;
    const emptyAcctServer = await withTcpServer((socket) => {
        let rx = Buffer.alloc(0);
        socket.on('data', (chunk) => {
            rx = Buffer.concat([rx, chunk]);
            while (rx.length >= 2) {
                const len = rx.readUInt16LE(0);
                if (len < 2 || rx.length < len) break;
                const body = Buffer.from(rx.subarray(2, len));
                rx = rx.subarray(len);
                const opcode = body[0];
                if (opcode === 0x00) socket.write(Frame.frame(new SendPacket(0x00).writeC(1).fetchBuffer()));
                else if (opcode === 0x08) socket.write(Frame.frame(new SendPacket(0x13).writeD(0).fetchBuffer()));
                else if (opcode === 0x0d) sawCharSelectPacket = true;
            }
        });
    });
    try {
        const { port } = emptyAcctServer.address();
        const emptyClient = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: 500 });
        await assert.rejects(emptyClient.login({ account: 'nobody', slot: 0 }), /character slot 0 out of range/);
        emptyClient.close();
        assert.equal(sawCharSelectPacket, false);

        const badSlotClient = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: 500 });
        await assert.rejects(badSlotClient.login({ account: 'nobody', slot: -1 }), RangeError);
        badSlotClient.close();
    } finally {
        emptyAcctServer.close();
    }

    // 4. Timeout when ItemsList never arrives, mid-login disconnect, and malformed frame sizes (< 2).
    const silentServer = await withTcpServer((socket) => {
        let rx = Buffer.alloc(0);
        socket.on('data', (chunk) => {
            rx = Buffer.concat([rx, chunk]);
            while (rx.length >= 2) {
                const len = rx.readUInt16LE(0);
                if (len < 2 || rx.length < len) break;
                const body = Buffer.from(rx.subarray(2, len));
                rx = rx.subarray(len);
                const opcode = body[0];
                if (opcode === 0x00) socket.write(Frame.frame(new SendPacket(0x00).writeC(1).fetchBuffer()));
                else if (opcode === 0x08) socket.write(Frame.frame(new SendPacket(0x13).writeD(1).fetchBuffer()));
                else if (opcode === 0x0d) socket.write(Frame.frame(new SendPacket(0x15).writeS('headless-char-1').fetchBuffer()));
                else if (opcode === 0x03) socket.write(Frame.frame(new SendPacket(0x04).writeD(1).fetchBuffer()));
            }
        });
    });

    try {
        const { port } = silentServer.address();
        const timeoutClient = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: 80 });
        await assert.rejects(timeoutClient.login({ account: 'headless_1' }), /no ItemsList from the server in 80 ms/);
        timeoutClient.close();
    } finally {
        silentServer.close();
    }

    const dropServer = await withTcpServer((socket) => {
        socket.once('data', () => socket.destroy());
    });
    try {
        const { port } = dropServer.address();
        const dropClient = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: 1000 });
        await assert.rejects(dropClient.login({ account: 'headless_1' }), /no CipherInit from the server/);
        dropClient.close();
    } finally {
        dropServer.close();
    }

    for (const badSize of [0, 1]) {
        const badFrameServer = await withTcpServer((socket) => {
            socket.once('data', () => {
                const buf = Buffer.alloc(2);
                buf.writeUInt16LE(badSize, 0);
                socket.write(buf);
            });
        });
        try {
            const { port } = badFrameServer.address();
            const badClient = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: 1000 });
            await assert.rejects(
                badClient.login({ account: 'headless_1' }),
                new RegExp(`invalid frame size ${badSize}`)
            );
            assert.equal(badClient.closeReason, `invalid_frame_size:${badSize}`);
            badClient.close();
        } finally {
            badFrameServer.close();
        }
    }

    // 5. connect() timeout, concurrent connect() coalescing, and repeated error event resilience.
    {
        const origCreateConnection = net.createConnection;
        try {
            let destroyed = false;
            net.createConnection = () => {
                const fake = new EventEmitter();
                fake.destroyed = false;
                fake.destroy = () => {
                    destroyed = true;
                    fake.destroyed = true;
                    fake.emit('close', false);
                };
                return fake;
            };
            const stalledClient = new TcpPlayerClient({ host: '127.0.0.1', port: 7777, timeoutMs: 50 });
            await assert.rejects(stalledClient.connect(), /connect timeout after 50 ms/);
            assert.equal(destroyed, true);
            assert.equal(stalledClient.closeReason, 'connect_timeout');

            // Concurrent connect() calls must wait for the actual connect event instead of resolving early.
            let connected = false;
            let fakeSocket = null;
            net.createConnection = () => {
                fakeSocket = new EventEmitter();
                fakeSocket.destroyed = false;
                fakeSocket.destroy = () => { fakeSocket.destroyed = true; };
                setTimeout(() => {
                    connected = true;
                    fakeSocket.emit('connect');
                }, 25);
                return fakeSocket;
            };
            const concurrentClient = new TcpPlayerClient({ host: '127.0.0.1', port: 7777, timeoutMs: 500 });
            const p1 = concurrentClient.connect();
            const p2 = concurrentClient.connect();
            assert.equal(p1, p2);
            await Promise.all([p1, p2]);
            assert.equal(connected, true);

            // Emitting two consecutive socket 'error' events must not throw unhandled error.
            fakeSocket.emit('error', new Error('first error'));
            fakeSocket.emit('error', new Error('second error'));
            assert.equal(concurrentClient.closed, true);
            concurrentClient.close();

            // connect(0) rejects immediately instead of hanging forever, and invalid timeouts reject.
            let zeroDestroyed = false;
            net.createConnection = () => {
                const fake = new EventEmitter();
                fake.destroyed = false;
                fake.destroy = () => { zeroDestroyed = true; fake.destroyed = true; fake.emit('close', false); };
                return fake;
            };
            const zeroClient = new TcpPlayerClient({ host: '127.0.0.1', port: 7777, timeoutMs: 500 });
            await assert.rejects(zeroClient.connect(0), /connect timeout after 0 ms/);
            assert.equal(zeroDestroyed, true);
            assert.throws(() => new TcpPlayerClient({ timeoutMs: NaN }), RangeError);
            assert.throws(() => new TcpPlayerClient({ timeoutMs: Infinity }), RangeError);
            assert.throws(() => new TcpPlayerClient({ timeoutMs: -1 }), RangeError);
            await assert.rejects(zeroClient.packet('NpcHtml', { timeoutMs: 1e12 }), RangeError);

            // close() during pending connect rejects cleanly and clears timer.
            const abortClient = new TcpPlayerClient({ host: '127.0.0.1', port: 7777, timeoutMs: 5000 });
            const abortPromise = abortClient.connect();
            abortClient.close();
            await assert.rejects(abortPromise, /connection closed/);
        } finally {
            net.createConnection = origCreateConnection;
        }
    }

    // 5b. Real TCP reconnect + ECONNREFUSED retry must NOT be poisoned by stale socket 'close' events.
    {
        let receivedOpcodes = [];
        const liveServer = await withTcpServer((socket) => {
            socket.on('data', (chunk) => {
                if (chunk.length >= 3) receivedOpcodes.push(chunk[2]);
            });
        });
        const deadServer = await withTcpServer(() => {});
        const deadPort = deadServer.address().port;
        await new Promise((resolve) => deadServer.close(resolve));
        try {
            const { port } = liveServer.address();
            const recon = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: 1000 });
            await recon.connect();
            recon.close();
            await recon.connect();
            await new Promise((resolve) => setTimeout(resolve, 40));
            assert.equal(recon.closed, false);
            assert.equal(recon.socket.destroyed, false);
            recon.send(Buffer.from([0x0f]));
            await new Promise((resolve) => setTimeout(resolve, 30));
            assert.deepEqual(receivedOpcodes, [0x0f]);
            recon.close();

            // Retry after ECONNREFUSED on deadPort -> switch to live port.
            const retry = new TcpPlayerClient({ host: '127.0.0.1', port: deadPort, timeoutMs: 1000 });
            await assert.rejects(retry.connect());
            retry.port = port;
            await retry.connect();
            await new Promise((resolve) => setTimeout(resolve, 40));
            assert.equal(retry.closed, false);
            assert.equal(retry.socket.destroyed, false);
            retry.send(Buffer.from([0x30]));
            await new Promise((resolve) => setTimeout(resolve, 30));
            assert.deepEqual(receivedOpcodes, [0x0f, 0x30]);
            retry.close();
        } finally {
            liveServer.close();
        }
    }

    // 5c. Throwing match() predicate in packet() must NOT crash _onData or leak waiters.
    {
        const predClient = new TcpPlayerClient({ timeoutMs: 500 });
        const pThrowing = predClient.packet('TeleportToLocation', {
            timeoutMs: 200,
            match: (e) => e.body.readUInt32LE(1) === 123
        });
        const pHealthy = predClient.packet('TeleportToLocation', { timeoutMs: 200 });
        // Feed truncated 3-byte TeleportToLocation frame (body = [0x28], readUInt32LE(1) throws).
        predClient._onData(Buffer.from([0x03, 0x00, 0x28]));
        await assert.rejects(pThrowing, /ERR_BUFFER_OUT_OF_BOUNDS|out of range/i);
        const healthyEntry = await pHealthy;
        assert.equal(healthyEntry.name, 'TeleportToLocation');
        assert.equal(predClient.waiters.size, 0);

        // Throwing match() on already-buffered packet must reject asynchronously, not throw synchronously.
        await assert.rejects(
            predClient.packet('TeleportToLocation', { match: () => { throw new Error('boom_buffered'); } }),
            /boom_buffered/
        );
    }

    // 6. Exported parsers & summarizePacket: ItemsList, SystemMessage, UserInfo, CharInfo, NpcInfo, CLI args.
    const bodyOnly = buildMockItemsList([{ objectId: 10, selfId: 57, amount: 2600993176, bodyPart: 0x80000000, enchant: 0 }]);
    const parsedBody = parseItemsList(bodyOnly);
    assert.equal(parsedBody.items[0].amount, 2600993176);
    assert.equal(parsedBody.items[0].bodyPart, 0x80000000);

    assert.deepEqual(parseSystemMessage(ServerResponse.systemMessage.text('Trade in progress.')), {
        msgId: 614,
        args: [{ kind: 0, type: 'text', value: 'Trade in progress.' }],
        text: 'Trade in progress.'
    });
    assert.deepEqual(parseSystemMessage(ServerResponse.systemMessage.typed(830, 'Target', { number: 3 })), {
        msgId: 830,
        args: [
            { kind: 0, type: 'text', value: 'Target' },
            { kind: 1, type: 'number', value: 3 }
        ],
        text: 'Target'
    });
    assert.deepEqual(parseSystemMessage(ServerResponse.consoleText(46, [
        { kind: 4, value: 1216, level: 2 },
        { kind: 2, value: 1020001 }
    ])), {
        msgId: 46,
        args: [
            { kind: 4, type: 'skill', id: 1216, level: 2 },
            { kind: 2, type: 'npc', value: 1020001 }
        ],
        text: null
    });
    const zoneMsg = new SendPacket(0x64).writeD(1000).writeD(1).writeD(7).writeD(-14000).writeD(123000).writeD(-3100).fetchBuffer();
    assert.deepEqual(parseSystemMessage(zoneMsg), {
        msgId: 1000,
        args: [{ kind: 7, type: 'zone', locX: -14000, locY: 123000, locZ: -3100 }],
        text: null
    });
    const truncatedMsg = new SendPacket(0x64).writeD(614).writeD(999).writeD(1).fetchBuffer();
    assert.equal(parseSystemMessage(truncatedMsg).msgId, 614);

    assert.equal(parseUserInfoHeader(Buffer.from([0x04, 1, 2, 3])), null);
    // 22-byte body has only 1 byte at name offset 21, so name must be null (not '').
    assert.equal(parseUserInfoHeader(Buffer.alloc(22, 0x41)).name, null);
    const uiBody = buildMockUserInfo({ locX: -80000, locY: 240000, locZ: -3700, boatId: 5, objectId: 42, name: 'Scout' });
    assert.deepEqual(parseUserInfoHeader(uiBody), {
        locX: -80000, locY: 240000, locZ: -3700, boatId: 5, objectId: 42, name: 'Scout'
    });
    const uiSummary = summarizePacket({ name: 'UserInfo', body: uiBody });
    assert.equal(uiSummary.name, 'UserInfo');
    assert.equal(uiSummary.actorName, 'Scout');
    assert.equal(uiSummary.objectId, 42);
    // summarizePacket handles PlayerClient-shaped entries ({ buffer } without .body).
    const uiFromBuffer = summarizePacket({ name: 'UserInfo', buffer: Frame.frame(uiBody) });
    assert.equal(uiFromBuffer.name, 'UserInfo');
    assert.equal(uiFromBuffer.actorName, 'Scout');
    assert.equal(uiFromBuffer.bytes, uiBody.length);
    const fallbackFromBuffer = summarizePacket({ name: 'MoveToLocation', buffer: Frame.frame(Buffer.from([0x01, 0, 0, 0])) });
    assert.deepEqual(fallbackFromBuffer, { name: 'MoveToLocation', bytes: 4 });

    const ciBody = buildMockCharInfo({ locX: 100, locY: -200, locZ: -300, boatId: 0, objectId: 77, name: 'AllyBot' });
    assert.deepEqual(parseCharInfoHeader(ciBody), {
        locX: 100, locY: -200, locZ: -300, boatId: 0, objectId: 77, name: 'AllyBot'
    });
    const ciSummary = summarizePacket({ name: 'CharInfo', body: ciBody });
    assert.equal(ciSummary.name, 'CharInfo');
    assert.equal(ciSummary.actorName, 'AllyBot');

    const npcBody = buildMockNpcInfo({ objectId: 1032887, dispSelfId: 1010410, attackable: 1, locX: 72192, locY: 125424, locZ: -3657, name: 'Road Scavenger Leader' });
    assert.deepEqual(parseNpcInfoHeader(npcBody), {
        objectId: 1032887, dispSelfId: 1010410, attackable: 1, locX: 72192, locY: 125424, locZ: -3657, npcName: 'Road Scavenger Leader'
    });
    const npcSummary = summarizePacket({ name: 'NpcInfo', body: npcBody });
    assert.equal(npcSummary.name, 'NpcInfo');
    assert.equal(npcSummary.npcName, 'Road Scavenger Leader');
    assert.equal(npcSummary.objectId, 1032887);

    // Cross-check parseNpcInfoHeader against the real ServerResponse.npcInfo wire builder.
    const realNpcBuf = ServerResponse.npcInfo({
        fetchId: () => 1032888,
        fetchDispSelfId: () => 1025131,
        fetchAttackable: () => 1,
        fetchLocX: () => 72192,
        fetchLocY: () => 125424,
        fetchLocZ: () => -3657,
        fetchHead: () => 0,
        fetchCollectiveCastSpd: () => 333,
        fetchCollectiveAtkSpd: () => 253,
        fetchCollectiveRunSpd: () => 160,
        fetchCollectiveWalkSpd: () => 50,
        fetchAtkSpdMultiplier: () => 1.0,
        fetchRadius: () => 16.0,
        fetchSize: () => 32.0,
        fetchWeapon: () => 0,
        fetchArmor: () => 0,
        fetchShield: () => 0,
        fetchStateRun: () => 1,
        fetchStateAttack: () => 0,
        fetchStateDead: () => 0,
        fetchStateInvisible: () => 0,
        fetchName: () => 'Road Scavenger Leader',
        fetchTitle: () => 'Raid Boss'
    });
    assert.deepEqual(parseNpcInfoHeader(realNpcBuf), {
        objectId: 1032888, dispSelfId: 1025131, attackable: 1, locX: 72192, locY: 125424, locZ: -3657, npcName: 'Road Scavenger Leader'
    });

    // summarizePacket handles both truncated and body-only NpcHtml safely.
    assert.deepEqual(summarizePacket({ name: 'NpcHtml', body: Buffer.from([0x0f, 1, 2]) }), { name: 'NpcHtml', bytes: 3 });
    const bodyOnlyHtml = new SendPacket(0x0f).writeD(9).writeS('<html><a action="bypass -h ok">OK</a></html>').writeD(0).fetchBuffer();
    const htmlSummary = summarizePacket({ name: 'NpcHtml', body: bodyOnlyHtml });
    assert.equal(htmlSummary.name, 'NpcHtml');
    assert.equal(htmlSummary.npcId, 9);
    assert.deepEqual(htmlSummary.bypasses, ['ok']);

    // Re-login and authenticate() -> createChar() -> enterWorld() on an open socket.
    {
        let enterCount = 0;
        const reloginServer = await withTcpServer((socket) => {
            let rx = Buffer.alloc(0);
            socket.on('data', (chunk) => {
                rx = Buffer.concat([rx, chunk]);
                while (rx.length >= 2) {
                    const len = rx.readUInt16LE(0);
                    if (len < 2 || rx.length < len) break;
                    const body = Buffer.from(rx.subarray(2, len));
                    rx = rx.subarray(len);
                    const op = body[0];
                    if (op === 0x00) socket.write(Frame.frame(new SendPacket(0x00).writeC(1).fetchBuffer()));
                    else if (op === 0x08) socket.write(Frame.frame(new SendPacket(0x13).writeD(enterCount === 0 ? 0 : 2).fetchBuffer()));
                    else if (op === 0x0b) socket.write(Frame.frame(new SendPacket(0x19).writeD(1).fetchBuffer()));
                    else if (op === 0x0d) socket.write(Frame.frame(new SendPacket(0x15).writeS('char').fetchBuffer()));
                    else if (op === 0x03) {
                        enterCount += 1;
                        const ui = buildMockUserInfo(enterCount === 1
                            ? { locX: 10, locY: 20, locZ: 30, objectId: 1001, name: 'First' }
                            : { locX: 40, locY: 50, locZ: 60, objectId: 2002, name: 'Second' });
                        socket.write(Buffer.concat([Frame.frame(ui), Frame.frame(buildMockItemsList([]))]));
                    }
                }
            });
        });
        try {
            const { port } = reloginServer.address();
            const relog = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: 1000 });
            try {
                const auth = await relog.authenticate({ account: 'fresh' });
                assert.equal(auth.characters.count, 0);
                await relog.createChar({ name: 'First', classId: 10 });
                const s1 = await relog.enterWorld({ slot: 0 });
                assert.equal(s1.actorId, 1001);
                assert.equal(s1.actorName, 'First');
                const s2 = await relog.login({ account: 'fresh', slot: 1 });
                assert.equal(s2.actorId, 2002);
                assert.equal(s2.actorName, 'Second');
                assert.deepEqual(s2.loc, { locX: 40, locY: 50, locZ: 60 });
            } finally {
                relog.close();
            }
        } finally {
            reloginServer.close();
        }
    }

    const parsedCli = parseCliArgs(['--account', 'headless_1', '--port', '7777', '--wait', '250', '--only', 'NpcHtml, Speak', 'move', '-14000', '123000', '-3100']);
    assert.equal(parsedCli.opts.wait, 250);
    assert.equal(parsedCli.opts.waitExplicit, true);
    assert.deepEqual([...parsedCli.opts.only], ['NpcHtml', 'Speak']);
    assert.equal(parsedCli.cmd, 'move');
    assert.deepEqual(parsedCli.args, ['-14000', '123000', '-3100']);
    // --flag=value inline syntax support.
    const inlineCli = parseCliArgs(['--account=headless_1', '--port=7777', '--only=NpcHtml,Speak', '--wait=100', '--json', 'login-check']);
    assert.equal(inlineCli.opts.account, 'headless_1');
    assert.equal(inlineCli.opts.port, 7777);
    assert.equal(inlineCli.opts.wait, 100);
    assert.equal(inlineCli.opts.json, true);
    assert.deepEqual([...inlineCli.opts.only], ['NpcHtml', 'Speak']);
    assert.throws(() => parseCliArgs(['--only', ',,,']), /missing packet names for --only/);
    assert.throws(() => parseCliArgs(['--json=true']), /unknown option/);
    assert.throws(() => parseCliArgs(['--timeout', '9999999999']), /--timeout must be between/);
    assert.throws(() => parseCliArgs(['--protocol', '9999999999']), /--protocol must be between/);
    assert.throws(() => validateCommand('move', ['9999999999', '0', '0']), /x must be between/);
    // Hyphens and -h after <command> must be passed verbatim to the command.
    const sayHyphen = parseCliArgs(['--account', 'headless_1', 'say', 'hello', '-world']);
    assert.equal(sayHyphen.help, false);
    assert.equal(sayHyphen.cmd, 'say');
    assert.deepEqual(sayHyphen.args, ['hello', '-world']);
    const bypassDashH = parseCliArgs(['--account', 'headless_1', 'bypass', '-h', 'html', 'Admin/main']);
    assert.equal(bypassDashH.help, false);
    assert.equal(bypassDashH.cmd, 'bypass');
    assert.deepEqual(bypassDashH.args, ['-h', 'html', 'Admin/main']);
    assert.equal(parseCliArgs(['--help']).help, true);
    assert.equal(parseCliArgs(['--account', 'Headless_Acc01', 'login-check']).opts.account, 'Headless_Acc01');
    assert.equal(parseCliArgs(['--account=0', 'login-check']).opts.account, '0');
    assert.throws(() => parseCliArgs(['--account']), /missing value for --account/);
    assert.throws(() => parseCliArgs(['--account', '   ']), /missing value for --account/);
    assert.throws(() => parseCliArgs(['--account', ' headless_1 ']), /would resolve to "headless_1"/);
    assert.throws(() => parseCliArgs(['--account', '\theadless_1\n']), /would resolve to "headless_1"/);
    assert.throws(() => parseCliArgs(['--account', 'headless-account-1']), /AuthLogin requires 1\.\.14 characters from \[A-Za-z0-9_\]/);
    assert.throws(() => parseCliArgs(['--account', 'a'.repeat(15)]), /AuthLogin requires 1\.\.14 characters from \[A-Za-z0-9_\]/);
    assert.throws(() => parseCliArgs(['--account', '!!!']), /AuthLogin requires 1\.\.14 characters from \[A-Za-z0-9_\]/);
    assert.throws(() => parseCliArgs(['--account', '\0abc']), /AuthLogin requires 1\.\.14 characters from \[A-Za-z0-9_\]/);
    assert.throws(() => parseCliArgs(['--account', 'abc\0' + 'x'.repeat(20)]), /would resolve to "abc"/);
    assert.throws(() => parseCliArgs(['--account=---']), /AuthLogin requires 1\.\.14 characters from \[A-Za-z0-9_\]/);
    assert.throws(() => parseCliArgs(['--account=--foo']), /would resolve to "foo"/);
    assert.throws(() => parseCliArgs(['--account=-h']), /would resolve to "h"/);
    assert.throws(() => parseCliArgs(['--account', 'foo-bar']), /would resolve to "foobar"/);
    assert.throws(() => parseCliArgs(['--account', 'user name']), /would resolve to "username"/);
    assert.throws(() => parseCliArgs(['--host', '   ']), /missing value for --host/);
    assert.throws(() => parseCliArgs(['--account', '--port', '7777']), /missing value for --account/);
    assert.throws(() => parseCliArgs(['--port', 'abc']), /invalid integer for --port/);
    assert.throws(() => parseCliArgs(['--port', '70000']), /--port must be between 1 and 65535/);
    assert.throws(() => parseCliArgs(['--wait', '-1']), /--wait must be between 0/);
    assert.throws(() => parseCliArgs(['--bogus', '1']), /unknown option: --bogus/);

    assert.deepEqual(parseRawArgs(['0x0f']), { opcode: 0x0f, payload: Buffer.alloc(0) });
    assert.deepEqual(parseRawArgs(['0X0f']), { opcode: 0x0f, payload: Buffer.alloc(0) });
    assert.deepEqual(parseRawArgs(['0f', '01 02 ab cd']), { opcode: 0x0f, payload: Buffer.from('0102abcd', 'hex') });
    assert.throws(() => parseRawArgs(['0x100']), /invalid raw opcode/);
    assert.throws(() => parseRawArgs(['zz']), /invalid raw opcode/);
    assert.throws(() => parseRawArgs(['0x0f', 'abc']), /invalid raw payload hex/);
    assert.throws(() => parseRawArgs(['0x0f', '1', '2']), /invalid raw payload hex/);
    assert.throws(() => parseRawArgs(['0x0f', 'zzzz']), /invalid raw payload hex/);
    assert.throws(() => parseRawArgs(['0x38', 'aa'.repeat(65533)]), /exceeds max frame payload/);

    // 7. Requiring scripts/headless-tcp-client from outside the repo preserves process.cwd(),
    //    loads zero server runtime modules, emits zero stderr, and SendPacket.fetchBuffer() works standalone.
    const clientModulePath = path.resolve(__dirname, '..', 'scripts', 'headless-tcp-client.js');
    const tmpDir = os.tmpdir();
    const probe = spawnSync(
        process.execPath,
        [
            '-e',
            'const before = process.cwd(); const mod = require(process.argv[1]); '
            + 'if (process.cwd() !== before) throw new Error("cwd changed: " + before + " -> " + process.cwd()); '
            + 'if (typeof mod.TcpPlayerClient !== "function" || typeof mod.SendPacket !== "function") throw new Error("missing exports"); '
            + 'const pktBuf = new mod.SendPacket(0x0f).writeD(42).fetchBuffer(); '
            + 'if (!Buffer.isBuffer(pktBuf) || pktBuf[0] !== 0x0f) throw new Error("standalone fetchBuffer broken"); '
            + 'const loaded = Object.keys(require.cache); '
            + 'if (loaded.some((p) => /Database|World|Bot|Global\\.js/.test(p))) throw new Error("pulled server runtime: " + loaded.length);',
            clientModulePath
        ],
        { cwd: tmpDir, encoding: 'utf8' }
    );
    assert.equal(probe.status, 0, `standalone require failed: ${probe.stderr || probe.stdout}`);
    assert.equal(probe.stderr, '', `unexpected stderr warning on standalone require: ${probe.stderr}`);

    // CLI `nearby` removes DeleteOb entities and ignores truncated CharInfo with null objectId.
    {
        const nearbyServer = await withTcpServer((socket) => {
            let rx = Buffer.alloc(0);
            socket.on('data', (chunk) => {
                rx = Buffer.concat([rx, chunk]);
                while (rx.length >= 2) {
                    const len = rx.readUInt16LE(0);
                    if (len < 2 || rx.length < len) break;
                    const body = Buffer.from(rx.subarray(2, len));
                    rx = rx.subarray(len);
                    const op = body[0];
                    if (op === 0x00) socket.write(Frame.frame(new SendPacket(0x00).writeC(1).fetchBuffer()));
                    else if (op === 0x08) socket.write(Frame.frame(new SendPacket(0x13).writeD(1).fetchBuffer()));
                    else if (op === 0x0d) socket.write(Frame.frame(new SendPacket(0x15).writeS('headless-char-1').fetchBuffer()));
                    else if (op === 0x03) {
                        const ui = Frame.frame(buildMockUserInfo({ locX: 100, locY: 200, locZ: -300, objectId: 2000246, name: 'headless-char-1' }));
                        const il = Frame.frame(buildMockItemsList([]));
                        const ghostNpc = Frame.frame(buildMockNpcInfo({ objectId: 5001, locX: 110, locY: 200, locZ: -300, name: 'GhostMob' }));
                        const liveNpc = Frame.frame(buildMockNpcInfo({ objectId: 5002, locX: 150, locY: 200, locZ: -300, name: 'LiveMob' }));
                        const delGhost = Frame.frame(new SendPacket(0x12).writeD(5001).writeD(0).fetchBuffer());
                        const truncChar = Frame.frame(new SendPacket(0x03).writeD(120).writeD(200).writeD(-300).buffer);
                        const liveChar = Frame.frame(buildMockCharInfo({ locX: 130, locY: 200, locZ: -300, objectId: 3001, name: 'RealAlly' }));
                        socket.write(Buffer.concat([ui, il, ghostNpc, liveNpc, delGhost, truncChar, liveChar]));
                    } else if (op === 0x09) {
                        socket.write(Frame.frame(new SendPacket(0x7e).fetchBuffer()));
                    }
                }
            });
        });
        try {
            const { port } = nearbyServer.address();
            const res = await new Promise((resolve, reject) => {
                const child = spawn(
                    process.execPath,
                    [clientModulePath, `--port=${port}`, '--account=headless_1', '--wait=80', 'nearby'],
                    { cwd: tmpDir }
                );
                let stdout = '';
                let stderr = '';
                child.stdout.on('data', (d) => { stdout += d; });
                child.stderr.on('data', (d) => { stderr += d; });
                child.on('error', reject);
                child.on('close', (status) => resolve({ status, stdout, stderr }));
            });
            assert.equal(res.status, 0, `nearby CLI failed: ${res.stderr}`);
            assert.equal(res.stderr, '');
            const parsed = JSON.parse(res.stdout);
            assert.deepEqual(parsed.npcs.map((n) => n.objectId), [5002]);
            assert.deepEqual(parsed.players.map((p) => p.objectId), [3001]);
        } finally {
            nearbyServer.close();
        }
    }

    // Explicit CLI error messages on missing --account / <command>, trailing misplaced flags, and bad skill bool.
    const missingAccountProbe = spawnSync(process.execPath, [clientModulePath, 'login-check'], { cwd: tmpDir, encoding: 'utf8' });
    assert.equal(missingAccountProbe.status, 1);
    assert.match(missingAccountProbe.stderr, /missing required option --account/);

    const trailingFlagProbe = spawnSync(
        process.execPath,
        [clientModulePath, '--account', 'headless_1', 'login-check', '--json'],
        { cwd: tmpDir, encoding: 'utf8' }
    );
    assert.equal(trailingFlagProbe.status, 1);
    assert.match(trailingFlagProbe.stderr, /unexpected extra arguments for login-check/);

    const badSkillBoolProbe = spawnSync(
        process.execPath,
        [clientModulePath, '--account', 'headless_1', 'skill', '1230', 'maybe'],
        { cwd: tmpDir, encoding: 'utf8' }
    );
    assert.equal(badSkillBoolProbe.status, 1);
    assert.match(badSkillBoolProbe.stderr, /invalid boolean for ctrl/);

    const badAccountProbe = spawnSync(
        process.execPath,
        [clientModulePath, '--account=headless-account-1', 'login-check'],
        { cwd: tmpDir, encoding: 'utf8' }
    );
    assert.equal(badAccountProbe.status, 1);
    assert.match(badAccountProbe.stderr, /AuthLogin requires 1\.\.14 characters from \[A-Za-z0-9_\]/);

    // Library authenticate() still allows sending malformed account names on the wire for negative testing,
    // and appends an AuthLogin rejection hint ONLY on peer socket close when AccountName.resolve(wire) is empty.
    {
        let authMode = 'drop';
        const authDropServer = await withTcpServer((socket) => {
            let rx = Buffer.alloc(0);
            socket.on('data', (chunk) => {
                rx = Buffer.concat([rx, chunk]);
                while (rx.length >= 2) {
                    const len = rx.readUInt16LE(0);
                    if (len < 2 || rx.length < len) break;
                    const body = Buffer.from(rx.subarray(2, len));
                    rx = rx.subarray(len);
                    if (body[0] === 0x00) socket.write(Frame.frame(new SendPacket(0x00).writeC(1).fetchBuffer()));
                    else if (body[0] === 0x08) {
                        if (authMode === 'drop') socket.destroy();
                        else if (authMode === 'bad_frame') {
                            const bad = Buffer.alloc(2);
                            bad.writeUInt16LE(1, 0);
                            socket.write(bad);
                        } else if (authMode === 'ok') {
                            socket.write(Frame.frame(new SendPacket(0x13).writeD(0).fetchBuffer()));
                        }
                        // authMode === 'hang': send nothing (timeout / manual close)
                    }
                }
            });
        });
        try {
            const { port } = authDropServer.address();

            // 1. Peer close with unusable AuthLogin account (>14 / NUL-prefix) -> includes AuthLogin hint & cause.
            authMode = 'drop';
            for (const unusable of ['headless-account-1', '\0abc']) {
                const c = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: 1000 });
                try {
                    await assert.rejects(
                        c.authenticate({ account: unusable }),
                        (err) => err.message.includes(`AuthLogin rejects account ${JSON.stringify(unusable)}: requires 1..14 chars from [A-Za-z0-9_]`)
                            && err.cause instanceof Error
                    );
                } finally {
                    c.close();
                }
            }

            // 2. Peer close with valid OR sanitizable account (AuthLogin would accept 'foo-bar' as 'foobar') -> NO false rejection hint.
            for (const accepted of ['headless_1', 'foo-bar', 'abc\0' + 'x'.repeat(20)]) {
                const c = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: 1000 });
                try {
                    await assert.rejects(
                        c.authenticate({ account: accepted }),
                        (err) => /no CharSelectInfo from the server/.test(err.message)
                            && !/AuthLogin rejects account/.test(err.message)
                    );
                } finally {
                    c.close();
                }
            }

            // 3. Manual client.close(), malformed frame, and timeout must NOT blame AuthLogin even for unusable accounts.
            authMode = 'hang';
            const closeClient = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: 1000 });
            try {
                const p = closeClient.authenticate({ account: 'headless-account-1' });
                setTimeout(() => closeClient.close(), 30);
                await assert.rejects(
                    p,
                    (err) => /client_closed/.test(err.message) && !/AuthLogin rejects account/.test(err.message)
                );
            } finally {
                closeClient.close();
            }

            const timeoutAuthClient = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: 60 });
            try {
                await assert.rejects(
                    timeoutAuthClient.authenticate({ account: 'headless-account-1' }),
                    (err) => /no CharSelectInfo from the server in 60 ms/.test(err.message) && !/AuthLogin rejects account/.test(err.message)
                );
            } finally {
                timeoutAuthClient.close();
            }

            authMode = 'bad_frame';
            const badFrameAuthClient = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: 1000 });
            try {
                await assert.rejects(
                    badFrameAuthClient.authenticate({ account: 'headless-account-1' }),
                    (err) => /invalid frame size 1/.test(err.message) && !/AuthLogin rejects account/.test(err.message)
                );
            } finally {
                badFrameAuthClient.close();
            }

            // 4. Numeric account 0 is accepted by authenticate() (matching CLI --account=0).
            authMode = 'ok';
            const zeroAccClient = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: 1000 });
            try {
                const res = await zeroAccClient.authenticate({ account: 0 });
                assert.equal(res.characters.count, 0);
            } finally {
                zeroAccClient.close();
            }
        } finally {
            authDropServer.close();
        }
    }

    console.log('test_headless_tcp_client passed');
})().catch((error) => {
    console.error(error);
    process.exit(1);
});
