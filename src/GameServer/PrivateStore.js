const ServerResponse = invoke('GameServer/Network/Response');
const WireH = invoke('Packet/WireH');
const posture = invoke('GameServer/Actor/Generics/Posture');
const DataCache = invoke('GameServer/DataCache');
const ItemTemplateIndex = require('./Item/ItemTemplateIndex');
const BeginnerShots = require('./Items/C4BeginnerShots');
const { ITEM: { seal: CLAN_AMBITION_SEAL } } = require('./Clan/ClanAmbitionRules');

const SELL = 1;
const BUY = 3;
const SELL_MANAGE = 2;
const BUY_MANAGE = 4;
const Limits = require('./PrivateStoreLimits');

function isRestrictedTemplate(selfId, template) {
    const id = Number(selfId);
    if (!Number.isSafeInteger(id) || id < 1 || id === 57) return true;
    if (id === CLAN_AMBITION_SEAL || require('./Siege/CastleServices').isRegalia(id) || BeginnerShots.isRestricted(id)) return true;
    if (!template) return true;
    const kind = template.template?.kind || '';
    const class2 = Number(template.template?.class2);
    if (kind === 'Other.Quest' || kind === 'Other.PetCollar' || class2 === 3) return true;
    return false;
}

function checkRowCount(session, type, count) {
    const limit = Limits.forActor(session?.actor, type);
    if (Number.isSafeInteger(count) && count >= 1 && count <= limit) return true;
    session?.dataSendToMe?.(ServerResponse.exStorageMaxCount(session.actor));
    session?.dataSendToMe?.(ServerResponse.systemMessage.text(
        `Private ${type === SELL ? 'sell' : 'buy'} store allows 1 to ${limit} item slots.`
    ));
    session?.dataSendToMe?.(ServerResponse.actionFailed());
    return false;
}

function store(actor, type) {
    const current = actor.fetchPrivateStore?.();
    if (!current || current.ownerId !== actor.fetchId() || current.kind !== 'player' || current.storeType !== type) {
        actor.setPrivateStore({ kind: 'player', ownerId: actor.fetchId(), storeType: type, title: '', items: [] });
    }
    return actor.fetchPrivateStore();
}

function broadcast(session, actor, titlePacket) {
    // Match Lisvus broadcastUserInfo: UserInfo updates the owner's store
    // mode, while CharInfo updates observers. Broadcasting UserInfo to others
    // or sending the owner's CharInfo back to itself corrupts C4 client state.
    session.dataSendToMe?.(ServerResponse.userInfo(actor));
    session.dataSendToOthers?.(ServerResponse.charInfo(actor), actor);
    if (titlePacket) session.dataSendToMeAndOthers?.(titlePacket, actor);
}

function hasActiveTrade(session) {
    const state = session?.activeTrade?.state;
    if (state === 'committing') return true;
    if (state !== 'open') return false;
    return Boolean(invoke('GameServer/Bot/BotTradeService').activeTradeSummary(session));
}

function canManage(actor, session = actor?.session) {
    return Boolean(actor
        && !session?.characterLeaving
        && !hasActiveTrade(session)
        && !session?.trade
        && !session?.botTrade
        && !session?.activeEnchantItem
        && !actor.isDead?.()
        && !actor.state?.fetchDead?.()
        && !actor.fetchMounted?.()
        && !actor.mounted
        && !actor.state?.fetchCasts?.()
        && !actor.state?.fetchHits?.());
}

function openManageWindow(session, type) {
    const actor = session?.actor;
    if (!canManage(actor, session)) return false;
    session.activeWarehouse = null;
    session.activeEnchantItem = null;
    const manageType = type === SELL ? SELL_MANAGE : BUY_MANAGE;
    actor.setPrivateStoreType(manageType);
    posture(session, actor, false);
    broadcast(session, actor);
    const current = store(actor, type);
    session.dataSendToMe(ServerResponse.exStorageMaxCount(actor));
    session.dataSendToMe(type === SELL
        ? ServerResponse.privateStoreManageListSell(actor, current)
        : ServerResponse.privateStoreManageListBuy(actor, current));
    return true;
}

function open(session, type) {
    const actor = session?.actor;
    if (!canManage(actor, session)) return false;
    const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
    if (!AfkTrade.findOwnerProjection(actor.fetchId())) return openManageWindow(session, type);
    return AfkTrade.stop(actor.fetchId()).then(() => {
        if (session.actor !== actor || session.characterLeaving) return false;
        return openManageWindow(session, type);
    });
}

function setTitle(session, type, value) {
    const actor = session?.actor;
    if (!actor || Number(actor.fetchPrivateStoreType()) !== (type === SELL ? SELL_MANAGE : BUY_MANAGE)) return false;
    store(actor, type).title = String(value || '').slice(0, 52);
    session.dataSendToMe(type === SELL ? ServerResponse.privateStoreMsg(actor, store(actor, type).title) : ServerResponse.privateStoreBuyMsg(actor, store(actor, type).title));
    return true;
}

function publishSell(session, packageSale, rows) {
    const actor = session?.actor;
    if (!canManage(actor, session) || Number(actor.fetchPrivateStoreType()) !== SELL_MANAGE || !Array.isArray(rows)) return false;
    if (!checkRowCount(session, SELL, rows.length)) return false;
    const ids = new Set();
    const items = rows.map((row) => {
        const item = actor.backpack.fetchItemRaw(row.objectId);
        const selfId = Number(item?.fetchSelfId?.() || 0);
        if (!item || selfId === CLAN_AMBITION_SEAL || require('./Siege/CastleServices').isRegalia(selfId)
            || BeginnerShots.isRestricted(selfId)
            || item.fetchKind?.() === 'Other.Quest' || Number(item.fetchClass2?.()) === 3) return null;
        if (item.fetchPetLocked?.() || item.fetchEquipped() || selfId === 57
            || !Number.isSafeInteger(row.count) || row.count < 1 || row.count > item.fetchAmount()
            || !Number.isSafeInteger(row.price) || row.price < 0 || ids.has(item.fetchId())) return null;
        ids.add(item.fetchId());
        return { objectId: item.fetchId(), selfId, count: row.count, price: row.price,
            enchant: Number(item.fetchEnchantLevel?.() || 0) };
    });
    if (items.some((row) => !row)) return false;
    const current = store(actor, SELL);
    current.items = items;
    current.packageSale = !!packageSale;
    current.revision = Math.max(1, Number(current.revision || 0) + 1);
    if (Number(session.afkTradeDraft) === SELL) {
        return invoke('GameServer/AfkTrade/AfkTradeService').activate(session, current);
    }
    actor.setPrivateStoreType(SELL);
    posture(session, actor, true);
    broadcast(session, actor, ServerResponse.privateStoreMsg(actor, current.title));
    return true;
}

function publishBuy(session, rows) {
    const actor = session?.actor;
    if (!canManage(actor, session) || Number(actor.fetchPrivateStoreType()) !== BUY_MANAGE || !Array.isArray(rows)) return false;
    if (!checkRowCount(session, BUY, rows.length)) return false;
    const ids = new Set(); let total = 0;
    const items = rows.map((row) => {
        const enchant = row.enchant ?? 0;
        const template = Number.isSafeInteger(row.selfId)
            ? ItemTemplateIndex.find(DataCache.items, row.selfId)
            : null;
        if (isRestrictedTemplate(row.selfId, template)
            || !Number.isSafeInteger(enchant) || !WireH.isRepresentable(enchant)
            || !Number.isSafeInteger(row.count) || row.count < 1
            || !Number.isSafeInteger(row.price) || row.price < 1 || ids.has(row.selfId)) return null;
        ids.add(row.selfId); total += row.count * row.price;
        return { selfId: row.selfId, enchant: enchant || 0, count: row.count, price: row.price };
    });
    if (items.some((row) => !row) || !Number.isSafeInteger(total) || total > actor.backpack.fetchTotalAdena()) return false;
    const current = store(actor, BUY); current.items = items;
    if (Number(session.afkTradeDraft) === BUY) {
        return invoke('GameServer/AfkTrade/AfkTradeService').activate(session, current);
    }
    actor.setPrivateStoreType(BUY);
    posture(session, actor, true);
    broadcast(session, actor, ServerResponse.privateStoreBuyMsg(actor, current.title));
    return true;
}

function quit(session, type) {
    const actor = session?.actor;
    if (!actor || ![type, type === SELL ? SELL_MANAGE : BUY_MANAGE].includes(Number(actor.fetchPrivateStoreType()))) return false;
    actor.setPrivateStoreType(0); session.afkTradeDraft = null; posture(session, actor, false); broadcast(session, actor); return true;
}

module.exports = { SELL, BUY, open, setTitle, publishSell, publishBuy, quit, checkRowCount };
