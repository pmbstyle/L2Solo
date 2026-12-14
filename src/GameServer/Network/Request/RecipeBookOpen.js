const C4ProtocolNative = require('../../../C4ProtocolNative');
const ServerResponse = invoke('GameServer/Network/Response');

function openRecipeBook(session, dwarven) {
    const actor = session?.actor;
    if (!actor || Number(actor.fetchPrivateStoreType?.()) > 0) {
        session?.dataSendToMe?.(ServerResponse.actionFailed());
        return;
    }

    const craftLevel = dwarven
        ? actor.backpack?.fetchDwarvenCraftLevel?.(actor)
        : actor.backpack?.fetchCommonCraftLevel?.(actor);
    if (!(Number(craftLevel) > 0)) {
        session?.dataSendToMe?.(ServerResponse.actionFailed());
        return;
    }

    session.dataSendToMe(ServerResponse.recipeBookItemList(actor, dwarven));
}

function recipeBookOpen(session, buffer) {
    if (!buffer || buffer.length < 5) {
        session?.dataSendToMe?.(ServerResponse.actionFailed());
        return;
    }
    const [bookType] = C4ProtocolNative.decodeFields(buffer, 'd').ints;
    openRecipeBook(session, bookType === 0);
}

recipeBookOpen.open = openRecipeBook;

module.exports = recipeBookOpen;
