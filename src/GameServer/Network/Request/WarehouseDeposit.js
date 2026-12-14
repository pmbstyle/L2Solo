const C4ProtocolNative = require('../../../C4ProtocolNative');
const ServerResponse = invoke('GameServer/Network/Response');
const Warehouse = invoke('GameServer/Warehouse/PersonalWarehouse');
const ClanWarehouse = invoke('GameServer/Warehouse/ClanWarehouse');

function lines(buffer) {
    const flat = C4ProtocolNative.decodeWarehouseLines(buffer);
    if (!flat) return null;
    const result = new Array(flat.length / 2);
    for (let i = 0; i < flat.length; i += 2) {
        result[i / 2] = { objectId: flat[i], amount: flat[i + 1] };
    }
    return result;
}

module.exports = async function warehouseDeposit(session, buffer) {
    const actor = session?.actor;
    try {
        if (!actor || session.characterLeaving) throw new Error('warehouse deposit window is not active');
        const requested = lines(buffer);
        if (!requested) throw new Error('malformed warehouse deposit packet');
        const active = session.activeWarehouse;
        if (!active || active.mode !== 'deposit') throw new Error('warehouse deposit window is not active');
        await (active.type === 'clan' ? ClanWarehouse : Warehouse).deposit(session, requested);
        if (!session || session.actor !== actor || session.characterLeaving) return;
        session.dataSendToMe(ServerResponse.itemsList(actor.backpack.fetchItems()));
    } catch (error) {
        utils.infoWarn('Warehouse', 'deposit rejected: %s', error.message);
        if (session && session.actor === actor && !session.characterLeaving) {
            if (/not enough adena/i.test(String(error?.message || ''))) {
                session.dataSendToMe(ServerResponse.systemMessage(279));
            }
            session.dataSendToMe(ServerResponse.actionFailed());
        }
    }
};
module.exports.lines = lines;
