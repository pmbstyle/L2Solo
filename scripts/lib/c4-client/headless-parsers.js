'use strict';

const { npcHtml, bypasses } = require('./inspect');

const ITEM_RECORD_BYTES = 28;

function frameBody(entryOrBuffer) {
    if (Buffer.isBuffer(entryOrBuffer)) return entryOrBuffer;
    if (Buffer.isBuffer(entryOrBuffer?.body)) return entryOrBuffer.body;
    if (Buffer.isBuffer(entryOrBuffer?.buffer)) return entryOrBuffer.buffer.subarray(2);
    return Buffer.alloc(0);
}

function readUcs2Z(buf, offset) {
    let end = offset;
    while (end + 1 < buf.length && !(buf[end] === 0 && buf[end + 1] === 0)) end += 2;
    return { value: buf.toString('ucs2', offset, end), next: Math.min(buf.length, end + 2) };
}

function parseItemsList(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    if (body.length < 5) return { popup: 0, count: 0, items: [] };
    const popup = body.readInt16LE(1);
    const count = body.readUInt16LE(3);
    const items = [];
    let offset = 5;
    for (let i = 0; i < count && offset + ITEM_RECORD_BYTES <= body.length; i++) {
        items.push({
            class1: body.readInt16LE(offset),
            objectId: body.readUInt32LE(offset + 2),
            selfId: body.readUInt32LE(offset + 6),
            amount: body.readUInt32LE(offset + 10),
            class2: body.readInt16LE(offset + 14),
            equipped: body.readInt16LE(offset + 18),
            bodyPart: body.readUInt32LE(offset + 20),
            enchant: body.readInt16LE(offset + 24)
        });
        offset += ITEM_RECORD_BYTES;
    }
    return { popup, count, items };
}

function parseEnchantResult(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    const code = body.length >= 5 ? body.readInt32LE(1) : null;
    const label = code === 0 ? 'success' : code === 1 ? 'break' : code === 2 ? 'fail' : String(code);
    return { code, label };
}

function parseChooseInventoryItem(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    return { itemId: body.length >= 5 ? body.readUInt32LE(1) : null };
}

function parseSystemMessage(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    if (body.length < 5) return { msgId: null, args: [], text: null };
    const msgId = body.readInt32LE(1);
    if (body.length < 9) return { msgId, args: [], text: null };
    const argCount = body.readUInt32LE(5);
    const args = [];
    let offset = 9;
    for (let i = 0; i < argCount && offset + 4 <= body.length; i++) {
        const kind = body.readInt32LE(offset);
        offset += 4;
        if (kind === 0) {
            if (offset + 2 > body.length) break;
            const decoded = readUcs2Z(body, offset);
            offset = decoded.next;
            args.push({ kind: 0, type: 'text', value: decoded.value });
        } else if (kind === 1) {
            if (offset + 4 > body.length) break;
            args.push({ kind: 1, type: 'number', value: body.readInt32LE(offset) });
            offset += 4;
        } else if (kind === 2) {
            if (offset + 4 > body.length) break;
            args.push({ kind: 2, type: 'npc', value: body.readUInt32LE(offset) });
            offset += 4;
        } else if (kind === 3) {
            if (offset + 4 > body.length) break;
            args.push({ kind: 3, type: 'item', value: body.readUInt32LE(offset) });
            offset += 4;
        } else if (kind === 4) {
            if (offset + 8 > body.length) break;
            args.push({
                kind: 4,
                type: 'skill',
                id: body.readUInt32LE(offset),
                level: body.readInt32LE(offset + 4)
            });
            offset += 8;
        } else if (kind === 7) {
            if (offset + 12 > body.length) break;
            args.push({
                kind: 7,
                type: 'zone',
                locX: body.readInt32LE(offset),
                locY: body.readInt32LE(offset + 4),
                locZ: body.readInt32LE(offset + 8)
            });
            offset += 12;
        } else {
            if (offset + 4 > body.length) break;
            args.push({ kind, type: 'unknown', value: body.readInt32LE(offset) });
            offset += 4;
        }
    }
    const texts = args.filter((arg) => arg.kind === 0).map((arg) => arg.value);
    return { msgId, args, text: texts.length ? texts.join(' ') : null };
}

function parseUserInfoHeader(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    if (body.length < 13) return null;
    const locX = body.readInt32LE(1);
    const locY = body.readInt32LE(5);
    const locZ = body.readInt32LE(9);
    const boatId = body.length >= 17 ? body.readUInt32LE(13) : 0;
    const objectId = body.length >= 21 ? body.readUInt32LE(17) : null;
    const name = body.length >= 23 ? readUcs2Z(body, 21).value : null;
    return { locX, locY, locZ, boatId, objectId, name };
}

function parseCharInfoHeader(entryOrBuffer) {
    // CharInfo (0x03) shares the exact leading header layout with UserInfo (0x04).
    return parseUserInfoHeader(entryOrBuffer);
}

function parseNpcInfoHeader(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    if (body.length < 25) return null;
    const objectId = body.readUInt32LE(1);
    const dispSelfId = body.readUInt32LE(5);
    const attackable = body.readInt32LE(9);
    const locX = body.readInt32LE(13);
    const locY = body.readInt32LE(17);
    const locZ = body.readInt32LE(21);
    const npcName = body.length >= 124 ? readUcs2Z(body, 122).value : null;
    return { objectId, dispSelfId, attackable, locX, locY, locZ, npcName };
}

function parseCharSelectInfo(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    const count = body.length >= 5 ? body.readInt32LE(1) : 0;
    return { count };
}

// ---------------------------------------------------------------------------
// Party window / party position / trade escrow parsers
// ---------------------------------------------------------------------------

function readPartyMember(body, offset) {
    const id = body.readInt32LE(offset);
    offset += 4;
    const name = readUcs2Z(body, offset);
    offset = name.next;
    const cp = body.readInt32LE(offset);
    const maxCp = body.readInt32LE(offset + 4);
    const hp = body.readInt32LE(offset + 8);
    const maxHp = body.readInt32LE(offset + 12);
    const mp = body.readInt32LE(offset + 16);
    const maxMp = body.readInt32LE(offset + 20);
    const level = body.readInt32LE(offset + 24);
    const classId = body.readInt32LE(offset + 28);
    const petFlag = body.readInt32LE(offset + 32);
    const petObjectId = body.readInt32LE(offset + 36);
    return {
        member: { id, name: name.value, cp, maxCp, hp, maxHp, mp, maxMp, level, classId, petFlag, petObjectId },
        next: offset + 40
    };
}

function parsePartySmallWindowAll(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    if (body.length < 13) return null;
    const leaderId = body.readInt32LE(1);
    const distribution = body.readInt32LE(5);
    const count = body.readInt32LE(9);
    const members = [];
    let offset = 13;
    for (let i = 0; i < count && offset + 8 <= body.length; i += 1) {
        const parsed = readPartyMember(body, offset);
        members.push(parsed.member);
        offset = parsed.next;
    }
    return { leaderId, distribution, count, members };
}

function parsePartySmallWindowAdd(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    if (body.length < 21) return null;
    const leaderId = body.readInt32LE(1);
    const distribution = body.readInt32LE(5);
    const parsed = readPartyMember(body, 9);
    return { leaderId, distribution, member: parsed.member };
}

function parsePartySmallWindowUpdate(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    if (body.length < 13) return null;
    const id = body.readInt32LE(1);
    const name = readUcs2Z(body, 5);
    const offset = name.next;
    if (offset + 32 > body.length) return { id, name: name.value, truncated: true };
    return {
        id,
        name: name.value,
        cp: body.readInt32LE(offset),
        maxCp: body.readInt32LE(offset + 4),
        hp: body.readInt32LE(offset + 8),
        maxHp: body.readInt32LE(offset + 12),
        mp: body.readInt32LE(offset + 16),
        maxMp: body.readInt32LE(offset + 20),
        level: body.readInt32LE(offset + 24),
        classId: body.readInt32LE(offset + 28)
    };
}

function parsePartySmallWindowDelete(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    if (body.length < 7) return null;
    const id = body.readInt32LE(1);
    const name = readUcs2Z(body, 5);
    return { id, name: name.value };
}

function parsePartyMemberPosition(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    if (body.length < 5) return null;
    const count = body.readInt32LE(1);
    const members = [];
    let offset = 5;
    for (let i = 0; i < count && offset + 16 <= body.length; i += 1) {
        members.push({
            id: body.readInt32LE(offset),
            x: body.readInt32LE(offset + 4),
            y: body.readInt32LE(offset + 8),
            z: body.readInt32LE(offset + 12)
        });
        offset += 16;
    }
    return { count, members };
}

function parseSendTradeRequest(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    return { senderId: body.length >= 5 ? body.readInt32LE(1) : null };
}

function readTradeItemLine(body, offset) {
    return {
        type1: body.readInt16LE(offset),
        objectId: body.readInt32LE(offset + 2),
        itemId: body.readInt32LE(offset + 6),
        amount: body.readInt32LE(offset + 10),
        type2: body.readInt16LE(offset + 14),
        bodyPart: body.readInt32LE(offset + 18),
        enchant: body.readInt16LE(offset + 22),
        next: offset + 28
    };
}

function parseTradeStart(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    if (body.length < 7) return null;
    const partnerId = body.readInt32LE(1);
    const count = body.readInt16LE(5);
    const items = [];
    let offset = 7;
    for (let i = 0; i < count && offset + 28 <= body.length; i += 1) {
        const line = readTradeItemLine(body, offset);
        items.push(line);
        offset = line.next;
    }
    return { partnerId, count, items };
}

function parseTradeAdd(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    if (body.length < 31) return null;
    const count = body.readInt16LE(1);
    const line = readTradeItemLine(body, 3);
    return { count, item: line };
}

function parseTradeUpdate(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    if (body.length < 3) return null;
    const count = body.readInt16LE(1);
    const items = [];
    let offset = 3;
    for (let i = 0; i < count && offset + 30 <= body.length; i += 1) {
        const kind = body.readInt16LE(offset);
        const line = readTradeItemLine(body, offset + 2);
        items.push({ kind, ...line });
        offset = line.next;
    }
    return { count, items };
}

function parseTradeDone(entryOrBuffer) {
    const body = frameBody(entryOrBuffer);
    return { result: body.length >= 5 ? body.readInt32LE(1) : null };
}

function summarizePacket(entry) {
    const body = frameBody(entry);
    const name = entry?.name || 'Unknown';
    if (name === 'NpcHtml') {
        const buf = Buffer.isBuffer(entry?.buffer)
            ? entry.buffer
            : (body.length > 0 ? Buffer.concat([Buffer.alloc(2), body]) : null);
        if (buf && buf.length >= 7) {
            const parsed = npcHtml({ buffer: buf });
            return { name, npcId: parsed.npcId, bypasses: bypasses(parsed.html), html: parsed.html };
        }
        return { name, bytes: body.length };
    }
    if (name === 'ItemsList') return { name, ...parseItemsList(body) };
    if (name === 'SystemMessage') return { name, ...parseSystemMessage(body) };
    if (name === 'ChooseInventoryItem') return { name, ...parseChooseInventoryItem(body) };
    if (name === 'EnchantResult') return { name, ...parseEnchantResult(body) };
    if (name === 'UserInfo' || name === 'CharInfo') {
        const info = name === 'UserInfo' ? parseUserInfoHeader(body) : parseCharInfoHeader(body);
        return info
            ? {
                name,
                actorName: info.name,
                objectId: info.objectId,
                locX: info.locX,
                locY: info.locY,
                locZ: info.locZ,
                boatId: info.boatId,
                bytes: body.length
            }
            : { name, bytes: body.length };
    }
    if (name === 'NpcInfo') {
        const info = parseNpcInfoHeader(body);
        return info ? { name, ...info, bytes: body.length } : { name, bytes: body.length };
    }
    if (name === 'Speak') {
        const speakerId = body.length >= 9 ? body.readUInt32LE(1) : null;
        const type = body.length >= 9 ? body.readInt32LE(5) : null;
        const speaker = body.length >= 11 ? readUcs2Z(body, 9) : { value: '', next: body.length };
        const text = speaker.next + 2 <= body.length ? readUcs2Z(body, speaker.next) : { value: '', next: body.length };
        return { name, speakerId, type, speaker: speaker.value, text: text.value };
    }
    return { name, bytes: body.length };
}

module.exports = {
    frameBody,
    readUcs2Z,
    parseItemsList,
    parseEnchantResult,
    parseChooseInventoryItem,
    parseSystemMessage,
    parseUserInfoHeader,
    parseCharInfoHeader,
    parseNpcInfoHeader,
    parseCharSelectInfo,
    parsePartySmallWindowAll,
    parsePartySmallWindowAdd,
    parsePartySmallWindowUpdate,
    parsePartySmallWindowDelete,
    parsePartyMemberPosition,
    parseSendTradeRequest,
    parseTradeStart,
    parseTradeAdd,
    parseTradeUpdate,
    parseTradeDone,
    summarizePacket
};
