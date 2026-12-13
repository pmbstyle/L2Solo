const { CLIENT_VISIBILITY_RADIUS } = require('./WorldConstants');

// Load Network/Response lazily so pure/worker callers (e.g. NpcSellRules -> CastleServices.isRegalia)
// never pull GameServer/Network/Response into ColdSimulationWorker at module load time.
const response = () => invoke('GameServer/Network/Response');

const VIEW_RADIUS_SQ = CLIENT_VISIBILITY_RADIUS * CLIENT_VISIBILITY_RADIUS;
const FORGET_RADIUS_SQ = (CLIENT_VISIBILITY_RADIUS + 500) * (CLIENT_VISIBILITY_RADIUS + 500);

// A client can retain a ground object after leaving the broadcast radius.
// Bind its known items to the actor and teleport sequence, since a connection
// can switch characters and TeleportToLocation clears client-side objects.
const knownItems = new WeakMap();

function isBotSession(session) {
    return !session
        || session.botSession === true
        || session.constructor?.name === 'BotSession'
        || String(session.accountId || '').startsWith('bot_');
}

function knownFor(session, actor) {
    const teleportSequence = Number(actor?.teleportSequence || 0);
    let known = knownItems.get(session);
    if (!known || known.actor !== actor || known.teleportSequence !== teleportSequence) {
        known = { actor, teleportSequence, ids: new Set() };
        knownItems.set(session, known);
    }
    return known;
}

function trackPacket(session, packet) {
    if (!Buffer.isBuffer(packet) || packet.length < 5) return;
    const spawn = packet[0] === 0x0b && packet.length >= 33;
    if (!spawn && packet[0] !== 0x12) return;
    if (!session?.actor || isBotSession(session)) return;

    const known = knownFor(session, session.actor);
    const id = packet.readInt32LE(1);
    if (spawn) known.ids.add(id);
    else known.ids.delete(id);
}

function sync(session, actor, world, { forceRefresh = false } = {}) {
    if (!session || !actor || session.actor !== actor || isBotSession(session)) return;
    if (session.characterLeaving || session.socket?.destroyed || actor.fetchIsOnline?.() === false) return;
    if (typeof session.dataSendToMe !== 'function') return;

    const pendingTeleport = session.pendingActorTeleport?.actor === actor;
    if (pendingTeleport && !forceRefresh) return;

    const spawns = Array.isArray(world?.items?.spawns) ? world.items.spawns : null;
    const existing = knownItems.get(session);
    const teleportSequence = Number(actor.teleportSequence || 0);
    const resetKnown = pendingTeleport && forceRefresh;
    if (resetKnown) {
        knownItems.set(session, { actor, teleportSequence, ids: new Set() });
    }
    const current = resetKnown ? knownItems.get(session) : existing;
    if ((!spawns || spawns.length === 0)
        && (!current || current.ids.size === 0 || current.actor !== actor || current.teleportSequence !== teleportSequence)) {
        if (current && (current.actor !== actor || current.teleportSequence !== teleportSequence)) {
            knownItems.set(session, { actor, teleportSequence, ids: new Set() });
        }
        return;
    }

    const ax = Number(actor.fetchLocX?.());
    const ay = Number(actor.fetchLocY?.());
    if (!Number.isFinite(ax) || !Number.isFinite(ay)) return;

    const known = knownFor(session, actor);
    const presentIds = known.ids.size > 0 ? new Set() : null;

    if (spawns) {
        for (let i = 0; i < spawns.length; i++) {
            const item = spawns[i];
            const id = item?.fetchId?.();
            if (!Number.isFinite(id)) continue;
            const ix = Number(item.fetchLocX?.());
            const iy = Number(item.fetchLocY?.());
            if (!Number.isFinite(ix) || !Number.isFinite(iy)) continue;
            const dx = ix - ax;
            const dy = iy - ay;
            const distSq = dx * dx + dy * dy;
            if (presentIds && distSq <= FORGET_RADIUS_SQ) presentIds.add(id);
            if (distSq < VIEW_RADIUS_SQ && !known.ids.has(id)) {
                try {
                    session.dataSendToMe(response().spawnItem(item));
                    known.ids.add(id);
                } catch (error) {
                    utils.infoWarn('GroundItem', 'failed to send SpawnItem for item %d: %s', id, error.message);
                }
            }
        }
    }

    if (presentIds && known.ids.size > 0) {
        for (const id of [...known.ids]) {
            if (presentIds.has(id)) continue;
            try {
                session.dataSendToMe(response().deleteOb(id));
                known.ids.delete(id);
            } catch (error) {
                utils.infoWarn('GroundItem', 'failed to send DeleteObject for item %d: %s', id, error.message);
            }
        }
    }
}

function clearSession(session) {
    if (session) knownItems.delete(session);
}

function deleteKnownItem(world, id) {
    const packet = response().deleteOb(id);
    for (const session of world.user?.sessions || []) {
        const known = knownItems.get(session);
        if (!known?.ids.has(id)
            || known.actor !== session.actor
            || known.teleportSequence !== Number(session.actor.teleportSequence || 0)
            || session.actor.fetchIsOnline?.() !== true) continue;
        try {
            session.dataSendToMe(packet);
            known.ids.delete(id);
        } catch (error) {
            utils.infoWarn('GroundItem', 'failed to send DeleteObject for item %d: %s', id, error.message);
        }
    }
}

module.exports = { trackPacket, sync, clearSession, deleteKnownItem };
