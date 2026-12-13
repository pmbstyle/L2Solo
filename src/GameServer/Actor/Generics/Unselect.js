const ServerResponse = invoke('GameServer/Network/Response');

function unselect(session, actor) {
    actor.selectionGeneration = (Number(actor.selectionGeneration) || 0) + 1;
    actor.automation?.cancelPlayerInteractApproach?.(actor);
    actor.clearDestId();
    session.dataSendToMe(ServerResponse.destDeselected(actor));
}

module.exports = unselect;
