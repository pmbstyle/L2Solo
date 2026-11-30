const SendPacket = invoke('Packet/Send');
const Response = invoke('GameServer/Network/Response');
const { CLIENT_VISIBILITY_RADIUS } = invoke('GameServer/World/WorldConstants');
const { distance, position } = require('./Rules');

const thrones = new Map();

function add(world, [id, locX, locY, locZ]) {
    const objectId = world.npc.nextId++;
    thrones.set(objectId, { id, objectId, locX, locY, locZ });
    return objectId;
}

function remove(id, world) {
    thrones.delete(id);
    for (const session of world.user?.sessions || []) {
        if (session.visibleCastleThrones?.delete(id)) session.dataSendToMe(Response.deleteOb(id));
    }
}

function sync(session, actor, force) {
    if (!actor || actor.fetchKind || session.botSession || String(session.accountId || '').startsWith('bot_')) return;
    const previous = session.visibleCastleThrones;
    const next = new Set();
    const coords = position(actor);
    for (const throne of thrones.values()) {
        if (distance(throne, coords) > CLIENT_VISIBILITY_RADIUS) continue;
        next.add(throne.objectId);
        if (force || !previous?.has(throne.objectId)) session.dataSendToMe(
            new SendPacket(0x99).writeD(throne.id).writeD(throne.objectId).fetchBuffer());
    }
    for (const id of previous || []) {
        if (!next.has(id)) session.dataSendToMe(Response.deleteOb(id));
    }
    session.visibleCastleThrones = next;
}

function select(session, actor, objectId) {
    if (!thrones.has(objectId)) return false;
    if (session.visibleCastleThrones?.has(objectId) && !actor.isDead()) {
        actor.setDestId(objectId);
        session.dataSendToMe(Response.destSelected(objectId));
    }
    session.dataSendToMe(Response.actionFailed());
    return true;
}

function seat(session, actor) {
    const throne = thrones.get(actor.fetchDestId());
    if (!throne || !session.visibleCastleThrones?.has(throne.objectId) || distance(throne, position(actor)) > 150) return false;
    actor.castleChair = throne.objectId;
    session.dataSendToMeAndOthers(chairPacket(actor, throne), actor);
    return true;
}

function chairPacket(actor, throne = thrones.get(actor.castleChair)) {
    if (!throne || !actor.state.fetchSeated() || actor.isDead() || distance(throne, position(actor)) > 150) return null;
    return new SendPacket(0xe1).writeD(actor.fetchId()).writeD(throne.id).fetchBuffer();
}

module.exports = { add, remove, sync, select, seat, chairPacket };
