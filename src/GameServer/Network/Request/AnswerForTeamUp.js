const World         = invoke('GameServer/World/World');
const C4ProtocolNative = require('../../../C4ProtocolNative');

function answerForTeamUp(session, buffer) {
    const [id] = C4ProtocolNative.decodeFields(buffer, 'd').ints;

    consume(session, { id });
}

function consume(session, data) {
    World.answerForTeamUp(session, session.actor, data);
}

module.exports = answerForTeamUp;
