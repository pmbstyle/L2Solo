'use strict';

const C4 = require('../../../C4ProtocolNative');
const Limits = require('../../PrivateStoreLimits');
const InventoryLimits = require('../../Inventory/InventoryLimits');
const WarehouseLimits = require('../../Warehouse/PersonalWarehouseLimits');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const { canDeposit } = require('../../Warehouse/WarehouseItemRules');
const Pledge = require('./PledgeHelpers');
const weaponEnchantEffect = require('./WeaponEnchantEffect');
const movementInfo = require('./CharacterMovementInfo');

const HITFLAG_USESS = 0x10;
const HITFLAG_CRIT = 0x20;
const HITFLAG_SHLD = 0x40;
const HITFLAG_MISS = 0x80;

const SOULSHOT_GRADES = { none: 0, d: 1, c: 2, b: 3, a: 4, s: 5 };
const EMPTY_I32 = new Int32Array(0);
const PERIOD_COMP_RECRUITING = 0;
const SYSTEM_MESSAGE_INITIAL_PERIOD = 1183;
const SYSTEM_MESSAGE_UNTIL_TODAY_6PM = 1287;
const MULTISELL_PAGE_SIZE = 40;
const MAX_NPC_HTML_LENGTH = 8192;
const RELATION_CLAN_MEMBER = 0x00040;
const RELATION_LEADER = 0x00080;
const RELATION_MUTUAL_WAR = 0x08000;
const RELATION_1SIDED_WAR = 0x10000;

function num(value) {
    return value === undefined || value === null ? 0 : Number(value);
}

function enchantNum(value) {
    if (typeof value === 'bigint') {
        if (value <= 0n) return 0;
        return value >= 32767n ? 32767 : Number(value);
    }
    return num(value);
}

function toI32Array(values) {
    const out = new Int32Array(values.length);
    for (let i = 0; i < values.length; i++) out[i] = num(values[i]);
    return out;
}

function packetTraceEnabled() {
    return invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true
        && process.env.L2NODE_PACKET_TRACE !== '0';
}

function boatObjectId(actor) {
    const boat = actor?.fetchBoat?.() || actor?.boat;
    return Number(actor?.fetchBoatId?.() ?? boat?.fetchId?.() ?? boat?.id ?? 0) || 0;
}

function cubicsArray(actor) {
    if (!(actor.cubics instanceof Map) || actor.cubics.size === 0) return EMPTY_I32;
    const out = new Int32Array(actor.cubics.size);
    let idx = 0;
    for (const cubicId of actor.cubics.keys()) out[idx++] = num(cubicId);
    return out;
}

function normalizeHit(params) {
    if (params && typeof params === 'object') {
        return {
            damage: Math.max(0, Math.round(Number(params.damage) || 0)),
            flags: Number(params.flags) || 0
        };
    }
    return { damage: 1, flags: Number(params) || 0 };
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
        src.fetchId(), destId, hit.damage, hit.flags,
        src.fetchLocX(), src.fetchLocY(), src.fetchLocZ(), extraHits
    );
}
attack.HITFLAG_USESS = HITFLAG_USESS;
attack.HITFLAG_CRIT = HITFLAG_CRIT;
attack.HITFLAG_SHLD = HITFLAG_SHLD;
attack.HITFLAG_MISS = HITFLAG_MISS;
attack.soulshotFlags = soulshotFlags;

function changeWaitType(actor, waitType) {
    return C4.encodeD5(0x2f, actor.fetchId(), waitType, actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ());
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
        targetIds[i] = num(target?.fetchId ? target.fetchId() : 0);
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
        actorId, coords.to.locX, coords.to.locY, coords.to.locZ,
        coords.from.locX, coords.from.locY, coords.from.locZ
    );
    if (actor) buffer.__movingActor = actor;
    if (packetTraceEnabled()) {
        buffer.__packetTrace = `actor=${actorId}:from=${coords.from.locX},${coords.from.locY},${coords.from.locZ}:to=${coords.to.locX},${coords.to.locY},${coords.to.locZ}`;
    }
    return buffer;
}

function moveToPawn(src, dst, distance, from = null) {
    const buffer = C4.encodeMoveToPawn(
        src.fetchId(), dst.fetchId(), distance,
        from?.locX ?? src.fetchLocX(), from?.locY ?? src.fetchLocY(), from?.locZ ?? src.fetchLocZ(),
        dst.fetchLocX(), dst.fetchLocY(), dst.fetchLocZ()
    );
    if (typeof src.fetchClassId === 'function') buffer.__movingActor = src;
    return buffer;
}

function partyMemberPosition(members = []) {
    const partyMembers = members.filter((m) => m?.fetchId && m?.fetchLocX && m?.fetchLocY && m?.fetchLocZ);
    const entries = new Int32Array(partyMembers.length * 4);
    for (let i = 0; i < partyMembers.length; i++) {
        const m = partyMembers[i], b = i * 4;
        entries[b] = num(m.fetchId());
        entries[b + 1] = Math.round(num(m.fetchLocX()));
        entries[b + 2] = Math.round(num(m.fetchLocY()));
        entries[b + 3] = Math.round(num(m.fetchLocZ()));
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
    const rows = invoke('GameServer/Skills/SkillReuse').entries(actor, now);
    const entries = new Int32Array(rows.length * 4);
    for (let i = 0; i < rows.length; i++) {
        const r = rows[i], b = i * 4;
        entries[b] = num(r.id);
        entries[b + 1] = num(r.level);
        entries[b + 2] = Math.floor(num(r.duration) / 1000);
        entries[b + 3] = Math.floor((num(r.until) - now) / 1000);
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
        actorId, npcId, skillId, level, hitTime, reuseTime,
        actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ()
    );
    if (packetTraceEnabled()) {
        buffer.__packetTrace = `actor=${actorId}:target=${npcId}:skill=${skillId}:level=${level}:hitTime=${hitTime}`;
    }
    return buffer;
}

function ssqStatus(state = {}) {
    return C4.encodeSsqStatus(new Float64Array([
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
    ]));
}

function statusUpdate(id, params = []) {
    const n = params.length;
    const attrIds = new Int32Array(n);
    const attrValues = new Float64Array(n);
    for (let i = 0; i < n; i++) {
        attrIds[i] = num(params[i].id);
        attrValues[i] = num(params[i].value);
    }
    return C4.encodeStatusUpdate(id, attrIds, attrValues);
}

function stopMove(id, data) {
    const buffer = C4.encodeD5(0x47, id, data.locX, data.locY, data.locZ, data.head);
    if (packetTraceEnabled()) buffer.__packetTrace = `actor=${id}:at=${data.locX},${data.locY},${data.locZ}:head=${data.head}`;
    return buffer;
}

function walkAndRun(creatureId, movement) {
    const buffer = C4.encodeD3(0x2e, creatureId, movement, 0);
    if (packetTraceEnabled()) buffer.__packetTrace = `actor=${creatureId}:running=${movement ? 1 : 0}`;
    return buffer;
}

// --- Entity / Login / NPC / Pet Encoders ---

function userInfo(actor) {
    const ClanService = invoke('GameServer/Clan/ClanService');
    const EffectStore = invoke('GameServer/Effects/EffectStore');
    const EffectStats = invoke('GameServer/Effects/EffectStats');
    const clan = Pledge.clan(actor);
    const relation = (ClanService.isLeader(actor, clan) ? 0x40 : 0x00) | require('../../Siege/Runtime').relation(actor);
    const movement = movementInfo(actor);
    const pending = actor.session?.pendingActorTeleport;
    const destination = pending?.actor === actor ? pending.destination : null;
    const paperdollId = (slot) => actor.backpack.fetchPaperdollId(slot) || 0;
    const paperdollSelfId = (slot) => actor.backpack.fetchPaperdollSelfId(slot) || 0;
    const weaponId = paperdollId(7) || paperdollId(14);
    const weaponSelfId = paperdollSelfId(7) || paperdollSelfId(14);

    const ints = new Int32Array(92);
    ints[0] = num(destination?.locX ?? actor.fetchLocX());
    ints[1] = num(destination?.locY ?? actor.fetchLocY());
    ints[2] = num(destination?.locZ ?? actor.fetchLocZ());
    ints[3] = boatObjectId(actor);
    ints[4] = num(actor.fetchId());
    ints[5] = num(actor.fetchRace());
    ints[6] = num(actor.fetchSex());
    ints[7] = num(actor.fetchClassId());
    ints[8] = num(actor.fetchLevel());
    ints[9] = num(actor.fetchExp());
    ints[10] = num(EffectStats.baseStat(actor, 'STR'));
    ints[11] = num(EffectStats.baseStat(actor, 'DEX'));
    ints[12] = num(EffectStats.baseStat(actor, 'CON'));
    ints[13] = num(EffectStats.baseStat(actor, 'INT'));
    ints[14] = num(EffectStats.baseStat(actor, 'WIT'));
    ints[15] = num(EffectStats.baseStat(actor, 'MEN'));
    ints[16] = num(actor.fetchMaxHp());
    ints[17] = num(actor.fetchHp());
    ints[18] = num(actor.fetchMaxMp());
    ints[19] = num(actor.fetchMp());
    ints[20] = num(actor.fetchSp());
    for (let i = 0; i < 14; i++) ints[21 + i] = num(i === 7 ? weaponId : paperdollId(i));
    ints[35] = num(weaponId);
    ints[36] = num(paperdollId(16));
    for (let i = 0; i < 14; i++) ints[37 + i] = num(i === 7 ? weaponSelfId : paperdollSelfId(i));
    ints[51] = num(weaponSelfId);
    ints[52] = num(paperdollSelfId(16));
    ints[53] = num(actor.fetchCollectivePAtk());
    ints[54] = num(actor.fetchCollectiveAtkSpd());
    ints[55] = num(actor.fetchCollectivePDef());
    ints[56] = num(actor.fetchCollectiveEvasion());
    ints[57] = num(actor.fetchCollectiveAccur());
    ints[58] = num(actor.fetchCollectiveCritical());
    ints[59] = num(actor.fetchCollectiveMAtk());
    ints[60] = num(actor.fetchCollectiveCastSpd());
    ints[61] = num(actor.fetchCollectiveMDef());
    ints[62] = num(actor.fetchPvpFlag());
    ints[63] = num(actor.fetchKarma());
    ints[64] = movement.run;
    ints[65] = movement.walk;
    ints[66] = movement.swimRun;
    ints[67] = movement.swimWalk;
    ints[68] = num(actor.fetchHair());
    ints[69] = num(actor.fetchHairColor());
    ints[70] = num(actor.fetchFace());
    ints[71] = num(actor.fetchIsGM());
    ints[72] = Pledge.clanId(actor);
    ints[73] = Pledge.crestId(actor);
    ints[74] = Pledge.allyId(actor);
    ints[75] = Pledge.allyCrestId(actor);
    ints[76] = relation;
    ints[77] = actor.isFlying?.() ? 2 : actor.fetchMounted?.() || actor.mounted ? 1 : 0;
    ints[78] = num(actor.fetchPrivateStoreType());
    ints[79] = num(actor.fetchIsCrafter());
    ints[80] = num(actor.fetchPk());
    ints[81] = num(actor.fetchPvp());
    ints[82] = num(EffectStore.abnormalMask(actor));
    ints[83] = Pledge.privileges(actor);
    ints[84] = num(actor.fetchRecRemain());
    ints[85] = num(actor.fetchEvalScore());
    ints[86] = num(actor.fetchMountNpcId?.() || actor.mountNpcId || 0);
    ints[87] = num(InventoryLimits.forActor(actor));
    ints[88] = num(actor.fetchMaxCp());
    ints[89] = num(actor.fetchCp());
    ints[90] = actor.fetchMounted?.() || actor.mounted ? 0 : weaponEnchantEffect(actor);
    ints[91] = Pledge.largeCrestId(actor);

    const f64s = new Float64Array([
        num(actor.backpack.fetchTotalLoad()),
        num(actor.fetchMaxLoad()),
        movement.multiplier,
        num(actor.fetchAtkSpdMultiplier()),
        num(actor.fetchRadius()),
        num(actor.fetchSize())
    ]);
    const buffer = C4.encodeUserInfo(ints, f64s, actor.fetchName(), actor.fetchTitle(), cubicsArray(actor));
    Object.defineProperty(buffer, '__userInfoActor', { value: actor, enumerable: false });
    return buffer;
}

function charInfo(actor) {
    const EffectStore = invoke('GameServer/Effects/EffectStore');
    const boatId = boatObjectId(actor);
    const flying = actor.isFlying?.();
    const swimming = actor.stateWater === true && !boatId && !flying;
    const weaponDisplayId = actor.backpack.fetchPaperdollSelfId(7) || actor.backpack.fetchPaperdollSelfId(14) || 0;
    const movement = movementInfo(actor);
    const standingState = actor.state.fetchSeated() ? 0x00 : 0x01;
    const runningState = actor.state.fetchWalkin?.() ? 0x00 : 0x01;
    const deadState = actor.state.fetchDead?.() ? 0x01 : 0x00;
    const title = actor.fetchTitle();
    const privateStoreType = actor.fetchPrivateStoreType();

    const ints = toI32Array([
        actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ(), boatId, actor.fetchId(),
        actor.fetchRace(), actor.fetchSex(), actor.fetchClassId(),
        actor.backpack.fetchPaperdollSelfId(6), weaponDisplayId,
        actor.backpack.fetchPaperdollSelfId(8), actor.backpack.fetchPaperdollSelfId(9),
        actor.backpack.fetchPaperdollSelfId(10), actor.backpack.fetchPaperdollSelfId(11),
        actor.backpack.fetchPaperdollSelfId(12), actor.backpack.fetchPaperdollSelfId(16) || 0,
        actor.fetchPvpFlag(), actor.fetchKarma(), actor.fetchCollectiveCastSpd(), actor.fetchCollectiveAtkSpd(),
        movement.run, movement.walk, movement.swimRun, movement.swimWalk,
        actor.fetchHair(), actor.fetchHairColor(), actor.fetchFace(),
        Pledge.clanId(actor), Pledge.crestId(actor), Pledge.allyId(actor), Pledge.allyCrestId(actor),
        standingState, runningState, deadState,
        flying ? 2 : actor.fetchMounted?.() || actor.mounted ? 1 : 0, privateStoreType,
        EffectStore.abnormalMask(actor), swimming ? 1 : 0, actor.fetchEvalScore?.() || 0,
        actor.fetchMountNpcId?.() || actor.mountNpcId || 0,
        actor.fetchMounted?.() || actor.mounted ? 0 : weaponEnchantEffect(actor),
        Pledge.largeCrestId(actor)
    ]);
    const f64s = new Float64Array([
        movement.multiplier, num(actor.fetchAtkSpdMultiplier()), num(actor.fetchRadius()), num(actor.fetchSize())
    ]);
    const buffer = C4.encodeCharInfo(ints, f64s, actor.fetchName(), title, cubicsArray(actor));
    buffer.__characterActor = actor;
    if (packetTraceEnabled()) {
        buffer.__packetTrace = `char=${actor.fetchId()}:${actor.fetchName()}:store=${privateStoreType}:stand=${standingState}:run=${runningState}:baseRun=${movement.run}:baseWalk=${movement.walk}:moveMult=${movement.multiplier}:collectiveRun=${actor.fetchCollectiveRunSpd?.()}:combat=0:dead=${deadState}:titleLen=${title.length}`;
    }
    return buffer;
}
charInfo.movementInfo = movementInfo;

function npcInfo(npc) {
    const EffectStore = invoke('GameServer/Effects/EffectStore');
    const deadState = npc.state?.fetchDead?.() ? 0x01 : (npc.fetchStateDead() ? 0x01 : 0x00);
    const ints = toI32Array([
        npc.fetchId(), npc.fetchDispSelfId(), npc.fetchAttackable(),
        npc.fetchLocX(), npc.fetchLocY(), npc.fetchLocZ(), npc.fetchHead(),
        npc.fetchCollectiveCastSpd(), npc.fetchCollectiveAtkSpd(),
        npc.fetchCollectiveRunSpd(), npc.fetchCollectiveWalkSpd(),
        npc.fetchWeapon(), npc.fetchArmor(), npc.fetchShield(),
        npc.fetchStateRun(), npc.fetchStateAttack(), deadState, npc.fetchStateInvisible(),
        EffectStore.abnormalMask(npc)
    ]);
    const f64s = new Float64Array([num(npc.fetchAtkSpdMultiplier()), num(npc.fetchRadius()), num(npc.fetchSize())]);
    const buffer = C4.encodeNpcInfo(ints, f64s, npc.fetchName(), npc.fetchTitle());
    if (packetTraceEnabled()) buffer.__packetTrace = `npc=${npc.fetchId()}:${npc.fetchDispSelfId()}:${npc.fetchName()}`;
    return buffer;
}

function petInfo(summon, owner, val = 1) {
    const remaining = Number(summon.summonTimeRemaining);
    const total = Number(summon.summonTotalLifeTime);
    const currentFed = Number.isFinite(remaining) ? remaining : Number(summon.fetchCurrentFeed?.()) || 0;
    const maxFed = Number.isFinite(total) ? total : Number(summon.fetchMaxFeed?.()) || 0;
    const runSpeed = Number(summon.fetchCollectiveRunSpd?.()) || 0;
    const walkSpeed = Number(summon.fetchCollectiveWalkSpd?.()) || runSpeed;
    const selfId = Number(summon.fetchSelfId?.()) || 0;
    const rideable = summon.fetchIsPet?.() && [12526, 12527, 12528].includes(selfId) ? 1 : 0;

    const ints = toI32Array([
        summon.fetchIsPet?.() ? 2 : 1, summon.fetchId(), selfId,
        summon.fetchLocX(), summon.fetchLocY(), summon.fetchLocZ(), summon.fetchHead(),
        summon.fetchCollectiveCastSpd(), summon.fetchCollectiveAtkSpd(), runSpeed, walkSpeed,
        owner ? 1 : 0, summon.fetchStateRun?.() === false ? 0 : 1,
        summon.controlMode === 'attack' ? 1 : 0, summon.isDead?.() ? 1 : 0, val,
        owner?.fetchPvpFlag?.() || 0, owner?.fetchKarma?.() || 0, currentFed, maxFed,
        summon.fetchHp(), summon.fetchMaxHp(), summon.fetchMp(), summon.fetchMaxMp(),
        summon.fetchSp?.() || 0, summon.fetchLevel(), summon.fetchExp?.() || 0,
        summon.fetchExpForThisLevel?.() || 0, summon.fetchExpForNextLevel?.() || 0,
        summon.fetchLoad?.() || 0, summon.fetchMaxLoad?.() || 0,
        summon.fetchCollectivePAtk(), summon.fetchCollectivePDef(),
        summon.fetchCollectiveMAtk(), summon.fetchCollectiveMDef(),
        summon.fetchCollectiveAccur(), summon.fetchCollectiveEvasion(),
        summon.fetchCollectiveCritical?.() ?? summon.fetchCritical?.() ?? 0, rideable
    ]);
    return C4.encodePetInfo(ints, summon.fetchRadius(), summon.fetchSize(), summon.fetchName(), summon.fetchTitle());
}

function petStatusUpdate(summon) {
    const remaining = Number(summon.summonTimeRemaining);
    const total = Number(summon.summonTotalLifeTime);
    const ints = toI32Array([
        summon.fetchIsPet?.() ? 2 : 1, summon.fetchId(),
        summon.fetchLocX(), summon.fetchLocY(), summon.fetchLocZ(),
        Number.isFinite(remaining) ? remaining : Number(summon.fetchCurrentFeed?.()) || 0,
        Number.isFinite(total) ? total : Number(summon.fetchMaxFeed?.()) || 0,
        summon.fetchHp(), summon.fetchMaxHp(), summon.fetchMp(), summon.fetchMaxMp(),
        summon.fetchLevel(), summon.fetchExp?.() || 0,
        summon.fetchExpForThisLevel?.() || 0, summon.fetchExpForNextLevel?.() || 0
    ]);
    return C4.encodePetStatusUpdate(ints);
}

function charSelectInfo(characters) {
    const n = characters.length;
    const names = new Array(n);
    const usernames = new Array(n);
    const ints = new Int32Array(n * 47);
    const f64s = new Float64Array(n * 4);
    for (let idx = 0; idx < n; idx++) {
        const ch = characters[idx];
        const bi = idx * 47, bf = idx * 4;
        const pid = (slot) => ch.paperdoll[slot]?.id || 0;
        const psid = (slot) => ch.paperdoll[slot]?.selfId || 0;
        names[idx] = String(ch.name ?? '');
        usernames[idx] = String(ch.username ?? '');
        ints[bi] = num(ch.id);
        ints[bi + 1] = num(ch.sex);
        ints[bi + 2] = num(ch.race);
        ints[bi + 3] = num(ch.classId);
        ints[bi + 4] = num(ch.locX);
        ints[bi + 5] = num(ch.locY);
        ints[bi + 6] = num(ch.locZ);
        ints[bi + 7] = num(ch.sp);
        ints[bi + 8] = num(ch.exp);
        ints[bi + 9] = num(ch.level);
        ints[bi + 10] = num(ch.karma);
        for (let s = 0; s < 14; s++) ints[bi + 11 + s] = num(pid(s));
        ints[bi + 25] = num(pid(7) || pid(14));
        ints[bi + 26] = 0;
        for (let s = 0; s < 14; s++) ints[bi + 27 + s] = num(psid(s));
        ints[bi + 41] = num(psid(7) || psid(14));
        ints[bi + 42] = 0;
        ints[bi + 43] = num(ch.hair);
        ints[bi + 44] = num(ch.hairColor);
        ints[bi + 45] = num(ch.face);
        ints[bi + 46] = weaponEnchantEffect(ch);
        f64s[bf] = num(ch.hp);
        f64s[bf + 1] = num(ch.mp);
        f64s[bf + 2] = num(ch.maxHp);
        f64s[bf + 3] = num(ch.maxMp);
    }
    return C4.encodeCharSelectInfo(names, usernames, ints, f64s);
}

function charSelected(actor) {
    const GameTime = invoke('GameServer/World/GameTime');
    const ints = toI32Array([
        actor.fetchId(), Pledge.clanId(actor), actor.fetchSex(), actor.fetchRace(),
        actor.fetchClassId(), actor.fetchIsActive(), actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ(),
        actor.fetchSp(), actor.fetchExp(), actor.fetchLevel(), actor.fetchKarma(), actor.fetchPk(),
        actor.fetchInt(), actor.fetchStr(), actor.fetchCon(), actor.fetchMen(), actor.fetchDex(), actor.fetchWit(),
        GameTime.gameMinute()
    ]);
    return C4.encodeCharSelected(ints, actor.fetchHp(), actor.fetchMp(), actor.fetchName(), actor.fetchTitle());
}

// --- Economy / Inventory / Trade / Warehouse / Private Store / Recipe Encoders ---

function packItemListRows(items) {
    const ItemSlot = invoke('GameServer/Item/ItemSlot');
    const rows = new Float64Array(items.length * 8);
    for (let i = 0; i < items.length; i++) {
        const it = items[i], b = i * 8;
        rows[b] = num(it.fetchClass1());
        rows[b + 1] = num(it.fetchId());
        rows[b + 2] = num(it.fetchSelfId());
        rows[b + 3] = num(it.fetchAmount());
        rows[b + 4] = num(it.fetchClass2());
        rows[b + 5] = num(it.fetchEquipped());
        rows[b + 6] = num(ItemSlot.bodyPart(it));
        rows[b + 7] = enchantNum(it.fetchEnchantLevel?.() || 0);
    }
    return rows;
}

function itemsList(items, popup = false) {
    const WireD = invoke('Packet/WireD');
    const safe = (Array.isArray(items) ? items : []).filter((it) => (
        it && WireD.isRepresentable(it.fetchId?.()) && WireD.isRepresentable(it.fetchSelfId?.())
    ));
    return C4.encodeItemsList(popup, packItemListRows(safe));
}

function petItemList(items) {
    const WireD = invoke('Packet/WireD');
    const visible = (items || []).filter((it) => (
        it && WireD.isRepresentable(it.fetchId?.()) && WireD.isRepresentable(it.fetchSelfId?.())
    ));
    return C4.encodePetItemList(packItemListRows(visible));
}

function packTradeRow(item, amount) {
    const ItemSlot = invoke('GameServer/Item/ItemSlot');
    return new Float64Array([
        num(item.fetchClass1()), num(item.fetchId()), num(item.fetchSelfId()),
        num(amount), num(item.fetchClass2()), num(ItemSlot.bodyPart(item)),
        enchantNum(item.fetchEnchantLevel?.() || 0)
    ]);
}

function tradeStart(partnerActor, items) {
    const WireD = invoke('Packet/WireD');
    const ItemSlot = invoke('GameServer/Item/ItemSlot');
    const isTradable = invoke('GameServer/Bot/BotTradeService').isTradableItem;
    const tradable = (items || []).filter((it) => (
        it && isTradable(it) && WireD.isRepresentable(it.fetchId?.()) && WireD.isRepresentable(it.fetchSelfId?.())
    ));
    const rows = new Float64Array(tradable.length * 7);
    for (let i = 0; i < tradable.length; i++) {
        const it = tradable[i], b = i * 7;
        rows[b] = num(it.fetchClass1());
        rows[b + 1] = num(it.fetchId());
        rows[b + 2] = num(it.fetchSelfId());
        rows[b + 3] = num(it.fetchAmount());
        rows[b + 4] = num(it.fetchClass2());
        rows[b + 5] = num(ItemSlot.bodyPart(it));
        rows[b + 6] = enchantNum(it.fetchEnchantLevel?.() || 0);
    }
    return C4.encodeTradeStart(partnerActor.fetchId(), rows);
}

function packWarehouseRows(items) {
    const ItemSlot = invoke('GameServer/Item/ItemSlot');
    const rows = new Float64Array(items.length * 7);
    for (let i = 0; i < items.length; i++) {
        const it = items[i], b = i * 7;
        rows[b] = num(it.fetchClass1());
        rows[b + 1] = num(it.fetchId());
        rows[b + 2] = num(it.fetchSelfId());
        rows[b + 3] = num(it.fetchAmount());
        rows[b + 4] = num(it.fetchClass2());
        rows[b + 5] = num(ItemSlot.bodyPart(it));
        rows[b + 6] = enchantNum(it.fetchEnchantLevel?.() || 0);
    }
    return rows;
}

function sellList(rows, adena) {
    const ItemSlot = invoke('GameServer/Item/ItemSlot');
    const packed = new Float64Array(rows.length * 7);
    for (let i = 0; i < rows.length; i++) {
        const r = rows[i], it = r.item, b = i * 7;
        packed[b] = num(it.fetchClass1());
        packed[b + 1] = num(it.fetchId());
        packed[b + 2] = num(it.fetchSelfId());
        packed[b + 3] = num(r.amount);
        packed[b + 4] = num(it.fetchClass2());
        packed[b + 5] = num(ItemSlot.bodyPart(it));
        packed[b + 6] = num(r.price);
    }
    return C4.encodeSellList(adena, packed);
}

function purchaseList(items, adena, listId = 0) {
    const ItemSlot = invoke('GameServer/Item/ItemSlot');
    const packed = new Float64Array(items.length * 8);
    for (let i = 0; i < items.length; i++) {
        const it = items[i], b = i * 8;
        packed[b] = num(it.fetchClass1());
        packed[b + 1] = num(it.fetchId());
        packed[b + 2] = num(it.fetchSelfId());
        packed[b + 3] = num(it.fetchAmount());
        packed[b + 4] = num(it.fetchClass2());
        packed[b + 5] = num(ItemSlot.bodyPart(it));
        packed[b + 6] = enchantNum(it.fetchEnchantLevel?.() || 0);
        packed[b + 7] = num(it.fetchPrice());
    }
    return C4.encodePurchaseList(adena, listId, packed);
}

function multiSellList(listId, rows, page = 1, finished = true) {
    const Data = invoke('GameServer/DataCache');
    const Item = invoke('GameServer/Item/Item');
    const ItemSlot = invoke('GameServer/Item/ItemSlot');
    const itemFor = (entry) => {
        const template = ItemTemplateIndex.find(Data.items, entry.selfId);
        if (!template) throw Error(`Missing multisell item ${entry.selfId}`);
        return new Item(0, utils.crushOb(template));
    };
    const entries = new Int32Array(rows.length * 6);
    const ingFlat = [];
    for (let index = 0; index < rows.length; index++) {
        const row = rows[index], b = index * 6;
        const product = itemFor(row.result);
        const slot = product.fetchSlot();
        const bodyPart = [1, 4].includes(slot) ? (2 ** slot) + (2 ** (slot + 1)) : ItemSlot.bodyPart(product);
        entries[b] = ((page - 1) * MULTISELL_PAGE_SIZE + index + 1) * 100000;
        entries[b + 1] = num(product.fetchSelfId());
        entries[b + 2] = num(bodyPart);
        entries[b + 3] = num(product.fetchClass2());
        entries[b + 4] = num(row.result.amount);
        entries[b + 5] = row.required.length;
        for (const req of row.required) {
            const ing = itemFor(req);
            ingFlat.push(num(ing.fetchSelfId()), num(ing.fetchClass2()), num(req.amount));
        }
    }
    return C4.encodeMultiSellList(listId, page, finished, MULTISELL_PAGE_SIZE, entries, Int32Array.from(ingFlat));
}
multiSellList.PAGE_SIZE = MULTISELL_PAGE_SIZE;

function privateStoreListBuy(merchant, rows, adena) {
    const DataCache = invoke('GameServer/DataCache');
    const WireD = invoke('Packet/WireD');
    const ItemSlot = invoke('GameServer/Item/ItemSlot');
    const refPrice = (item) => {
        const tpl = ItemTemplateIndex.findRequired(DataCache.items || [], item.fetchSelfId());
        const tplPrice = WireD.isRepresentable(tpl?.template?.price) ? Number(tpl.template.price) : null;
        if (tplPrice !== null) return tplPrice;
        return WireD.isRepresentable(item.fetchPrice?.()) ? Number(item.fetchPrice()) : null;
    };
    const safe = [];
    for (const row of (Array.isArray(rows) ? rows : [])) {
        const it = row?.item;
        if (
            !it
            || !WireD.isRepresentable(it.fetchId?.())
            || !WireD.isRepresentable(it.fetchSelfId?.())
            || !WireD.isRepresentable(row.amount)
        ) continue;
        const rp = refPrice(it);
        if (rp === null) continue;
        const bp = WireD.bounded(ItemSlot.bodyPart(it));
        if (
            WireD.isRepresentable(bp)
            && WireD.isRepresentable(it.fetchClass2?.())
            && WireD.isRepresentable(row.price)
        ) {
            safe.push({ row, it, rp, bp });
        }
    }
    const packed = new Float64Array(safe.length * 8);
    for (let i = 0; i < safe.length; i++) {
        const { row, it, rp, bp } = safe[i], b = i * 8;
        packed[b] = num(it.fetchId());
        packed[b + 1] = num(it.fetchSelfId());
        packed[b + 2] = enchantNum(it.fetchEnchantLevel?.() || 0);
        packed[b + 3] = num(row.amount);
        packed[b + 4] = rp;
        packed[b + 5] = bp;
        packed[b + 6] = num(it.fetchClass2());
        packed[b + 7] = num(row.price);
    }
    return C4.encodePrivateStoreListBuy(merchant.fetchId(), adena, packed);
}

function privateStoreListSell(seller, customer) {
    const ItemSlot = invoke('GameServer/Item/ItemSlot');
    const store = seller.fetchPrivateStore?.() || { items: [] };
    const rows = (store.items || []).map((row) => ({ row, item: seller.backpack.fetchItemRaw(row.objectId) }))
        .filter(({ row, item }) => item && !item.fetchEquipped() && item.fetchAmount() >= row.count);
    const packed = new Float64Array(rows.length * 8);
    for (let i = 0; i < rows.length; i++) {
        const { row, item } = rows[i], b = i * 8;
        packed[b] = num(item.fetchClass2());
        packed[b + 1] = num(item.fetchId());
        packed[b + 2] = num(item.fetchSelfId());
        packed[b + 3] = num(row.count);
        packed[b + 4] = enchantNum(item.fetchEnchantLevel?.() || 0);
        packed[b + 5] = num(ItemSlot.bodyPart(item));
        packed[b + 6] = num(row.price);
        packed[b + 7] = num(item.fetchPrice());
    }
    return C4.encodePrivateStoreListSell(seller.fetchId(), Boolean(store.packageSale), customer.backpack.fetchTotalAdena(), packed);
}

function privateStoreManageListBuy(actor, store) {
    const DataCache = invoke('GameServer/DataCache');
    const ItemSlot = invoke('GameServer/Item/ItemSlot');
    const candidates = actor.backpack.fetchItems().filter((it) => it.fetchSelfId() !== 57);
    const candBuf = new Float64Array(candidates.length * 5);
    for (let i = 0; i < candidates.length; i++) {
        const it = candidates[i], b = i * 5;
        candBuf[b] = num(it.fetchSelfId());
        candBuf[b + 1] = num(it.fetchAmount());
        candBuf[b + 2] = num(it.fetchPrice());
        candBuf[b + 3] = num(ItemSlot.bodyPart(it));
        candBuf[b + 4] = num(it.fetchClass2());
    }
    const rows = (store?.items || [])
        .map((row) => ({ row, template: ItemTemplateIndex.find(DataCache.items, row.selfId) }))
        .filter((e) => e.template);
    const rowBuf = new Float64Array(rows.length * 7);
    for (let i = 0; i < rows.length; i++) {
        const { row, template } = rows[i], b = i * 7;
        const kind = String(template.template?.kind || '');
        const slot = template.etc?.slot;
        const tplItem = {
            fetchSelfId: () => template.selfId ?? row.selfId,
            isWearable: () => (kind ? ['Armor', 'Weapon'].includes(kind.split('.')[0]) : Number.isInteger(slot)),
            fetchSlot: () => slot ?? 0
        };
        rowBuf[b] = num(row.selfId);
        rowBuf[b + 1] = enchantNum(row.enchant || 0);
        rowBuf[b + 2] = num(row.count);
        rowBuf[b + 3] = num(template.template?.price || 0);
        rowBuf[b + 4] = num(ItemSlot.bodyPart(tplItem));
        rowBuf[b + 5] = num(template.template?.class2 || 0);
        rowBuf[b + 6] = num(row.price);
    }
    return C4.encodePrivateStoreManageListBuy(actor.fetchId(), actor.backpack.fetchTotalAdena(), candBuf, rowBuf);
}

function privateStoreManageListSell(actor, store) {
    const ItemSlot = invoke('GameServer/Item/ItemSlot');
    const listed = new Map((store?.items || []).map((row) => [Number(row.objectId), row]));
    const available = actor.backpack.fetchItems().filter((it) => !it.fetchEquipped() && it.fetchSelfId() !== 57);
    const availBuf = new Float64Array(available.length * 7);
    for (let i = 0; i < available.length; i++) {
        const it = available[i], b = i * 7;
        availBuf[b] = num(it.fetchClass2());
        availBuf[b + 1] = num(it.fetchId());
        availBuf[b + 2] = num(it.fetchSelfId());
        availBuf[b + 3] = num(it.fetchAmount());
        availBuf[b + 4] = enchantNum(it.fetchEnchantLevel?.() || 0);
        availBuf[b + 5] = num(ItemSlot.bodyPart(it));
        availBuf[b + 6] = num(listed.get(Number(it.fetchId()))?.price || it.fetchPrice());
    }
    const current = (store?.items || [])
        .map((row) => ({ row, item: actor.backpack.fetchItemRaw(row.objectId) }))
        .filter((e) => e.item);
    const curBuf = new Float64Array(current.length * 8);
    for (let i = 0; i < current.length; i++) {
        const { row, item } = current[i], b = i * 8;
        curBuf[b] = num(item.fetchClass2());
        curBuf[b + 1] = num(item.fetchId());
        curBuf[b + 2] = num(item.fetchSelfId());
        curBuf[b + 3] = num(row.count);
        curBuf[b + 4] = enchantNum(item.fetchEnchantLevel?.() || 0);
        curBuf[b + 5] = num(ItemSlot.bodyPart(item));
        curBuf[b + 6] = num(row.price);
        curBuf[b + 7] = num(item.fetchPrice());
    }
    return C4.encodePrivateStoreManageListSell(
        actor.fetchId(), Boolean(store?.packageSale), actor.backpack.fetchTotalAdena(), availBuf, curBuf
    );
}

function recipeBookItemList(actor, dwarven) {
    const recipes = actor?.backpack?.fetchRecipeBook?.(actor, dwarven ? 'dwarven' : 'common') || [];
    const ids = new Int32Array(recipes.length);
    for (let i = 0; i < recipes.length; i++) ids[i] = Number(recipes[i].recipeId) || 0;
    return C4.encodeRecipeBookItemList(Boolean(dwarven), Math.max(0, Number(actor?.fetchMaxMp?.()) || 0), ids);
}

function recipeShopManageList(actor) {
    const shop = (actor.model || actor).manufactureShop || { type: 'dwarven', entries: [] };
    const recipes = actor.backpack.fetchRecipeBook(actor, shop.type);
    const entries = shop.entries;
    const recipeIds = new Float64Array(recipes.length);
    for (let i = 0; i < recipes.length; i++) recipeIds[i] = num(recipes[i].recipeId);
    const entryBuf = new Float64Array(entries.length * 2);
    for (let i = 0; i < entries.length; i++) {
        entryBuf[i * 2] = num(entries[i].recipeId);
        entryBuf[i * 2 + 1] = num(entries[i].price);
    }
    return C4.encodeRecipeShopManageList(shop.type === 'dwarven', actor.fetchMp(), actor.fetchMaxMp(), recipeIds, entryBuf);
}

function recipeShopSellList(crafter, customer) {
    const entries = (crafter.model || crafter).manufactureShop?.entries || [];
    const entryBuf = new Float64Array(entries.length * 2);
    for (let i = 0; i < entries.length; i++) {
        entryBuf[i * 2] = num(entries[i].recipeId);
        entryBuf[i * 2 + 1] = num(entries[i].price);
    }
    return C4.encodeRecipeShopSellList(
        crafter.fetchId(), crafter.fetchMp(), crafter.fetchMaxMp(), customer.backpack.fetchTotalAdena(), entryBuf
    );
}

// --- Social / Clan / Party / Skill / Buff / Quest / Henna / Macro / HTML Encoders ---

function packEffectTriples(list) {
    const out = new Int32Array(list.length * 3);
    for (let i = 0; i < list.length; i++) {
        const e = list[i], b = i * 3;
        out[b] = num(e.id);
        out[b + 1] = num(e.level);
        out[b + 2] = num(e.duration);
    }
    return out;
}

function abnormalStatusUpdate(buffs = []) {
    const EffectStore = invoke('GameServer/Effects/EffectStore');
    const limited = EffectStore.limitPacketEffects(buffs, EffectStore.SELF_PACKET_LIMIT);
    return C4.encodeAbnormalStatusUpdate(packEffectTriples(limited));
}
abnormalStatusUpdate.fromActor = function(actor) {
    const EffectStore = invoke('GameServer/Effects/EffectStore');
    return abnormalStatusUpdate(EffectStore.packetEffects(actor, { includeShortBuffs: false }));
};

function partySpelled(objectId, effects = [], summon = 0) {
    const EffectStore = invoke('GameServer/Effects/EffectStore');
    const limited = EffectStore.limitPacketEffects(effects, EffectStore.PARTY_PACKET_LIMIT);
    return C4.encodePartySpelled(summon, objectId, packEffectTriples(limited));
}
partySpelled.fromActor = function(actor, summon = 0) {
    const EffectStore = invoke('GameServer/Effects/EffectStore');
    return partySpelled(actor.fetchId(), EffectStore.packetEffects(actor), summon);
};

function etcStatusUpdate(actor) {
    return C4.encodeEtcStatusUpdate(
        Math.round(Number(actor.fetchCharges?.()) || 0),
        Math.round(Number(actor.fetchWeightPenalty?.()) || 0),
        actor.fetchMessageRefusal?.() || actor.fetchChatBanned?.() ? 1 : 0,
        actor.fetchInsideDangerArea?.() ? 1 : 0,
        Math.min(Math.round(Number(actor.fetchExpertisePenalty?.()) || 0), 1)
    );
}

function hennaEquipList(adena, hennas) {
    const rows = new Int32Array(hennas.length * 5);
    for (let i = 0; i < hennas.length; i++) {
        const h = hennas[i], b = i * 5;
        if (h.owned) {
            rows[b] = 1;
            rows[b + 1] = num(h.symbolId);
            rows[b + 2] = num(h.dyeSelfId);
            rows[b + 3] = num(h.dyeAmount);
            rows[b + 4] = num(h.price);
        }
    }
    return C4.encodeHennaEquipList(Number(adena) || 0, rows);
}

function hennaInfo(session) {
    const totals = session.actor.hennaStats || {};
    const drawn = (Array.isArray(session.hennas) ? session.hennas : []).filter(Boolean);
    const stats = toI32Array([
        totals.INT || 0, totals.STR || 0, totals.CON || 0,
        totals.MEN || 0, totals.DEX || 0, totals.WIT || 0
    ]);
    return C4.encodeHennaInfo(stats, toI32Array(drawn));
}

function hennaItemInfo(actor, symbol, adena) {
    const cur = [
        num(actor.fetchInt()), num(actor.fetchStr()), num(actor.fetchCon()),
        num(actor.fetchMen()), num(actor.fetchDex()), num(actor.fetchWit())
    ];
    const deltas = [symbol.INT, symbol.STR, symbol.CON, symbol.MEN, symbol.DEX, symbol.WIT];
    const proj = new Int32Array(6);
    for (let i = 0; i < 6; i++) proj[i] = ((cur[i] || 0) + num(deltas[i] || 0)) & 0xff;
    return C4.encodeHennaItemInfo(
        symbol.id, symbol.dyeSelfId, symbol.dyeAmount, symbol.price, Number(adena) || 0,
        toI32Array(cur), proj
    );
}

function macroPacket(macro, count, revision) {
    if (!macro) return C4.encodeMacroListPacket(revision, count, false, 0, '', '', '', 0, EMPTY_I32, []);
    const cmds = macro.commands;
    const cmdInts = new Int32Array(cmds.length * 3);
    const cmdStrings = new Array(cmds.length);
    for (let i = 0; i < cmds.length; i++) {
        const c = cmds[i], b = i * 3;
        cmdInts[b] = num(c.type);
        cmdInts[b + 1] = num(c.d1);
        cmdInts[b + 2] = num(c.d2);
        cmdStrings[i] = String(c.command ?? '');
    }
    return C4.encodeMacroListPacket(
        revision, count, true, macro.id, macro.name, macro.descr, macro.acronym, macro.icon, cmdInts, cmdStrings
    );
}

function macroList(macros, revision) {
    if (!macros.length) return [macroPacket(null, 0, revision)];
    return macros.map((m) => macroPacket(m, macros.length, revision));
}

function npcHtml(id, html) {
    const source = String(html || '');
    const safeHtml = source.length > MAX_NPC_HTML_LENGTH
        ? '<html><body>Page is too large. Please reopen this window.</body></html>'
        : source;
    if (source.length > MAX_NPC_HTML_LENGTH) {
        utils.infoWarn('NpcHtml', 'blocked oversized C4 HTML id=%d chars=%d limit=%d', id, source.length, MAX_NPC_HTML_LENGTH);
    }
    const buffer = C4.encodeNpcHtml(id, safeHtml);
    if (packetTraceEnabled()) buffer.__packetTrace = `id=${id}:chars=${safeHtml.length}${safeHtml === source ? '' : ':truncated'}`;
    return buffer;
}
npcHtml.MAX_NPC_HTML_LENGTH = MAX_NPC_HTML_LENGTH;

function partySmallWindowAll(partyLeaderId, distribution, members) {
    const names = new Array(members.length);
    const ints = new Int32Array(members.length * 9);
    for (let i = 0; i < members.length; i++) {
        const m = members[i], b = i * 9;
        names[i] = String(m.fetchName() ?? '');
        ints[b] = num(m.fetchId());
        ints[b + 1] = Math.round(num(m.fetchCp()));
        ints[b + 2] = Math.round(num(m.fetchMaxCp()));
        ints[b + 3] = Math.round(num(m.fetchHp()));
        ints[b + 4] = Math.round(num(m.fetchMaxHp()));
        ints[b + 5] = Math.round(num(m.fetchMp()));
        ints[b + 6] = Math.round(num(m.fetchMaxMp()));
        ints[b + 7] = num(m.fetchLevel());
        ints[b + 8] = num(m.fetchClassId());
    }
    return C4.encodePartySmallWindowAll(partyLeaderId, distribution, names, ints);
}

function partySmallWindowUpdate(member) {
    return C4.encodePartySmallWindowUpdate(
        member.fetchId(), member.fetchName(),
        Math.round(num(member.fetchCp())), Math.round(num(member.fetchMaxCp())),
        Math.round(num(member.fetchHp())), Math.round(num(member.fetchMaxHp())),
        Math.round(num(member.fetchMp())), Math.round(num(member.fetchMaxMp())),
        member.fetchLevel(), member.fetchClassId()
    );
}

function pledgeShowInfoUpdate(clan) {
    const leaderLevel = clan.members.find((m) => Number(m.id) === Number(clan.leaderId))?.level || 0;
    const buffer = C4.encodePledgeShowInfoUpdate(
        clan.id, clan.crestId || 0, clan.level || 0,
        require('../../Siege/Runtime').castleFor(clan.id),
        require('../../ClanHall/Runtime').owned(clan.id)?.id || 0,
        leaderLevel, clan.dissolvingExpiryTime > Date.now() ? 3 : 0,
        clan.allyId || 0, clan.allyName || '', clan.allyCrestId || 0
    );
    if (packetTraceEnabled()) buffer.__packetTrace = `clan=${clan.id}:level=${clan.level}:members=${clan.members.length}`;
    return buffer;
}

function pledgeShowMemberListAll(clan, activeActor) {
    const activeId = Number(activeActor?.fetchId?.() || 0);
    const members = clan.members || [];
    const visible = members.filter((m) => Number(m.id) !== activeId);
    const leader = members.find((m) => Number(m.id) === Number(clan.leaderId));
    const header = toI32Array([
        clan.id, clan.crestId || 0, clan.level || 0,
        require('../../Siege/Runtime').castleFor(clan.id),
        require('../../ClanHall/Runtime').owned(clan.id)?.id || 0,
        Number(activeActor?.fetchLevel?.() || 0),
        clan.dissolvingExpiryTime > Date.now() ? 3 : 0,
        clan.allyId || 0, clan.allyCrestId || 0
    ]);
    const names = new Array(visible.length);
    const ints = new Int32Array(visible.length * 3);
    for (let i = 0; i < visible.length; i++) {
        const m = visible[i], b = i * 3;
        names[i] = String(m.name ?? '');
        ints[b] = num(m.level);
        ints[b + 1] = num(m.classId);
        ints[b + 2] = num(Pledge.memberOnlineObjectId(m));
    }
    const buffer = C4.encodePledgeShowMemberListAll(
        header, clan.name || '', leader?.name || activeActor?.fetchName?.() || '', clan.allyName || '', names, ints
    );
    if (packetTraceEnabled()) {
        buffer.__packetTrace = `clan=${clan.id}:${clan.name}:members=${members.length}:visible=${visible.length}:active=${activeId}`;
    }
    return buffer;
}

function pledgeShowMemberListUpdate(actorOrMember) {
    const m = actorOrMember || {};
    const val = (fetcher, key, fallback = 0) => (m[fetcher] ? m[fetcher]() : (m[key] ?? fallback));
    return C4.encodePledgeShowMemberListUpdate(
        val('fetchName', 'name', ''),
        val('fetchLevel', 'level', 0),
        val('fetchClassId', 'classId', 0),
        Pledge.memberOnlineObjectId({ id: val('fetchId', 'id', 0) })
    );
}

function questList(quests = []) {
    const entries = new Int32Array(quests.length * 2);
    for (let i = 0; i < quests.length; i++) {
        entries[i * 2] = num(quests[i].id);
        entries[i * 2 + 1] = num(quests[i].condition);
    }
    return C4.encodeQuestList(entries);
}

function relationFor(actor, viewer = null) {
    const clanId = Number(actor?.fetchClanId?.() || 0);
    if (clanId === 0) return 0x00;
    const ClanService = invoke('GameServer/Clan/ClanService');
    const clan = ClanService.findById(clanId) || actor?.fetchClan?.();
    let relation = RELATION_CLAN_MEMBER;
    if (ClanService.isLeader(actor, clan)) relation |= RELATION_LEADER;
    if (viewer) {
        const war = invoke('GameServer/Clan/ClanWarRuntime').between(viewer, actor);
        if (war.outgoing) relation |= RELATION_1SIDED_WAR;
        if (war.mutual) relation |= RELATION_MUTUAL_WAR;
    }
    return relation | require('../../Siege/Runtime').relation(actor, viewer);
}

function relationChanged(actor, viewer = null) {
    const relation = relationFor(actor, viewer);
    const autoAttackable = (actor.fetchKarma() > 0 || actor.fetchPvpFlag() > 0
        || (viewer && require('../../Siege/Runtime').enemies(viewer, actor))) ? 1 : 0;
    const buffer = C4.encodeRelationChanged(actor.fetchId(), relation, autoAttackable, actor.fetchKarma(), actor.fetchPvpFlag());
    buffer.__relationActor = actor;
    if (packetTraceEnabled()) buffer.__packetTrace = `actor=${actor.fetchId()}:${actor.fetchName()}:relation=${relation}`;
    return buffer;
}
relationChanged.RELATION_CLAN_MEMBER = RELATION_CLAN_MEMBER;
relationChanged.RELATION_LEADER = RELATION_LEADER;
relationChanged.RELATION_MUTUAL_WAR = RELATION_MUTUAL_WAR;
relationChanged.RELATION_1SIDED_WAR = RELATION_1SIDED_WAR;
relationChanged.relationFor = relationFor;

function shortcutInit(shortcuts, skillset) {
    const entries = new Int32Array(shortcuts.length * 5);
    for (let i = 0; i < shortcuts.length; i++) {
        const sc = shortcuts[i], b = i * 5;
        entries[b] = num(sc.kind);
        entries[b + 1] = num(sc.slot);
        entries[b + 2] = num(sc.id);
        entries[b + 3] = sc.kind === 2 ? num(skillset.fetchSkill(sc.id)?.fetchLevel() ?? 1) : 0;
        entries[b + 4] = num(sc.unknown);
    }
    return C4.encodeShortcutInit(entries);
}

function skillsList(skills, actor) {
    const C4ArmorSets = invoke('GameServer/Items/C4ArmorSets');
    const setIds = actor ? C4ArmorSets.skillIds(actor).filter(id => !skills.some(s => s.fetchSelfId() === id)) : [];
    const entries = new Int32Array((skills.length + setIds.length) * 3);
    for (let i = 0; i < skills.length; i++) {
        const s = skills[i], b = i * 3;
        entries[b] = num(s.fetchPassive());
        entries[b + 1] = num(s.fetchLevel());
        entries[b + 2] = num(s.fetchSelfId());
    }
    for (let i = 0; i < setIds.length; i++) {
        const b = (skills.length + i) * 3;
        entries[b] = 1;
        entries[b + 1] = 1;
        entries[b + 2] = num(setIds[i]);
    }
    return C4.encodeSkillsList(entries);
}

module.exports = {
    beginRotation: (objectId, heading, side = 1, speed = 65535) => C4.encodeD4(0x62, objectId, heading, side, speed),
    stopRotation: (objectId, heading, speed = 65535) => C4.encodeStopRotation(objectId, heading, speed),
    skillCoolTime,
    validateLocation: (id, loc) => C4.encodeD5(0x61, id, loc.locX, loc.locY, loc.locZ, loc.head),
    exStorageMaxCount,
    ride: (actor, mounted) => C4.encodeRide(
        actor.fetchId(), Boolean(mounted),
        mounted ? actor.fetchMountNpcId?.() || actor.pet?.fetchSelfId() || 0 : 0
    ),
    petItemList,
    actionFailed: () => C4.encodeEmpty(0x25),
    autoSoulShot: (selfId, enabled) => C4.encodeAutoSoulShot(selfId, Boolean(enabled)),
    addShortcut: (data) => C4.encodeAddShortcut(
        data.kind, data.slot, data.id, data.kind === 2 ? data.level : 0, data.unknown
    ),
    askForTeamUp: (name, distribution) => C4.encodeAskForTeamUp(name, distribution),
    askJoinPledge: (requestorId, clanName) => C4.encodeDString(0x32, requestorId, clanName),
    hennaEquipList,
    hennaItemInfo,
    hennaInfo,
    attack,
    autoAttackStart: (id) => C4.encodeD1(0x2b, id),
    autoAttackStop: (id) => C4.encodeD1(0x2c, id),
    charCreateFail: (errorCode) => C4.encodeD1(0x1a, errorCode),
    charCreateSuccess: () => C4.encodeD1(0x19, 0x01),
    charInfo,
    charSelected,
    charSelectInfo,
    charTemplates: () => C4.encodeD1(0x17, 0x00),
    changeWaitType,
    cipherInit: () => C4.encodeCipherInit(),
    chooseInventoryItem: (itemId) => C4.encodeD1(0x6f, itemId),
    consoleText: (textId, params) => C4.encodeConsoleText(textId, params),
    deleteOb: (id) => C4.encodeD2(0x12, id, 0x00),
    destDeselected: (actor) => C4.encodeD4(
        0x2a, actor.fetchId(), actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ()
    ),
    destSelected: (id, lvlDiff = 0) => C4.encodeDestSelected(id, lvlDiff),
    die: (id, sweepable = false, clanHall = false, castle = false, headquarters = false) => C4.encodeDie(
        id, Boolean(sweepable), Boolean(clanHall), Boolean(castle), Boolean(headquarters)
    ),
    dice: (actor, selfId, number) => C4.encodeDice(
        actor.fetchId(), selfId, number, actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ()
    ),
    etcStatusUpdate,
    enchantResult: (result) => C4.encodeD1(0x81, Number(result) || 0),
    itemsList,
    macroList,
    magicSkillCanceld,
    magicSkillLaunched,
    logoutSuccess: () => C4.encodeEmpty(0x7e),
    moveToLocation,
    moveToPawn,
    npcHtml,
    multiSellList,
    npcInfo,
    radarControl: (showRadar, type, locX, locY, locZ) => C4.encodeD5(0xeb, showRadar, type, locX, locY, locZ),
    petStatusShow: (summonType = 1) => C4.encodeD1(0xb0, summonType),
    petInfo,
    petStatusUpdate,
    playSound: (sound) => C4.encodePlaySound(sound),
    pickupItem: (actorId, item) => C4.encodeD5(
        0x0d, actorId, item.fetchId(), item.fetchLocX(), item.fetchLocY(), item.fetchLocZ()
    ),
    privateStoreMsg: (actor, storeTitle) => C4.encodeDString(
        0x9c, actor.fetchId(), typeof storeTitle === 'string' ? storeTitle : actor.fetchTitle()
    ),
    privateStoreBuyMsg: (actor, storeTitle) => C4.encodeDString(
        0xb9, actor.fetchId(), typeof storeTitle === 'string' ? storeTitle : actor.fetchTitle()
    ),
    privateStoreListBuy,
    privateStoreListSell,
    privateStoreManageListBuy,
    privateStoreManageListSell,
    purchaseList,
    questList,
    recipeBookItemList,
    recipeItemMakeInfo: (recipeId, actor, dwarven, status) => C4.encodeRecipeItemMakeInfo(
        Number(recipeId) || 0, Boolean(dwarven),
        Math.max(0, Number(actor?.fetchMp?.()) || 0),
        Math.max(0, Number(actor?.fetchMaxMp?.()) || 0),
        Number(status) || 0
    ),
    recipeShopManageList,
    recipeShopMsg: (actor) => C4.encodeDString(
        0xdb, actor.fetchId(), (actor.model || actor).manufactureShop?.title || ''
    ),
    recipeShopSellList,
    recipeShopItemInfo: (crafter, recipeId, status) => C4.encodeRecipeShopItemInfo(
        crafter.fetchId(), recipeId, crafter.fetchMp(), crafter.fetchMaxMp(), status
    ),
    restart: () => C4.encodeD1(0x5f, 0x01),
    revive: (id) => C4.encodeD1(0x07, id),
    shortcutInit,
    sellList,
    showMap: (selfId) => C4.encodeD1(0x9d, selfId),
    showCalculator: (selfId) => C4.encodeD1(0xdc, selfId),
    sitAndStand: (actor) => changeWaitType(actor, actor.state.fetchSeated() ? 0 : 1),
    skillDurationBar: (hitTime, color = 0, maxTime = hitTime) => C4.encodeD3(0x6d, color, hitTime, maxTime),
    skillsList,
    showXMasSeal: (selfId) => C4.encodeD1(0xf2, selfId),
    skillStarted,
    socialAction: (id, actionId) => C4.encodeD2(0x2d, id, actionId),
    spawnItem: (item) => C4.encodeSpawnItem(
        item.fetchId(), item.fetchSelfId(), item.fetchLocX(), item.fetchLocY(), item.fetchLocZ(),
        item.fetchStackable(), item.fetchAmount()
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
    tradeOtherAdd: (line) => C4.encodeTradeOtherAdd(packTradeRow(line.item, line.count)),
    tradeOwnAdd: (line) => C4.encodeTradeOwnAdd(packTradeRow(line.item, line.count)),
    tradeStart,
    teleportToLocation: (id, data) => C4.encodeTeleportToLocation(id, data.locX, data.locY, data.locZ, data.head),
    userInfo,
    walkAndRun,
    wareHouseDepositList: (items, adena, type = 1) => C4.encodeWarehouseDepositList(type, adena, packWarehouseRows(items.filter(canDeposit))),
    wareHouseWithdrawalList: (items, adena, type = 1) => C4.encodeWarehouseWithdrawalList(type, adena, packWarehouseRows(items)),
    partySmallWindowAll,
    partySmallWindowDeleteAll: () => C4.encodeEmpty(0x50),
    partySmallWindowUpdate,
    partyMemberPosition,
    partySpelled,
    abnormalStatusUpdate,
    joinParty: (response) => C4.encodeD1(0x3a, response),
    joinPledge: (clanId) => C4.encodeD1(0x33, clanId),
    relationChanged,
    managePledgePower: (privileges) => C4.encodeD3(0x30, 0, 0, Number(privileges) || 0),
    pledgeInfo,
    pledgeCrest,
    pledgeShowInfoUpdate,
    pledgeShowMemberListAdd: (member) => C4.encodePledgeShowMemberListAdd(
        member.name, member.level, member.classId, Pledge.memberOnlineObjectId(member)
    ),
    pledgeShowMemberListAll,
    pledgeShowMemberListUpdate,
    pledgeShowMemberListDelete: (name) => C4.encodePledgeShowMemberListDelete(name),
    pledgeShowMemberListDeleteAll: () => C4.encodeEmpty(0x82)
};
