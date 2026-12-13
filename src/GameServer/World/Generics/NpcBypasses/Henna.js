const ServerResponse = invoke('GameServer/Network/Response');
const HennaService = invoke('GameServer/Henna/HennaService');

// Symbol Maker: opens the tattoo window with the class symbol list.
module.exports = function henna(session) {
    if (!session?.actor || session.characterLeaving || !HennaService.isNearbySymbolMaker(session)) {
        if (session && !session.characterLeaving) session.dataSendToMe?.(ServerResponse.actionFailed());
        return;
    }
    HennaService.sendHennaList(session);
};
