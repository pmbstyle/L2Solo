'use strict';

const C4 = require('../../../C4ProtocolNative');

module.exports = {
    authGG: (sessionId) => C4.authGg(sessionId),
    initLS: (sessionId, serverProtocol) => C4.authInitLs(
        sessionId,
        serverProtocol,
        Buffer.from(require('rsa-raw').scrambleMod())
    ),
    loginFail: (errorCode) => C4.authLoginFail(errorCode),
    loginSuccess: (session) => C4.authLoginSuccess(session.key1, session.key2),
    gameFail: (errorCode) => C4.authGameFail(errorCode),
    gameSuccess: (session) => C4.authGameSuccess(session.key1, session.key2),
    serverList: (optn, hostname) => C4.authServerList(
        optn.id,
        hostname[0],
        hostname[1],
        hostname[2],
        hostname[3],
        optn.port,
        optn.pvp,
        optn.maxOnline
    )
};
