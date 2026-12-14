const Requests = invoke('GameServer/World/Generics/NativeItemRequests');
const families = /^native(?:PartyUi|Finder|Friends|Arena|Status|Drop|Items|Menu|Board|Siege)/;
const TRANSIENT_ACTOR_INTERACTION_KEYS = [
    'activeNpcTalk',
    'activeNpcShop',
    'activeNpcSellShop',
    'activeAdminShop',
    'activeAdminPanel',
    'activeMerchantTrade',
    'activeWarehouse',
    'activeEnchantItem',
    'viewedPrivateStoreSeller',
    'afkTradeDraft',
    'activeMultiSell',
    'activeWeaponSA',
    'activeCrystallization',
    'activePetExchange',
    'pendingPartyInvite',
    'pendingClanInvite'
];
function reset(session, { clearDirection = false } = {}) {
    Requests.cancel(session);
    if (clearDirection && (session.nativeItemsWaypoint || session.playerBoardWaypoint) && session.dataSendToMe) {
        session.dataSendToMe(invoke('GameServer/Network/Response').radarControl(2, 2, 0, 0, 0));
    }
    for (const key of Object.keys(session)) {
        // Capabilities belong to the connection; retain monotonically increasing
        // epochs/revisions so old menu actions cannot match a fresh opening.
        if (families.test(key) && !/(?:Version|Epoch|Revision)$/.test(key)) delete session[key];
    }
    for (const key of ['botFriendsView', 'botStatusName', 'botPartyCatalogState', 'partyHub', 'partyHubOperation', 'partyPresetOperation', 'clanAlliancePage']) delete session[key];
    for (const key of TRANSIENT_ACTOR_INTERACTION_KEYS) session[key] = null;
    // Party dialogue turns and the active responder belong to the character.
    invoke('GameServer/Bot/AI/PartyDialogueState').reset(session);
    if (session.playerBoardPreparation?.preparationId) require('../../AfkTrade/TradeMeetingService').discard(session.playerBoardPreparation.preparationId);
    for (const key of Object.keys(session)) if (key.startsWith('playerBoard')) delete session[key];
    session.botStatusRequest = (session.botStatusRequest || 0) + 1;
    session.questWaypoints = new Map();
}
module.exports = { reset };
