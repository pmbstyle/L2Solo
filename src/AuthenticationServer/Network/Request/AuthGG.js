const ServerResponse = invoke('AuthenticationServer/Network/Response');
const C4             = require('../../../C4ProtocolNative');

function authGG(session, buffer) {
    const sessionId = C4.authDecodeGg(buffer);

    session.dataSend(
        ServerResponse.authGG(sessionId)
    );
}

module.exports = authGG;
