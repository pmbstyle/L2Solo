const ServerResponse = invoke('GameServer/Network/Response');

function enterCharCreation(session) {
    // C4 opens character creation only from the character hall.
    if (!session?.accountId || session.actor || session.characterLeaving || session.characterMutating || session.socket?.destroyed) return;
    session.characterSelection = (session.characterSelection || 0) + 1;

    session.dataSendToMe(
        ServerResponse.charTemplates()
    );
}

module.exports = enterCharCreation;
