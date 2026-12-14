'use strict';

// Worker-safe thin facade over the Rust `l2-c4-protocol` bindings in `l2-napi`.
// Zero Database / World / BotManager / Network / Global dependencies so it can
// be imported safely from worker threads and standalone protocol tools.

const NativeAddon = require('./NativeAddon');
const Frame = require('./Packet/Frame');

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
    'c4EncodeTradeDone',
    'c4EncodeUserInfo',
    'c4EncodeCharInfo',
    'c4EncodeNpcInfo',
    'c4EncodePetInfo',
    'c4EncodePetStatusUpdate',
    'c4EncodeCharSelectInfo',
    'c4EncodeCharSelected',
    'c4EncodeItemsList',
    'c4EncodePetItemList',
    'c4EncodeTradeStart',
    'c4EncodeTradeOwnAdd',
    'c4EncodeTradeOtherAdd',
    'c4EncodeWarehouseDepositList',
    'c4EncodeWarehouseWithdrawalList',
    'c4EncodeSellList',
    'c4EncodePurchaseList',
    'c4EncodeMultiSellList',
    'c4EncodePrivateStoreListBuy',
    'c4EncodePrivateStoreListSell',
    'c4EncodePrivateStoreManageListBuy',
    'c4EncodePrivateStoreManageListSell',
    'c4EncodeRecipeBookItemList',
    'c4EncodeRecipeItemMakeInfo',
    'c4EncodeRecipeShopManageList',
    'c4EncodeRecipeShopSellList',
    'c4EncodeRecipeShopItemInfo',
    'c4EncodeAbnormalStatusUpdate',
    'c4EncodePartySpelled',
    'c4EncodeEtcStatusUpdate',
    'c4EncodeHennaEquipList',
    'c4EncodeHennaInfo',
    'c4EncodeHennaItemInfo',
    'c4EncodeMacroListPacket',
    'c4EncodeNpcHtml',
    'c4EncodePartySmallWindowAll',
    'c4EncodePartySmallWindowUpdate',
    'c4EncodePledgeShowInfoUpdate',
    'c4EncodePledgeShowMemberListAdd',
    'c4EncodePledgeShowMemberListUpdate',
    'c4EncodePledgeShowMemberListAll',
    'c4EncodeQuestList',
    'c4EncodeRelationChanged',
    'c4EncodeShortcutInit',
    'c4EncodeSkillsList',
    'c4EncodeDoorInfo',
    'c4EncodeDoorStatusUpdate',
    'c4DecodeFields',
    'c4DecodeSpeak',
    'c4DecodePurchase',
    'c4DecodeSell',
    'c4DecodeWarehouseLines',
    'c4DecodePrivateStoreBuyRows',
    'c4DecodePrivateStoreSellRows',
    'c4DecodePrivateStoreListBuyRows',
    'c4DecodePrivateStoreListSellRows',
    'c4DecodeRecipeShopListSet',
    'c4DecodeMacroMake',
    'c4DecodePledgeCrest',
    'c4DecodeSetPledgeCrest',
    'c4DecodePledgePower',
    'c4DecodeClanWarName',
    'c4EncodeSsqStatusPage2',
    'c4EncodeSsqStatusPage3',
    'c4EncodeSsqStatusPage4'
];

const requireAddon = NativeAddon.createRequiredLoader(REQUIRED_EXPORTS);

const EMPTY_I32 = new Int32Array(0);

function num(value) {
    return value === undefined || value === null ? 0 : Number(value);
}

function strictCount(value) {
    if (value === undefined || value === null || typeof value === 'boolean'
        || (typeof value === 'string' && value.trim() === '')) {
        return Number.NaN;
    }
    return Number(value);
}

function str(value) {
    return value === undefined || value === null ? '' : String(value);
}

function callDecoder(fn) {
    try {
        return fn();
    } catch (err) {
        const match = typeof err?.message === 'string' && /^UNTERMINATED_STRING:(\d+)$/.exec(err.message);
        if (match) {
            throw Frame.unterminated(Number(match[1]));
        }
        throw err;
    }
}

function asBuffer(value) {
    if (Buffer.isBuffer(value)) return value;
    if (ArrayBuffer.isView(value)) return Buffer.from(value.buffer, value.byteOffset, value.byteLength);
    throw new TypeError('packet buffer must be a Buffer or Uint8Array');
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
    encodeTradeDone,
    encodeUserInfo: (ints, f64s, name, title, cubics) => requireAddon().c4EncodeUserInfo(ints, f64s, str(name), str(title), cubics),
    encodeCharInfo: (ints, f64s, name, title, cubics) => requireAddon().c4EncodeCharInfo(ints, f64s, str(name), str(title), cubics),
    encodeNpcInfo: (ints, f64s, name, title) => requireAddon().c4EncodeNpcInfo(ints, f64s, str(name), str(title)),
    encodePetInfo: (ints, radius, size, name, title) => requireAddon().c4EncodePetInfo(ints, num(radius), num(size), str(name), str(title)),
    encodePetStatusUpdate: (ints) => requireAddon().c4EncodePetStatusUpdate(ints),
    encodeCharSelectInfo: (names, usernames, ints, f64s) => requireAddon().c4EncodeCharSelectInfo(names, usernames, ints, f64s),
    encodeCharSelected: (ints, hp, mp, name, title) => requireAddon().c4EncodeCharSelected(ints, num(hp), num(mp), str(name), str(title)),
    encodeItemsList: (popup, rows) => requireAddon().c4EncodeItemsList(Boolean(popup), rows),
    encodePetItemList: (rows) => requireAddon().c4EncodePetItemList(rows),
    encodeTradeStart: (partnerId, rows) => requireAddon().c4EncodeTradeStart(num(partnerId), rows),
    encodeTradeOwnAdd: (row) => requireAddon().c4EncodeTradeOwnAdd(row),
    encodeTradeOtherAdd: (row) => requireAddon().c4EncodeTradeOtherAdd(row),
    encodeWarehouseDepositList: (whType, adena, rows) => requireAddon().c4EncodeWarehouseDepositList(num(whType), num(adena), rows),
    encodeWarehouseWithdrawalList: (whType, adena, rows) => requireAddon().c4EncodeWarehouseWithdrawalList(num(whType), num(adena), rows),
    encodeSellList: (adena, rows) => requireAddon().c4EncodeSellList(num(adena), rows),
    encodePurchaseList: (adena, listId, rows) => requireAddon().c4EncodePurchaseList(num(adena), num(listId), rows),
    encodeMultiSellList: (listId, page, finished, pageSize, entries, ingredients) => requireAddon().c4EncodeMultiSellList(num(listId), num(page), Boolean(finished), num(pageSize), entries, ingredients),
    encodePrivateStoreListBuy: (merchantId, adena, rows) => requireAddon().c4EncodePrivateStoreListBuy(num(merchantId), num(adena), rows),
    encodePrivateStoreListSell: (sellerId, packageSale, adena, rows) => requireAddon().c4EncodePrivateStoreListSell(num(sellerId), Boolean(packageSale), num(adena), rows),
    encodePrivateStoreManageListBuy: (actorId, adena, candidates, rows) => requireAddon().c4EncodePrivateStoreManageListBuy(num(actorId), num(adena), candidates, rows),
    encodePrivateStoreManageListSell: (actorId, packageSale, adena, available, current) => requireAddon().c4EncodePrivateStoreManageListSell(num(actorId), Boolean(packageSale), num(adena), available, current),
    encodeRecipeBookItemList: (dwarven, maxMp, recipeIds) => requireAddon().c4EncodeRecipeBookItemList(Boolean(dwarven), num(maxMp), recipeIds),
    encodeRecipeItemMakeInfo: (recipeId, dwarven, mp, maxMp, status) => requireAddon().c4EncodeRecipeItemMakeInfo(num(recipeId), Boolean(dwarven), num(mp), num(maxMp), num(status)),
    encodeRecipeShopManageList: (dwarven, mp, maxMp, recipeIds, entries) => requireAddon().c4EncodeRecipeShopManageList(Boolean(dwarven), num(mp), num(maxMp), recipeIds, entries),
    encodeRecipeShopSellList: (crafterId, mp, maxMp, adena, entries) => requireAddon().c4EncodeRecipeShopSellList(num(crafterId), num(mp), num(maxMp), num(adena), entries),
    encodeRecipeShopItemInfo: (crafterId, recipeId, mp, maxMp, status) => requireAddon().c4EncodeRecipeShopItemInfo(num(crafterId), num(recipeId), num(mp), num(maxMp), num(status)),
    encodeAbnormalStatusUpdate: (entries) => requireAddon().c4EncodeAbnormalStatusUpdate(entries),
    encodePartySpelled: (summon, objectId, entries) => requireAddon().c4EncodePartySpelled(num(summon), num(objectId), entries),
    encodeEtcStatusUpdate: (charges, weightPenalty, msgRefusal, dangerArea, expertisePenalty) => requireAddon().c4EncodeEtcStatusUpdate(num(charges), num(weightPenalty), num(msgRefusal), num(dangerArea), num(expertisePenalty)),
    encodeHennaEquipList: (adena, rows) => requireAddon().c4EncodeHennaEquipList(num(adena), rows),
    encodeHennaInfo: (stats, drawn) => requireAddon().c4EncodeHennaInfo(stats, drawn),
    encodeHennaItemInfo: (symbolId, dyeSelfId, dyeAmount, price, adena, currentStats, projectedBytes) => requireAddon().c4EncodeHennaItemInfo(num(symbolId), num(dyeSelfId), num(dyeAmount), num(price), num(adena), currentStats, projectedBytes),
    encodeMacroListPacket: (revision, count, hasMacro, id, name, descr, acronym, icon, cmdInts, cmdStrings) => requireAddon().c4EncodeMacroListPacket(num(revision), num(count), Boolean(hasMacro), num(id), str(name), str(descr), str(acronym), num(icon), cmdInts, cmdStrings),
    encodeNpcHtml: (id, html) => requireAddon().c4EncodeNpcHtml(num(id), str(html)),
    encodePartySmallWindowAll: (leaderId, distribution, memberNames, memberInts) => requireAddon().c4EncodePartySmallWindowAll(num(leaderId), num(distribution), memberNames, memberInts),
    encodePartySmallWindowUpdate: (id, name, cp, maxCp, hp, maxHp, mp, maxMp, lvl, classId) => requireAddon().c4EncodePartySmallWindowUpdate(num(id), str(name), num(cp), num(maxCp), num(hp), num(maxHp), num(mp), num(maxMp), num(lvl), num(classId)),
    encodePledgeShowInfoUpdate: (clanId, crestId, level, castleId, clanHallId, leaderLevel, dissolving, allyId, allyName, allyCrestId) => requireAddon().c4EncodePledgeShowInfoUpdate(num(clanId), num(crestId), num(level), num(castleId), num(clanHallId), num(leaderLevel), num(dissolving), num(allyId), str(allyName), num(allyCrestId)),
    encodePledgeShowMemberListAdd: (name, level, classId, onlineObjectId) => requireAddon().c4EncodePledgeShowMemberListAdd(str(name), num(level), num(classId), num(onlineObjectId)),
    encodePledgeShowMemberListUpdate: (name, level, classId, onlineObjectId) => requireAddon().c4EncodePledgeShowMemberListUpdate(str(name), num(level), num(classId), num(onlineObjectId)),
    encodePledgeShowMemberListAll: (header, clanName, leaderName, allyName, memberNames, memberInts) => requireAddon().c4EncodePledgeShowMemberListAll(header, str(clanName), str(leaderName), str(allyName), memberNames, memberInts),
    encodeQuestList: (entries) => requireAddon().c4EncodeQuestList(entries),
    encodeRelationChanged: (actorId, relation, autoAttackable, karma, pvpFlag) => requireAddon().c4EncodeRelationChanged(num(actorId), num(relation), num(autoAttackable), num(karma), num(pvpFlag)),
    encodeShortcutInit: (entries) => requireAddon().c4EncodeShortcutInit(entries),
    encodeSkillsList: (entries) => requireAddon().c4EncodeSkillsList(entries),
    encodeDoorInfo: (objectId, doorId, includeState, open, maxHp, hp) => requireAddon().c4EncodeDoorInfo(
        num(objectId), num(doorId), Boolean(includeState), Boolean(open), num(maxHp), num(hp)
    ),
    encodeDoorStatusUpdate: (objectId, open, damage, attackable, doorId, maxHp, hp) => requireAddon().c4EncodeDoorStatusUpdate(
        num(objectId), Boolean(open), num(damage), Boolean(attackable), num(doorId), num(maxHp), num(hp)
    ),
    decodeFields: (buf, spec) => callDecoder(() => requireAddon().c4DecodeFields(asBuffer(buf), String(spec))),
    decodeSpeak: (buf) => callDecoder(() => requireAddon().c4DecodeSpeak(asBuffer(buf))),
    decodePurchase: (buf, maxCount) => callDecoder(() => requireAddon().c4DecodePurchase(asBuffer(buf), strictCount(maxCount))),
    decodeSell: (buf, maxCount) => callDecoder(() => requireAddon().c4DecodeSell(asBuffer(buf), strictCount(maxCount))),
    decodeWarehouseLines: (buf) => {
        if (!Buffer.isBuffer(buf)) return null;
        return requireAddon().c4DecodeWarehouseLines(buf);
    },
    decodePrivateStoreBuyRows: (buf, count) => callDecoder(() => requireAddon().c4DecodePrivateStoreBuyRows(asBuffer(buf), strictCount(count))),
    decodePrivateStoreSellRows: (buf, count) => callDecoder(() => requireAddon().c4DecodePrivateStoreSellRows(asBuffer(buf), strictCount(count))),
    decodePrivateStoreListBuyRows: (buf, count) => callDecoder(() => requireAddon().c4DecodePrivateStoreListBuyRows(asBuffer(buf), strictCount(count))),
    decodePrivateStoreListSellRows: (buf, count) => callDecoder(() => requireAddon().c4DecodePrivateStoreListSellRows(asBuffer(buf), strictCount(count))),
    decodeRecipeShopListSet: (buf) => {
        if (!Buffer.isBuffer(buf)) return null;
        return requireAddon().c4DecodeRecipeShopListSet(buf);
    },
    decodeMacroMake: (buf) => {
        if (!Buffer.isBuffer(buf)) return null;
        return callDecoder(() => requireAddon().c4DecodeMacroMake(buf));
    },
    decodePledgeCrest: (buf) => callDecoder(() => requireAddon().c4DecodePledgeCrest(asBuffer(buf))),
    decodeSetPledgeCrest: (buf, maxBytes) => requireAddon().c4DecodeSetPledgeCrest(asBuffer(buf), strictCount(maxBytes)),
    decodePledgePower: (buf) => {
        if (!Buffer.isBuffer(buf)) return null;
        return callDecoder(() => requireAddon().c4DecodePledgePower(buf));
    },
    decodeClanWarName: (buf) => callDecoder(() => requireAddon().c4DecodeClanWarName(asBuffer(buf))),
    encodeSsqStatusPage2: (period, points, scores, nameCounts, names) => requireAddon().c4EncodeSsqStatusPage2(
        num(period), points, scores, nameCounts, names
    ),
    encodeSsqStatusPage3: (period, owners, duskPct, dawnPct) => requireAddon().c4EncodeSsqStatusPage3(
        num(period), owners, duskPct, dawnPct
    ),
    encodeSsqStatusPage4: (page, period, outcomeWinner, sealOwners, sealMessages) => requireAddon().c4EncodeSsqStatusPage4(
        num(page), num(period), num(outcomeWinner), sealOwners, sealMessages
    )
};
