'use strict';

// Worker-safe thin facade over the Rust `l2-c4-protocol` bindings in `l2-napi`.
// Zero Database / World / BotManager / Network / Global dependencies so it can
// be imported safely from worker threads and standalone protocol tools.

const NativeAddon = require('./NativeAddon');

const REQUIRED_EXPORTS = [
    'c4BlowfishEncipher',
    'c4BlowfishDecipher',
    'NativeC4XorCipher',
    'c4AuthInitLs',
    'c4AuthLoginFail',
    'c4AuthLoginSuccess',
    'c4AuthServerList',
    'c4AuthGameFail',
    'c4AuthGameSuccess',
    'c4AuthGg',
    'c4AuthDecodeGg',
    'c4AuthDecodeLogin',
    'c4AuthDecodeServerList',
    'c4AuthDecodeGameLogin',
    'c4EncodeEmpty',
    'c4EncodeD1',
    'c4EncodeD2',
    'c4EncodeD3',
    'c4EncodeD4',
    'c4EncodeD5',
    'c4EncodeDString',
    'c4EncodeAddShortcut',
    'c4EncodeAskForTeamUp',
    'c4EncodeAttack',
    'c4EncodeAutoSoulShot',
    'c4EncodeCipherInit',
    'c4EncodeConsoleText',
    'c4EncodeDestSelected',
    'c4EncodeDice',
    'c4EncodeDie',
    'c4EncodeExStorageMaxCount',
    'c4EncodeMagicSkillLaunched',
    'c4EncodeMoveToLocation',
    'c4EncodeMoveToPawn',
    'c4EncodePartyMemberPosition',
    'c4EncodePlaySound',
    'c4EncodePledgeCrest',
    'c4EncodePledgeInfo',
    'c4EncodePledgeShowMemberListDelete',
    'c4EncodeRide',
    'c4EncodeSignsSky',
    'c4EncodeSkillCoolTime',
    'c4EncodeSkillStarted',
    'c4EncodeSpawnItem',
    'c4EncodeSpeak',
    'c4EncodeSsqStatus',
    'c4EncodeStatusUpdate',
    'c4EncodeStopRotation',
    'c4EncodeTeleportToLocation',
    'c4EncodeTradeDone'
];

const requireAddon = NativeAddon.createRequiredLoader(REQUIRED_EXPORTS);

const EMPTY_I32 = new Int32Array(0);

function num(value) {
    return value === undefined || value === null ? 0 : Number(value);
}

function str(value) {
    return value === undefined || value === null ? '' : String(value);
}

function keyBytes(key) {
    if (Buffer.isBuffer(key)) return key;
    if (ArrayBuffer.isView(key)) return Buffer.from(key.buffer, key.byteOffset, key.byteLength);
    if (typeof key === 'string') return Buffer.from(key, 'utf8');
    throw new TypeError('Blowfish key must be a Buffer, TypedArray, or string');
}

function dataBytes(data) {
    return Buffer.isBuffer(data) ? data : Buffer.from(data);
}

function blowfishEncipher(key, data) {
    return requireAddon().c4BlowfishEncipher(keyBytes(key), dataBytes(data));
}

function blowfishDecipher(key, data) {
    return requireAddon().c4BlowfishDecipher(keyBytes(key), dataBytes(data));
}

function createXorCipher(key) {
    const { NativeC4XorCipher } = requireAddon();
    return new NativeC4XorCipher(dataBytes(key));
}

// --- AuthenticationServer ---

function authInitLs(sessionId, protocol, scrambledMod) {
    return requireAddon().c4AuthInitLs(num(sessionId), num(protocol), dataBytes(scrambledMod));
}

function authLoginFail(errorCode) {
    return requireAddon().c4AuthLoginFail(num(errorCode));
}

function authLoginSuccess(key1, key2) {
    return requireAddon().c4AuthLoginSuccess(num(key1), num(key2));
}

function authServerList(serverId, ip0, ip1, ip2, ip3, port, pvp, maxOnline) {
    return requireAddon().c4AuthServerList(
        num(serverId),
        num(ip0),
        num(ip1),
        num(ip2),
        num(ip3),
        num(port),
        num(pvp),
        num(maxOnline)
    );
}

function authGameFail(errorCode) {
    return requireAddon().c4AuthGameFail(num(errorCode));
}

function authGameSuccess(key1, key2) {
    return requireAddon().c4AuthGameSuccess(num(key1), num(key2));
}

function authGg(sessionId) {
    return requireAddon().c4AuthGg(num(sessionId));
}

function authDecodeGg(buffer) {
    return requireAddon().c4AuthDecodeGg(dataBytes(buffer));
}

function authDecodeLogin(buffer) {
    return requireAddon().c4AuthDecodeLogin(dataBytes(buffer));
}

function authDecodeServerList(buffer) {
    return requireAddon().c4AuthDecodeServerList(dataBytes(buffer));
}

function authDecodeGameLogin(buffer) {
    return requireAddon().c4AuthDecodeGameLogin(dataBytes(buffer));
}

// --- GameServer ---

function encodeEmpty(opcode) {
    return requireAddon().c4EncodeEmpty(opcode);
}

function encodeD1(opcode, a) {
    return requireAddon().c4EncodeD1(opcode, num(a));
}

function encodeD2(opcode, a, b) {
    return requireAddon().c4EncodeD2(opcode, num(a), num(b));
}

function encodeD3(opcode, a, b, c) {
    return requireAddon().c4EncodeD3(opcode, num(a), num(b), num(c));
}

function encodeD4(opcode, a, b, c, d) {
    return requireAddon().c4EncodeD4(opcode, num(a), num(b), num(c), num(d));
}

function encodeD5(opcode, a, b, c, d, e) {
    return requireAddon().c4EncodeD5(opcode, num(a), num(b), num(c), num(d), num(e));
}

function encodeDString(opcode, id, text) {
    return requireAddon().c4EncodeDString(opcode, num(id), str(text));
}

function encodeAddShortcut(kind, slot, id, level, unknown) {
    return requireAddon().c4EncodeAddShortcut(num(kind), num(slot), num(id), num(level), num(unknown));
}

function encodeAskForTeamUp(name, distribution) {
    return requireAddon().c4EncodeAskForTeamUp(str(name), num(distribution));
}

function encodeAttack(srcId, destId, damage, flags, x, y, z, extraHits = EMPTY_I32) {
    return requireAddon().c4EncodeAttack(
        num(srcId),
        num(destId),
        num(damage),
        num(flags),
        num(x),
        num(y),
        num(z),
        extraHits
    );
}

function encodeAutoSoulShot(selfId, enabled) {
    return requireAddon().c4EncodeAutoSoulShot(num(selfId), Boolean(enabled));
}

function encodeCipherInit(xorKey = null) {
    return requireAddon().c4EncodeCipherInit(xorKey === null || xorKey === undefined ? null : dataBytes(xorKey));
}

function encodeConsoleText(textId, params) {
    const list = Array.isArray(params) ? params : [];
    const n = list.length;
    const kinds = new Int32Array(n);
    const values = new Float64Array(n);
    const levels = new Int32Array(n);
    const texts = [];
    for (let i = 0; i < n; i++) {
        const param = list[i];
        kinds[i] = num(param.kind);
        const kind = kinds[i];
        if (kind === 0) {
            texts.push(str(param.value));
        } else {
            values[i] = num(param.value);
            if (kind === 4) levels[i] = num(param.level ?? 1);
        }
    }
    return requireAddon().c4EncodeConsoleText(num(textId), kinds, values, levels, texts);
}

function encodeDestSelected(id, lvlDiff) {
    return requireAddon().c4EncodeDestSelected(num(id), num(lvlDiff));
}

function encodeDice(actorId, selfId, number, x, y, z) {
    return requireAddon().c4EncodeDice(num(actorId), num(selfId), num(number), num(x), num(y), num(z));
}

function encodeDie(id, sweepable, clanHall, castle, headquarters) {
    return requireAddon().c4EncodeDie(
        num(id),
        Boolean(sweepable),
        Boolean(clanHall),
        Boolean(castle),
        Boolean(headquarters)
    );
}

function encodeExStorageMaxCount(inventory, warehouse, clanWarehouse, privateSell, privateBuy, dwarfRecipe, commonRecipe) {
    return requireAddon().c4EncodeExStorageMaxCount(
        num(inventory),
        num(warehouse),
        num(clanWarehouse),
        num(privateSell),
        num(privateBuy),
        num(dwarfRecipe),
        num(commonRecipe)
    );
}

function encodeMagicSkillLaunched(actorId, skillId, level, targetIds) {
    return requireAddon().c4EncodeMagicSkillLaunched(num(actorId), num(skillId), num(level), targetIds);
}

function encodeMoveToLocation(actorId, toX, toY, toZ, fromX, fromY, fromZ) {
    return requireAddon().c4EncodeMoveToLocation(
        num(actorId),
        num(toX),
        num(toY),
        num(toZ),
        num(fromX),
        num(fromY),
        num(fromZ)
    );
}

function encodeMoveToPawn(srcId, dstId, distance, fromX, fromY, fromZ, dstX, dstY, dstZ) {
    return requireAddon().c4EncodeMoveToPawn(
        num(srcId),
        num(dstId),
        num(distance),
        num(fromX),
        num(fromY),
        num(fromZ),
        num(dstX),
        num(dstY),
        num(dstZ)
    );
}

function encodePartyMemberPosition(entries) {
    return requireAddon().c4EncodePartyMemberPosition(entries);
}

function encodePlaySound(sound) {
    return requireAddon().c4EncodePlaySound(str(sound));
}

function encodePledgeCrest(crestId, bytes) {
    return requireAddon().c4EncodePledgeCrest(num(crestId), dataBytes(bytes));
}

function encodePledgeInfo(clanId, clanName, allyName) {
    return requireAddon().c4EncodePledgeInfo(num(clanId), str(clanName), str(allyName));
}

function encodePledgeShowMemberListDelete(name) {
    return requireAddon().c4EncodePledgeShowMemberListDelete(str(name));
}

function encodeRide(actorId, mounted, npcId) {
    return requireAddon().c4EncodeRide(num(actorId), Boolean(mounted), num(npcId));
}

function encodeSignsSky(winner) {
    return requireAddon().c4EncodeSignsSky(num(winner));
}

function encodeSkillCoolTime(entries) {
    return requireAddon().c4EncodeSkillCoolTime(entries);
}

function encodeSkillStarted(actorId, targetId, skillId, level, hitTime, reuseTime, x, y, z) {
    return requireAddon().c4EncodeSkillStarted(
        num(actorId),
        num(targetId),
        num(skillId),
        num(level),
        num(hitTime),
        num(reuseTime),
        num(x),
        num(y),
        num(z)
    );
}

function encodeSpawnItem(id, selfId, x, y, z, stackable, amount) {
    return requireAddon().c4EncodeSpawnItem(
        num(id),
        num(selfId),
        num(x),
        num(y),
        num(z),
        num(stackable),
        num(amount)
    );
}

function encodeSpeak(actorId, kind, name, text) {
    return requireAddon().c4EncodeSpeak(num(actorId), num(kind), str(name), str(text));
}

function encodeSsqStatus(fields) {
    return requireAddon().c4EncodeSsqStatus(fields);
}

function encodeStatusUpdate(id, attrIds, attrValues) {
    return requireAddon().c4EncodeStatusUpdate(num(id), attrIds, attrValues);
}

function encodeStopRotation(objectId, heading, speed) {
    return requireAddon().c4EncodeStopRotation(num(objectId), num(heading), num(speed));
}

function encodeTeleportToLocation(id, x, y, z, head) {
    return requireAddon().c4EncodeTeleportToLocation(num(id), num(x), num(y), num(z), num(head));
}

function encodeTradeDone(result) {
    return requireAddon().c4EncodeTradeDone(Boolean(result));
}

module.exports = {
    REQUIRED_EXPORTS,
    blowfishEncipher,
    blowfishDecipher,
    createXorCipher,
    authInitLs,
    authLoginFail,
    authLoginSuccess,
    authServerList,
    authGameFail,
    authGameSuccess,
    authGg,
    authDecodeGg,
    authDecodeLogin,
    authDecodeServerList,
    authDecodeGameLogin,
    encodeEmpty,
    encodeD1,
    encodeD2,
    encodeD3,
    encodeD4,
    encodeD5,
    encodeDString,
    encodeAddShortcut,
    encodeAskForTeamUp,
    encodeAttack,
    encodeAutoSoulShot,
    encodeCipherInit,
    encodeConsoleText,
    encodeDestSelected,
    encodeDice,
    encodeDie,
    encodeExStorageMaxCount,
    encodeMagicSkillLaunched,
    encodeMoveToLocation,
    encodeMoveToPawn,
    encodePartyMemberPosition,
    encodePlaySound,
    encodePledgeCrest,
    encodePledgeInfo,
    encodePledgeShowMemberListDelete,
    encodeRide,
    encodeSignsSky,
    encodeSkillCoolTime,
    encodeSkillStarted,
    encodeSpawnItem,
    encodeSpeak,
    encodeSsqStatus,
    encodeStatusUpdate,
    encodeStopRotation,
    encodeTeleportToLocation,
    encodeTradeDone
};
