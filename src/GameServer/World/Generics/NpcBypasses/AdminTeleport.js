const ServerResponse = invoke('GameServer/Network/Response');

const MIN_INT32 = -0x80000000;
const MAX_INT32 = 0x7fffffff;

function parseInt32Coordinate(raw) {
    if (typeof raw === 'number') {
        return Number.isInteger(raw) && raw >= MIN_INT32 && raw <= MAX_INT32 ? (raw === 0 ? 0 : raw) : null;
    }
    if (typeof raw !== 'string') return null;
    const trimmed = raw.trim();
    if (!/^-?\d+$/.test(trimmed)) return null;
    const value = Number(trimmed);
    return Number.isInteger(value) && value >= MIN_INT32 && value <= MAX_INT32 ? (value === 0 ? 0 : value) : null;
}

module.exports = function(session, parts) {
    if (!session?.actor) return;
    const locX = parseInt32Coordinate(parts?.[1]);
    const locY = parseInt32Coordinate(parts?.[2]);
    const locZ = parseInt32Coordinate(parts?.[3]);
    if (locX === null || locY === null || locZ === null) {
        utils.infoWarn('GameServer', 'Invalid admin-teleport command parameters');
        session.dataSendToMe?.(ServerResponse.actionFailed());
        return;
    }

    const coords = {
        locX,
        locY,
        locZ,
        head: session.actor.fetchHead()
    };

    invoke(path.actor).teleportTo(session, session.actor, coords);
};
