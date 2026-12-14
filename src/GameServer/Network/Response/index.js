'use strict';

const C4 = require('../../../C4ProtocolNative');
const Limits = require('../../PrivateStoreLimits');
const InventoryLimits = require('../../Inventory/InventoryLimits');
const WarehouseLimits = require('../../Warehouse/PersonalWarehouseLimits');

const HITFLAG_USESS = 0x10;
const HITFLAG_CRIT = 0x20;
const HITFLAG_SHLD = 0x40;
const HITFLAG_MISS = 0x80;

const SOULSHOT_GRADES = {
    none: 0,
    d: 1,
    c: 2,
    b: 3,
    a: 4,
    s: 5
};

const EMPTY_I32 = new Int32Array(0);
const PERIOD_COMP_RECRUITING = 0;
const SYSTEM_MESSAGE_INITIAL_PERIOD = 1183;
const SYSTEM_MESSAGE_UNTIL_TODAY_6PM = 1287;

function packetTraceEnabled() {
    return invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true
        && process.env.L2NODE_PACKET_TRACE !== '0';
}

function normalizeHit(params) {
    if (params && typeof params === 'object') {
        return {
            damage: Math.max(0, Math.round(Number(params.damage) || 0)),
            flags: Number(params.flags) || 0
        };
    }

    return {
        damage: 1,
        flags: Number(params) || 0
    };
}

function soulshotGrade(actor) {
    const weapon = actor?.backpack?.fetchEquippedWeapon ? actor.backpack.fetchEquippedWeapon() : null;
    const rank = String(weapon?.fetchRank ? weapon.fetchRank() : 'none').toLowerCase();
    return SOULSHOT_GRADES[rank] ?? SOULSHOT_GRADES.none;
}

function soulshotFlags(actor) {
    return HITFLAG_USESS | soulshotGrade(actor);
}

function attack(src, destId, params = {}) {
    const hit = normalizeHit(params);
    let extraHits = EMPTY_I32;
    if (params && typeof params === 'object' && Array.isArray(params.additionalHits) && params.additionalHits.length > 0) {
        const filtered = [];
        for (let i = 0; i < params.additionalHits.length; i++) {
            const entry = params.additionalHits[i];
            const targetId = Number(entry?.targetId) || 0;
            if (targetId <= 0) continue;
            const norm = normalizeHit(entry);
            filtered.push(targetId, norm.damage, norm.flags);
        }
        if (filtered.length > 0) extraHits = Int32Array.from(filtered);
    }

    return C4.encodeAttack(
        src.fetchId(),
        destId,
        hit.damage,
        hit.flags,
        src.fetchLocX(),
        src.fetchLocY(),
        src.fetchLocZ(),
        extraHits
    );
}

attack.HITFLAG_USESS = HITFLAG_USESS;
attack.HITFLAG_CRIT = HITFLAG_CRIT;
attack.HITFLAG_SHLD = HITFLAG_SHLD;
attack.HITFLAG_MISS = HITFLAG_MISS;
attack.soulshotFlags = soulshotFlags;

function changeWaitType(actor, waitType) {
    return C4.encodeD5(
        0x2f,
        actor.fetchId(),
        waitType,
        actor.fetchLocX(),
        actor.fetchLocY(),
        actor.fetchLocZ()
    );
}

function exStorageMaxCount(actor) {
    const bonus = (id, perLevel) => Math.max(0, Math.min(8, Limits.skillLevel(actor, id))) * perLevel;
    return C4.encodeExStorageMaxCount(
        InventoryLimits.forActor(actor),
        WarehouseLimits.forActor(actor),
        20 + bonus(1371, 6),
        Limits.forActor(actor, 1),
        Limits.forActor(actor, 3),
        50 + bonus(1368, 6),
        50 + bonus(1369, 6)
    );
}

function magicSkillCanceld(objectId) {
    const buffer = C4.encodeD1(0x49, objectId);
    if (packetTraceEnabled()) buffer.__packetTrace = `actor=${objectId}`;
    return buffer;
}

function magicSkillLaunched(actor, skill, targets = []) {
    const visibleTargets = targets.length ? targets : [actor];
    const targetIds = new Int32Array(visibleTargets.length);
    for (let i = 0; i < visibleTargets.length; i++) {
        const target = visibleTargets[i];
        targetIds[i] = target?.fetchId ? target.fetchId() : 0;
    }
    const actorId = actor.fetchId();
    const skillId = skill.fetchSelfId();
    const level = skill.fetchLevel ? skill.fetchLevel() : 1;
    const buffer = C4.encodeMagicSkillLaunched(actorId, skillId, level, targetIds);
    if (packetTraceEnabled()) {
        buffer.__packetTrace = `actor=${actorId}:skill=${skillId}:level=${skill.fetchLevel?.() ?? 1}:targets=${visibleTargets.map(target => target?.fetchId?.() ?? 0).join(',')}`;
    }
    return buffer;
}

function moveToLocation(actorId, coords, actor = null) {
    const buffer = C4.encodeMoveToLocation(
        actorId,
        coords.to.locX,
        coords.to.locY,
        coords.to.locZ,
        coords.from.locX,
        coords.from.locY,
        coords.from.locZ
    );
    if (actor) buffer.__movingActor = actor;
    if (packetTraceEnabled()) {
        buffer.__packetTrace = `actor=${actorId}:from=${coords.from.locX},${coords.from.locY},${coords.from.locZ}:to=${coords.to.locX},${coords.to.locY},${coords.to.locZ}`;
    }
    return buffer;
}

function moveToPawn(src, dst, distance, from = null) {
    const buffer = C4.encodeMoveToPawn(
        src.fetchId(),
        dst.fetchId(),
        distance,
        from?.locX ?? src.fetchLocX(),
        from?.locY ?? src.fetchLocY(),
        from?.locZ ?? src.fetchLocZ(),
        dst.fetchLocX(),
        dst.fetchLocY(),
        dst.fetchLocZ()
    );
    if (typeof src.fetchClassId === 'function') buffer.__movingActor = src;
    return buffer;
}

function partyMemberPosition(members = []) {
    const partyMembers = members.filter((member) => member?.fetchId && member?.fetchLocX && member?.fetchLocY && member?.fetchLocZ);
    const entries = new Int32Array(partyMembers.length * 4);
    for (let i = 0; i < partyMembers.length; i++) {
        const member = partyMembers[i];
        const base = i * 4;
        entries[base] = member.fetchId();
        entries[base + 1] = Math.round(member.fetchLocX());
        entries[base + 2] = Math.round(member.fetchLocY());
        entries[base + 3] = Math.round(member.fetchLocZ());
    }
    return C4.encodePartyMemberPosition(entries);
}

function pledgeCrest(crestId, data) {
    const bytes = Buffer.from(data || []);
    const id = Number(crestId) || 0;
    const buffer = C4.encodePledgeCrest(id, bytes);
    if (packetTraceEnabled()) buffer.__packetTrace = `crest=${id}:bytes=${bytes.length}`;
    return buffer;
}

function pledgeInfo(clan) {
    const id = Number(clan?.id || 0);
    const name = String(clan?.name || '');
    const allyName = String(clan?.allyName || '');
    const buffer = C4.encodePledgeInfo(id, name, allyName);
    if (packetTraceEnabled()) buffer.__packetTrace = `clan=${id}:${name}`;
    return buffer;
}

function shortBuffStatusUpdate(skillId = 0, level = 0, duration = 0) {
    return C4.encodeD3(0xf4, skillId, level, duration);
}

shortBuffStatusUpdate.fromActor = function(actor) {
    const EffectStore = invoke('GameServer/Effects/EffectStore');
    const effect = EffectStore.shortBuff(actor);
    if (!effect) return shortBuffStatusUpdate();
    return shortBuffStatusUpdate(
        effect.id,
        effect.level || 1,
        Math.max(0, Math.round(EffectStore.remainingMs(actor, effect.key) / 1000))
    );
};

function skillCoolTime(actor, now = Date.now()) {
    const SkillReuse = invoke('GameServer/Skills/SkillReuse');
    const rows = SkillReuse.entries(actor, now);
    const entries = new Int32Array(rows.length * 4);
    for (let i = 0; i < rows.length; i++) {
        const row = rows[i];
        const base = i * 4;
        entries[base] = row.id;
        entries[base + 1] = row.level;
        entries[base + 2] = Math.floor(row.duration / 1000);
        entries[base + 3] = Math.floor((row.until - now) / 1000);
    }
    return C4.encodeSkillCoolTime(entries);
}

function skillStarted(actor, npcId, skill) {
    const actorId = actor.fetchId();
    const skillId = skill.fetchSelfId();
    const level = skill.fetchLevel?.() ?? 1;
    const hitTime = skill.fetchCalculatedHitTime();
    const reuseTime = actor.skillReuseDetails?.get(skillId)?.duration ?? skill.fetchReuseTime();
    const buffer = C4.encodeSkillStarted(
        actorId,
        npcId,
        skillId,
        level,
        hitTime,
        reuseTime,
        actor.fetchLocX(),
        actor.fetchLocY(),
        actor.fetchLocZ()
    );
    if (packetTraceEnabled()) {
        buffer.__packetTrace = `actor=${actorId}:target=${npcId}:skill=${skillId}:level=${level}:hitTime=${hitTime}`;
    }
    return buffer;
}

function ssqStatus(state = {}) {
    const fields = new Float64Array([
        Number(state.period ?? PERIOD_COMP_RECRUITING),
        Number(state.cycle ?? 0),
        Number(state.periodMessage ?? SYSTEM_MESSAGE_INITIAL_PERIOD),
        Number(state.remainingMessage ?? SYSTEM_MESSAGE_UNTIL_TODAY_6PM),
        Number(state.playerCabal ?? 0),
        Number(state.playerSeal ?? 0),
        Number(state.playerStoneContrib ?? 0),
        Number(state.playerAdenaCollect ?? 0),
        Number(state.duskStoneScore ?? 0),
        Number(state.duskFestivalScore ?? 0),
        Number(state.duskTotalScore ?? 0),
        Number(state.duskPercent ?? 0),
        Number(state.dawnStoneScore ?? 0),
        Number(state.dawnFestivalScore ?? 0),
        Number(state.dawnTotalScore ?? 0),
        Number(state.dawnPercent ?? 0)
    ]);
    return C4.encodeSsqStatus(fields);
}

function statusUpdate(id, params = []) {
    const n = params.length;
    const attrIds = new Int32Array(n);
    const attrValues = new Float64Array(n);
    for (let i = 0; i < n; i++) {
        const param = params[i];
        attrIds[i] = param.id;
        attrValues[i] = typeof param.value === 'bigint' ? Number(param.value) : Number(param.value);
    }
    return C4.encodeStatusUpdate(id, attrIds, attrValues);
}

function stopMove(id, data) {
    const buffer = C4.encodeD5(0x47, id, data.locX, data.locY, data.locZ, data.head);
    if (packetTraceEnabled()) {
        buffer.__packetTrace = `actor=${id}:at=${data.locX},${data.locY},${data.locZ}:head=${data.head}`;
    }
    return buffer;
}

function walkAndRun(creatureId, movement) {
    const buffer = C4.encodeD3(0x2e, creatureId, movement, 0);
    if (packetTraceEnabled()) {
        buffer.__packetTrace = `actor=${creatureId}:running=${movement ? 1 : 0}`;
    }
    return buffer;
}

module.exports = {
    beginRotation: (objectId, heading, side = 1, speed = 65535) => C4.encodeD4(0x62, objectId, heading, side, speed),
    stopRotation: (objectId, heading, speed = 65535) => C4.encodeStopRotation(objectId, heading, speed),
    skillCoolTime,
    validateLocation: (id, loc) => C4.encodeD5(0x61, id, loc.locX, loc.locY, loc.locZ, loc.head),
    exStorageMaxCount,
    ride: (actor, mounted) => C4.encodeRide(
        actor.fetchId(),
        Boolean(mounted),
        mounted ? actor.fetchMountNpcId?.() || actor.pet?.fetchSelfId() || 0 : 0
    ),
    petItemList: require('./PetItemList'),
    actionFailed: () => C4.encodeEmpty(0x25),
    autoSoulShot: (selfId, enabled) => C4.encodeAutoSoulShot(selfId, Boolean(enabled)),
    addShortcut: (data) => C4.encodeAddShortcut(
        data.kind,
        data.slot,
        data.id,
        data.kind === 2 ? data.level : 0,
        data.unknown
    ),
    askForTeamUp: (name, distribution) => C4.encodeAskForTeamUp(name, distribution),
    askJoinPledge: (requestorId, clanName) => C4.encodeDString(0x32, requestorId, clanName),
    hennaEquipList: require('./HennaEquipList'),
    hennaItemInfo: require('./HennaItemInfo'),
    hennaInfo: require('./HennaInfo'),
    attack,
    autoAttackStart: (id) => C4.encodeD1(0x2b, id),
    autoAttackStop: (id) => C4.encodeD1(0x2c, id),
    charCreateFail: (errorCode) => C4.encodeD1(0x1a, errorCode),
    charCreateSuccess: () => C4.encodeD1(0x19, 0x01),
    charInfo: require('./CharInfo'),
    charSelected: require('./CharSelected'),
    charSelectInfo: require('./CharSelectInfo'),
    charTemplates: () => C4.encodeD1(0x17, 0x00),
    changeWaitType,
    cipherInit: () => C4.encodeCipherInit(),
    chooseInventoryItem: (itemId) => C4.encodeD1(0x6f, itemId),
    consoleText: (textId, params) => C4.encodeConsoleText(textId, params),
    deleteOb: (id) => C4.encodeD2(0x12, id, 0x00),
    destDeselected: (actor) => C4.encodeD4(
        0x2a,
        actor.fetchId(),
        actor.fetchLocX(),
        actor.fetchLocY(),
        actor.fetchLocZ()
    ),
    destSelected: (id, lvlDiff = 0) => C4.encodeDestSelected(id, lvlDiff),
    die: (id, sweepable = false, clanHall = false, castle = false, headquarters = false) => C4.encodeDie(
        id,
        Boolean(sweepable),
        Boolean(clanHall),
        Boolean(castle),
        Boolean(headquarters)
    ),
    dice: (actor, selfId, number) => C4.encodeDice(
        actor.fetchId(),
        selfId,
        number,
        actor.fetchLocX(),
        actor.fetchLocY(),
        actor.fetchLocZ()
    ),
    etcStatusUpdate: require('./EtcStatusUpdate'),
    enchantResult: (result) => C4.encodeD1(0x81, Number(result) || 0),
    itemsList: require('./ItemsList'),
    macroList: require('./MacroList'),
    magicSkillCanceld,
    magicSkillLaunched,
    logoutSuccess: () => C4.encodeEmpty(0x7e),
    moveToLocation,
    moveToPawn,
    npcHtml: require('./NpcHtml'),
    multiSellList: require('./MultiSellList'),
    npcInfo: require('./NpcInfo'),
    radarControl: (showRadar, type, locX, locY, locZ) => C4.encodeD5(0xeb, showRadar, type, locX, locY, locZ),
    petStatusShow: (summonType = 1) => C4.encodeD1(0xb0, summonType),
    petInfo: require('./PetInfo'),
    petStatusUpdate: require('./PetStatusUpdate'),
    playSound: (sound) => C4.encodePlaySound(sound),
    pickupItem: (actorId, item) => C4.encodeD5(
        0x0d,
        actorId,
        item.fetchId(),
        item.fetchLocX(),
        item.fetchLocY(),
        item.fetchLocZ()
    ),
    privateStoreMsg: (actor, storeTitle) => C4.encodeDString(
        0x9c,
        actor.fetchId(),
        typeof storeTitle === 'string' ? storeTitle : actor.fetchTitle()
    ),
    privateStoreBuyMsg: (actor, storeTitle) => C4.encodeDString(
        0xb9,
        actor.fetchId(),
        typeof storeTitle === 'string' ? storeTitle : actor.fetchTitle()
    ),
    privateStoreListBuy: require('./PrivateStoreListBuy'),
    privateStoreListSell: require('./PrivateStoreListSell'),
    privateStoreManageListBuy: require('./PrivateStoreManageListBuy'),
    privateStoreManageListSell: require('./PrivateStoreManageListSell'),
    purchaseList: require('./PurchaseList'),
    questList: require('./QuestList'),
    recipeBookItemList: require('./RecipeBookItemList'),
    recipeItemMakeInfo: require('./RecipeItemMakeInfo'),
    recipeShopManageList: require('./RecipeShopManageList'),
    recipeShopMsg: (actor) => C4.encodeDString(
        0xdb,
        actor.fetchId(),
        (actor.model || actor).manufactureShop?.title || ''
    ),
    recipeShopSellList: require('./RecipeShopSellList'),
    recipeShopItemInfo: require('./RecipeShopItemInfo'),
    restart: () => C4.encodeD1(0x5f, 0x01),
    revive: (id) => C4.encodeD1(0x07, id),
    shortcutInit: require('./ShortcutInit'),
    sellList: require('./SellList'),
    showMap: (selfId) => C4.encodeD1(0x9d, selfId),
    showCalculator: (selfId) => C4.encodeD1(0xdc, selfId),
    sitAndStand: (actor) => changeWaitType(actor, actor.state.fetchSeated() ? 0 : 1),
    skillDurationBar: (hitTime, color = 0, maxTime = hitTime) => C4.encodeD3(0x6d, color, hitTime, maxTime),
    skillsList: require('./SkillsList'),
    showXMasSeal: (selfId) => C4.encodeD1(0xf2, selfId),
    skillStarted,
    socialAction: (id, actionId) => C4.encodeD2(0x2d, id, actionId),
    spawnItem: (item) => C4.encodeSpawnItem(
        item.fetchId(),
        item.fetchSelfId(),
        item.fetchLocX(),
        item.fetchLocY(),
        item.fetchLocZ(),
        item.fetchStackable(),
        item.fetchAmount()
    ),
    speak: (actor, data) => C4.encodeSpeak(actor.fetchId(), data.kind, actor.fetchName(), data.text),
    ssqStatus,
    signsSky: (winner) => C4.encodeSignsSky(winner === 1 || winner === 2 ? winner : 0),
    statusUpdate,
    systemMessage: require('./SystemMessage'),
    shortBuffStatusUpdate,
    stopMove,
    sunrise: () => C4.encodeEmpty(0x1c),
    sunset: () => C4.encodeEmpty(0x1d),
    tradeDone: (result) => C4.encodeTradeDone(Boolean(result)),
    tradeOtherAdd: require('./TradeOtherAdd'),
    tradeOwnAdd: require('./TradeOwnAdd'),
    tradeStart: require('./TradeStart'),
    teleportToLocation: (id, data) => C4.encodeTeleportToLocation(id, data.locX, data.locY, data.locZ, data.head),
    userInfo: require('./UserInfo'),
    walkAndRun,
    wareHouseDepositList: require('./WareHouseDepositList'),
    wareHouseWithdrawalList: require('./WareHouseWithdrawalList'),
    partySmallWindowAll: require('./PartySmallWindowAll'),
    partySmallWindowDeleteAll: () => C4.encodeEmpty(0x50),
    partySmallWindowUpdate: require('./PartySmallWindowUpdate'),
    partyMemberPosition,
    partySpelled: require('./PartySpelled'),
    abnormalStatusUpdate: require('./AbnormalStatusUpdate'),
    joinParty: (response) => C4.encodeD1(0x3a, response),
    joinPledge: (clanId) => C4.encodeD1(0x33, clanId),
    relationChanged: require('./RelationChanged'),
    managePledgePower: (privileges) => C4.encodeD3(0x30, 0, 0, Number(privileges) || 0),
    pledgeInfo,
    pledgeCrest,
    pledgeShowInfoUpdate: require('./PledgeShowInfoUpdate'),
    pledgeShowMemberListAdd: require('./PledgeShowMemberListAdd'),
    pledgeShowMemberListAll: require('./PledgeShowMemberListAll'),
    pledgeShowMemberListUpdate: require('./PledgeShowMemberListUpdate'),
    pledgeShowMemberListDelete: (name) => C4.encodePledgeShowMemberListDelete(name),
    pledgeShowMemberListDeleteAll: () => C4.encodeEmpty(0x82)
};
