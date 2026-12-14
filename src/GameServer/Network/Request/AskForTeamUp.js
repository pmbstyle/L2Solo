const World         = invoke('GameServer/World/World');
const C4ProtocolNative = require('../../../C4ProtocolNative');

function askForTeamUp(session, buffer) {
    const decoded = C4ProtocolNative.decodeFields(buffer, 'sd');

    consume(session, {
        name: decoded.strings[0],
        distribution: decoded.ints[0]
    });
}

function consume(session, data) {
    if (!invoke('GameServer/Bot/AI/PartyCompanionService').syncClientDistribution(session, data.distribution)) return;
    World.askForTeamUp(session, session.actor, data);
}

module.exports = askForTeamUp;
