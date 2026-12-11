const ServerResponse = invoke('GameServer/Network/Response');

function appeared(session) {
    const actor = session?.actor;
    if (!actor) return;

    session.dataSendToMe?.(ServerResponse.userInfo(actor));
    session.dataSendToOthers?.(ServerResponse.charInfo(actor), actor);
}

module.exports = appeared;
