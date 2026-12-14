const ServerResponse = invoke('AuthenticationServer/Network/Response');
const C4             = require('../../../C4ProtocolNative');

function gameLogin(session, buffer) {
    const decoded = C4.authDecodeGameLogin(buffer);

    consume(session, {
        key1     : decoded.key1,
        key2     : decoded.key2,
        serverId : decoded.serverId,
    });
}

function consume(session, data) {
    if (utils.sessionMatch(session, data)) {
        const optn = options.default.GameServer;

        if (optn.id === data.serverId) {
            session.gameServerSelected = true;
            session.dataSend(
                ServerResponse.gameSuccess(session)
            );
            return;
        }
    }

    session.dataSend( // Invalid Server ID or Session Keys don't match
        ServerResponse.gameFail(0x01)
    );
}

module.exports = gameLogin;
